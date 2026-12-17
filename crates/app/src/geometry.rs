//! Where the App window goes: the saved size and position, kept in the state folder, and the
//! check that they still land on a screen. All in physical pixels of the virtual desktop, so
//! several monitors (and several scale factors) work with one set of numbers. No window code here.

use std::path::Path;

use serde::{Deserialize, Serialize};

/// The first size of the window, in logical pixels, when nothing is saved.
const DEFAULT_LOGICAL: (u32, u32) = (1280, 860);
/// Least overlap with a screen, in physical pixels, for a saved place to count as visible: enough
/// to see and grab the title bar.
const MIN_VISIBLE: (i64, i64) = (120, 60);

/// A rectangle in physical pixels: top-left corner and size.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

/// What is saved of the window: its place when neither maximised nor minimised, whether it
/// was maximised when closed (it then comes back maximised, and restores to `rect`), and the
/// zoom of the page (a file of an older version has none: 100 %).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Saved {
    pub rect: Rect,
    pub maximized: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zoom: Option<f64>,
}

/// The zoom levels of the View menu: the steps of a browser.
const ZOOM_LEVELS: [f64; 13] = [0.5, 0.67, 0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0];

/// A change of the zoom.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zoom {
    In,
    Out,
    Reset,
}

/// The zoom after `by`: the next level above or below `current` (the first or the last one at the
/// end of the list), or 100 %.
pub fn zoomed(current: f64, by: Zoom) -> f64 {
    const EPS: f64 = 1e-6;
    match by {
        Zoom::Reset => 1.0,
        Zoom::In => {
            ZOOM_LEVELS.iter().copied().find(|l| *l > current + EPS).unwrap_or(ZOOM_LEVELS[ZOOM_LEVELS.len() - 1])
        }
        Zoom::Out => ZOOM_LEVELS.iter().rev().copied().find(|l| *l < current - EPS).unwrap_or(ZOOM_LEVELS[0]),
    }
}

/// What the window was like in its normal state (not minimised, not full screen), to save at close.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Kept {
    /// The place when neither maximised nor minimised nor full screen.
    pub rect: Option<Rect>,
    pub maximized: bool,
}

/// The window as the system shows it at one moment.
#[derive(Clone, Copy, Debug)]
pub struct Seen {
    pub minimized: bool,
    pub fullscreen: bool,
    pub maximized: bool,
    pub rect: Option<Rect>,
}

impl Kept {
    /// Take what is seen into account. A minimised window sits at a far-off position, and a full
    /// screen window fills the screen and may not say it is maximised: neither changes what is kept.
    pub fn see(&mut self, seen: Seen) {
        if seen.minimized || seen.fullscreen {
            return;
        }
        self.maximized = seen.maximized;
        if !seen.maximized {
            self.rect = seen.rect.or(self.rect);
        }
    }
}

/// Where and how the window opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placement {
    pub rect: Rect,
    pub maximized: bool,
}

/// A screen: its rectangle and its scale factor (physical pixels per logical pixel).
#[derive(Clone, Copy, Debug)]
pub struct Screen {
    pub rect: Rect,
    pub scale: f64,
}

/// The saved place, or `None` when there is no file or it is damaged (the default place is used).
pub fn load(path: &Path) -> Option<Saved> {
    let mut saved: Saved = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    // a zoom outside the levels of the menu is a damaged one: 100 %
    saved.zoom = saved.zoom.filter(|z| (ZOOM_LEVELS[0]..=ZOOM_LEVELS[ZOOM_LEVELS.len() - 1]).contains(z));
    (saved.rect.w > 0 && saved.rect.h > 0).then_some(saved)
}

/// Save the place. A failure is ignored: losing the geometry costs a default place, not data.
pub fn save(path: &Path, saved: &Saved) {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(text) = serde_json::to_string(saved) {
        let _ = std::fs::write(path, text);
    }
}

fn overlap(a: &Rect, b: &Rect) -> (i64, i64) {
    let w = (a.x as i64 + a.w as i64).min(b.x as i64 + b.w as i64) - (a.x as i64).max(b.x as i64);
    let h = (a.y as i64 + a.h as i64).min(b.y as i64 + b.h as i64) - (a.y as i64).max(b.y as i64);
    (w.max(0), h.max(0))
}

