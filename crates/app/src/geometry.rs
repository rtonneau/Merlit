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

/// What is saved of the window: its place when neither maximised nor minimised, and whether it
/// was maximised when closed (it then comes back maximised, and restores to `rect`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Saved {
    pub rect: Rect,
    pub maximized: bool,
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
    let saved: Saved = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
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
        Saved { rect: Rect { x, y, w, h }, maximized: false }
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
}