/// The default window on `screen`: 1280x860 logical, at most the screen, centred.
pub fn default_on(screen: &Screen) -> Rect {
    let w = ((DEFAULT_LOGICAL.0 as f64 * screen.scale).round() as u32).min(screen.rect.w);
    let h = ((DEFAULT_LOGICAL.1 as f64 * screen.scale).round() as u32).min(screen.rect.h);
    Rect {
        x: screen.rect.x + ((screen.rect.w - w) / 2) as i32,
        y: screen.rect.y + ((screen.rect.h - h) / 2) as i32,
        w,
        h,
    }
}

/// Where the window opens: the saved place moved and shrunk to lie inside the screen it mostly
/// covers; the default place on the first screen (the primary one) when nothing is saved or the
/// saved place is off every screen (a monitor unplugged, a resolution change).
/// `screens` empty (the system tells nothing): the saved place as it is, else `None`.
pub fn place(saved: Option<Saved>, screens: &[Screen]) -> Option<Placement> {
    let Some(first) = screens.first() else {
        return saved.map(|s| Placement { rect: s.rect, maximized: s.maximized });
    };
    let best = saved.and_then(|s| {
        screens
            .iter()
            .map(|sc| (overlap(&s.rect, &sc.rect), sc))
            .filter(|((w, h), _)| *w >= MIN_VISIBLE.0 && *h >= MIN_VISIBLE.1)
            .max_by_key(|((w, h), _)| w * h)
            .map(|(_, sc)| (s, sc))
    });
    Some(match best {
        Some((s, sc)) => {
            let w = s.rect.w.min(sc.rect.w);
            let h = s.rect.h.min(sc.rect.h);
            let x = s.rect.x.clamp(sc.rect.x, sc.rect.x + (sc.rect.w - w) as i32);
            let y = s.rect.y.clamp(sc.rect.y, sc.rect.y + (sc.rect.h - h) as i32);
            Placement { rect: Rect { x, y, w, h }, maximized: s.maximized }
        }
        None => Placement { rect: default_on(first), maximized: false },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(x: i32, y: i32, w: u32, h: u32, scale: f64) -> Screen {
        Screen { rect: Rect { x, y, w, h }, scale }
    }
    fn saved(x: i32, y: i32, w: u32, h: u32) -> Saved {
        Saved { rect: Rect { x, y, w, h }, maximized: false, zoom: None }
    }

    // scenario: desktop-app/Window comes back where it was
    #[test]
    fn a_saved_place_on_a_screen_comes_back_as_it_was() {
        let screens = [screen(0, 0, 1920, 1080, 1.0)];
        let s = saved(100, 80, 1000, 700);
        assert_eq!(place(Some(s), &screens), Some(Placement { rect: s.rect, maximized: false }));
    }

    #[test]
    fn a_window_closed_maximised_comes_back_maximised() {
        let screens = [screen(0, 0, 1920, 1080, 1.0)];
        let s = Saved { maximized: true, ..saved(100, 80, 1000, 700) };
        let p = place(Some(s), &screens).unwrap();
        assert!(p.maximized);
        assert_eq!(p.rect, s.rect);
    }

    #[test]
    fn a_place_on_the_second_monitor_stays_there() {
        let screens = [screen(0, 0, 1920, 1080, 1.0), screen(1920, 0, 2560, 1440, 1.5)];
        let s = saved(2200, 100, 1500, 1000);
        assert_eq!(place(Some(s), &screens).unwrap().rect, s.rect);
        let left = [screen(-1920, 0, 1920, 1080, 1.0), screen(0, 0, 1920, 1080, 1.0)];
        let s = saved(-1800, 50, 1000, 700);
        assert_eq!(place(Some(s), &left).unwrap().rect, s.rect);
    }

    // scenario: desktop-app/Window comes back where it was (off every screen)
    #[test]
    fn a_place_off_every_screen_falls_back_to_the_default_on_the_first_screen() {
        let screens = [screen(0, 0, 1920, 1080, 1.0)];
        // The second monitor was unplugged; the minimised window of Windows sits at -32000.
        for s in [saved(2400, 100, 1000, 700), saved(-32000, -32000, 1000, 700)] {
            let p = place(Some(s), &screens).unwrap();
            assert_eq!(p.rect, Rect { x: 320, y: 110, w: 1280, h: 860 });
            assert!(!p.maximized);
        }
    }

    #[test]
    fn a_place_bigger_than_the_screen_is_shrunk_and_moved_inside() {
        let screens = [screen(0, 0, 1366, 768, 1.0)];
        let p = place(Some(saved(-200, 500, 3000, 2000)), &screens).unwrap();
        assert_eq!(p.rect, Rect { x: 0, y: 0, w: 1366, h: 768 });
        let p = place(Some(saved(1000, 600, 800, 500)), &screens).unwrap();
        assert_eq!(p.rect, Rect { x: 566, y: 268, w: 800, h: 500 });
    }

    #[test]
    fn nothing_saved_gives_the_default_size_scaled_and_limited_to_the_screen() {
        let big = [screen(0, 0, 3840, 2160, 2.0)];
        assert_eq!(place(None, &big).unwrap().rect, Rect { x: 640, y: 220, w: 2560, h: 1720 });
        let small = [screen(0, 0, 1024, 600, 1.0)];
        assert_eq!(place(None, &small).unwrap().rect, Rect { x: 0, y: 0, w: 1024, h: 600 });
    }

    #[test]
    fn without_screen_information_the_saved_place_is_used_as_it_is() {
        let s = saved(10, 20, 900, 600);
        assert_eq!(place(Some(s), &[]).unwrap().rect, s.rect);
        assert_eq!(place(None, &[]), None);
    }

    #[test]
    fn a_damaged_or_missing_file_reads_as_nothing_saved() {
        let dir = std::env::temp_dir().join(format!("merlit-geometry-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("window.json");
        assert_eq!(load(&file), None);
        std::fs::write(&file, "{ not json").unwrap();
        assert_eq!(load(&file), None);
        std::fs::write(&file, r#"{"rect":{"x":0,"y":0,"w":0,"h":0},"maximized":false}"#).unwrap();
        assert_eq!(load(&file), None);
        let s = saved(-5, 7, 800, 600);
        save(&file, &s);
        assert_eq!(load(&file), Some(s));
        let _ = std::fs::remove_dir_all(&dir);
    }

    // scenario: desktop-app/Zoom is remembered
    #[test]
    fn a_file_without_a_zoom_loads_and_a_saved_zoom_comes_back() {
        let dir = std::env::temp_dir().join(format!("merlit-zoom-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("window.json");
        // the file of a version that did not know the zoom
        std::fs::write(&file, r#"{"rect":{"x":1,"y":2,"w":800,"h":600},"maximized":true}"#).unwrap();
        assert_eq!(load(&file), Some(Saved { maximized: true, ..saved(1, 2, 800, 600) }));
        let s = Saved { zoom: Some(1.25), ..saved(1, 2, 800, 600) };
        save(&file, &s);
        assert_eq!(load(&file), Some(s));
        // a damaged zoom is dropped, the place stays
        std::fs::write(&file, r#"{"rect":{"x":1,"y":2,"w":800,"h":600},"maximized":false,"zoom":99.0}"#).unwrap();
        assert_eq!(load(&file), Some(saved(1, 2, 800, 600)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn zoom_goes_level_by_level_and_stops_at_the_ends() {
        assert_eq!(zoomed(1.0, Zoom::In), 1.1);
        assert_eq!(zoomed(1.0, Zoom::Out), 0.9);
        assert_eq!(zoomed(1.1, Zoom::Reset), 1.0);
        assert_eq!(zoomed(3.0, Zoom::In), 3.0);
        assert_eq!(zoomed(0.5, Zoom::Out), 0.5);
        // a value between two levels goes to the next one
        assert_eq!(zoomed(1.05, Zoom::In), 1.1);
        assert_eq!(zoomed(1.05, Zoom::Out), 1.0);
        let mut z = 1.0;
        for _ in 0..30 {
            z = zoomed(z, Zoom::In);
        }
        assert_eq!(z, 3.0);
    }

    // scenario: desktop-app/Window comes back where it was (closed in full screen)
    #[test]
    fn a_close_in_full_screen_keeps_the_place_it_had_before() {
        let before = Rect { x: 100, y: 80, w: 1000, h: 700 };
        let screen = Rect { x: 0, y: 0, w: 1920, h: 1080 };
        let seen = |fullscreen, maximized, rect| Seen { minimized: false, fullscreen, maximized, rect: Some(rect) };
        let mut kept = Kept { rect: None, maximized: false };
        kept.see(seen(false, false, before));
        kept.see(seen(true, false, screen));
        assert_eq!(kept, Kept { rect: Some(before), maximized: false });
        // from a maximised window: it stays maximised, and restores to the place before
        kept.see(seen(false, true, screen));
        kept.see(seen(true, false, screen));
        assert_eq!(kept, Kept { rect: Some(before), maximized: true });
        // minimised: nothing changes
        kept.see(Seen {
            minimized: true,
            fullscreen: false,
            maximized: false,
            rect: Some(Rect { x: -32000, y: -32000, ..before }),
        });
        assert_eq!(kept, Kept { rect: Some(before), maximized: true });
    }
}
