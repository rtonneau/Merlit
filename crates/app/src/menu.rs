//! The menu bar of the App window, native with `muda` (Windows and macOS).
//!
//! One table, [`COMMANDS`]: id, label, and who handles the item, the page or the window. The page
//! gets `window.merlitCommand(id)` (dashboard/web/src/menuCommands.ts); the window handles the
//! others itself. The page tells the window what the menu shows: the theme in force and whether
//! the Dashboard link is paused ([`page_state`]). Edit items are the system's (`muda`
//! predefined items), which send the key strokes to the focused control.
//!
//! The shortcuts are one table too, [`SHORTCUTS`]. The menu shows them and, on macOS, the menu
//! takes the key strokes. On Windows WebView2 runs in other processes: the window sees a key only
//! while it has the keyboard itself ([`msg_hook`]), and the page, which is given the table at load
//! ([`shortcuts_script`]), sends the others as `{"command": id}` ([`page_command`]). Either way a
//! key stroke runs its command once.

use std::path::Path;
use std::sync::Mutex;

use muda::accelerator::{Accelerator, AcceleratorParseError, Key, KeyAccelerator, CMD_OR_CTRL};
use muda::{CheckMenuItem, IsMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use serde_json::{json, Value};
use tao::event_loop::EventLoopProxy;

use crate::links;
use crate::window::Message;

/// Who handles a menu command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Handler {
    /// The Dashboard page, as the matching control of its own.
    Page,
    /// The window (this crate): `window.rs` and [`open_folder`].
    Window,
}

pub struct Command {
    pub id: &'static str,
    pub label: &'static str,
    pub handler: Handler,
}

const fn page(id: &'static str, label: &'static str) -> Command {
    Command { id, label, handler: Handler::Page }
}

const fn window(id: &'static str, label: &'static str) -> Command {
    Command { id, label, handler: Handler::Window }
}

/// The id of Exit (Quit on macOS): it takes the way of the close button.
pub const EXIT: &str = "file.exit";
/// The window restarts Merlit on another library folder (`reopen.rs`).
pub const OPEN_LIBRARY: &str = "file.open_library";
/// The window opens the Data root in the file manager.
pub const SHOW_LIBRARY: &str = "file.show_library";
const THEME: &str = "view.theme.";
const LINK: &str = "tools.link";

/// The window zooms the page.
pub const ZOOM_IN: &str = "view.zoom_in";
pub const ZOOM_OUT: &str = "view.zoom_out";
pub const ZOOM_RESET: &str = "view.zoom_reset";
/// The window goes to full screen, or back.
pub const FULL_SCREEN: &str = "view.fullscreen";

/// The Help items: the window opens the README and the bug form in the browser, and shows About.
pub const DOCUMENTATION: &str = "help.documentation";
pub const REPORT_BUG: &str = "help.report_bug";
pub const ABOUT: &str = "help.about";

/// The label of the agent link item while the link is paused.
const RESUME: &str = "Resume agent link";

pub const COMMANDS: &[Command] = &[
    page("file.add_papers", "Add papers…"),
    window(OPEN_LIBRARY, "Open library folder…"),
    window(SHOW_LIBRARY, if cfg!(target_os = "macos") { "Show library in Finder" } else { "Show library in Explorer" }),
    page("file.settings", "Settings"),
    window(EXIT, if cfg!(target_os = "macos") { "Quit Merlit" } else { "Exit" }),
    page("edit.find", "Find in library"),
    page("view.library", "Library"),
    page("view.issues", "Issues"),
    page("view.tasks", "Tasks"),
    page("view.tags", "Tags"),
    page("view.references", "References"),
    page("view.authors", "Authors"),
    page("view.semantic", "Semantic"),
    page("view.maintenance", "Maintenance"),
    page("view.log", "Log"),
    page("view.theme.system", "System"),
    page("view.theme.light", "Light"),
    page("view.theme.dark", "Dark"),
    page("view.reload", "Reload"),
    window(ZOOM_IN, "Zoom in"),
    window(ZOOM_OUT, "Zoom out"),
    window(ZOOM_RESET, "Reset zoom"),
    window(FULL_SCREEN, "Full screen"),
    page("tools.scan", "Scan for new PDFs"),
    page("tools.make_tasks", "Make tasks from decided issues"),
    page("tools.fetch_authors", "Fetch author details"),
    page("tools.check", "Check the base"),
    page("tools.rebuild", "Rebuild generated files"),
    page("tools.vectors", "Update semantic vectors…"),
    page("tools.templates", "Update library templates…"),
    page(LINK, "Pause agent link"),
    window(DOCUMENTATION, "Documentation"),
    window(REPORT_BUG, "Report a bug…"),
    window(ABOUT, "About Merlit"),
];

pub fn command(id: &str) -> Option<&'static Command> {
    COMMANDS.iter().find(|c| c.id == id)
}

/// A keyboard shortcut of a menu command: `key` with Ctrl (Cmd on macOS) when `ctrl`, else alone.
/// `key` is the character the key types (`o`, `,`, `1`, `+`, `-`, `0`) or `F5`, `F11`.
pub struct Shortcut {
    pub id: &'static str,
    pub ctrl: bool,
    pub key: &'static str,
}

const fn ctrl(id: &'static str, key: &'static str) -> Shortcut {
    Shortcut { id, ctrl: true, key }
}

pub const SHORTCUTS: &[Shortcut] = &[
    ctrl("file.add_papers", "o"),
    ctrl("file.settings", ","),
    ctrl("edit.find", "f"),
    ctrl("view.library", "1"),
    ctrl("view.issues", "2"),
    ctrl("view.tasks", "3"),
    ctrl("view.tags", "4"),
    ctrl("view.authors", "5"),
    ctrl("view.semantic", "6"),
    ctrl("view.maintenance", "7"),
    Shortcut { id: "view.reload", ctrl: false, key: "F5" },
    ctrl(ZOOM_IN, "+"),
    ctrl(ZOOM_OUT, "-"),
    ctrl(ZOOM_RESET, "0"),
    Shortcut { id: FULL_SCREEN, ctrl: false, key: "F11" },
];

fn shortcut(id: &str) -> Option<&'static Shortcut> {
    SHORTCUTS.iter().find(|s| s.id == id)
}

enum Accel {
    Physical(Accelerator),
    Logical(KeyAccelerator),
}

/// The accelerator of a shortcut. Plus and minus are logical keys: where they sit depends on the
/// layout (Shift on a US keyboard for plus). The others are physical: on a French or Belgian
/// keyboard the digit row types its digit with Shift, and Ctrl+1 is the key of the 1.
fn accel(s: &Shortcut) -> Result<Accel, AcceleratorParseError> {
    if matches!(s.key, "+" | "-") {
        return Ok(Accel::Logical(KeyAccelerator::new(CMD_OR_CTRL, Key::Character(s.key.into()))));
    }
    // muda's own words for the key: `o`, `,`, `1`, `F5`
    let text = if s.ctrl { format!("CmdOrCtrl+{}", s.key) } else { s.key.to_string() };
    text.parse().map(Accel::Physical)
}

fn attach(item: &MenuItem, s: &Shortcut) -> muda::Result<()> {
    match accel(s)? {
        Accel::Physical(a) => item.set_accelerator(Some(a)),
        Accel::Logical(a) => item.set_key_accelerator(Some(a)),
    }
}

/// The script that gives the page the shortcuts at load: `window.merlitShortcuts`
/// (dashboard/web/src/appWindow.ts). Only Windows has the page send them: the macOS menu takes
/// every key stroke itself, and a second one from the page would run the command twice.
pub fn shortcuts_script() -> String {
    let list: Vec<_> = SHORTCUTS.iter().map(|s| json!({ "id": s.id, "ctrl": s.ctrl, "key": s.key })).collect();
    format!("window.merlitShortcuts = {};", json!({ "forward": cfg!(windows), "list": list }))
}

/// The command a page message at `from` asks for, `{"command": id}`: only a command with a
/// shortcut, and only from the Dashboard (`own`, `host:port`).
pub fn page_command(from: &str, own: &str, message: &str) -> Option<&'static str> {
    if !links::is_dashboard(from, own) {
        return None;
    }
    let value: Value = serde_json::from_str(message).ok()?;
    let id = value.get("command")?.as_str()?;
    shortcut(id).map(|s| s.id)
}

/// What a menu holds, in order.
enum Entry {
    Item(&'static str),
    Separator,
    Submenu(&'static str, &'static [Entry]),
    /// A system item (Edit): `muda` gives it its label and sends the key strokes.
    System(fn(Option<&str>) -> PredefinedMenuItem),
}
use Entry::{Item, Separator, Submenu as Sub, System};

/// The menus, left to right (on macOS the Merlit menu comes first, see [`install`]).
const MENUS: &[(&str, &[Entry])] = &[
    (
        "&File",
        &[
            Item("file.add_papers"),
            Item(OPEN_LIBRARY),
            Item(SHOW_LIBRARY),
            Separator,
            Item("file.settings"),
            Separator,
            Item(EXIT),
        ],
    ),
    (
        "&Edit",
        &[
            System(PredefinedMenuItem::undo),
            System(PredefinedMenuItem::redo),
            Separator,
            System(PredefinedMenuItem::cut),
            System(PredefinedMenuItem::copy),
            System(PredefinedMenuItem::paste),
            System(PredefinedMenuItem::select_all),
            Separator,
            Item("edit.find"),
        ],
    ),
    (
        "&View",
        &[
            Item("view.library"),
            Item("view.issues"),
            Item("view.tasks"),
            Item("view.tags"),
            Item("view.references"),
            Item("view.authors"),
            Item("view.semantic"),
            Item("view.maintenance"),
            Item("view.log"),
            Separator,
            Sub("Theme", &[Item("view.theme.system"), Item("view.theme.light"), Item("view.theme.dark")]),
            Separator,
            Item("view.reload"),
            Separator,
            Item(ZOOM_IN),
            Item(ZOOM_OUT),
            Item(ZOOM_RESET),
            Separator,
            Item(FULL_SCREEN),
        ],
    ),
    (
        "&Tools",
        &[
            Item("tools.scan"),
            Item("tools.make_tasks"),
            Item("tools.fetch_authors"),
            Separator,
            Item("tools.check"),
            Item("tools.rebuild"),
            Item("tools.vectors"),
            Item("tools.templates"),
            Separator,
            Item(LINK),
        ],
    ),
    (
        "&Help",
        &[
            Item(DOCUMENTATION),
            Item(REPORT_BUG),
            // on macOS About is in the Merlit menu
            #[cfg(not(target_os = "macos"))]
            Separator,
            #[cfg(not(target_os = "macos"))]
            Item(ABOUT),
        ],
    ),
];

/// What the page says the menu shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageState {
    /// `system`, `light` or `dark`.
    pub theme: String,
    pub paused: bool,
}

impl Default for PageState {
    fn default() -> Self {
        Self { theme: "system".into(), paused: false }
    }
}

/// The state a message of the page at `from` carries, `{"state":{"theme":..,"paused":..}}`. None
/// when it is not such a message, or not from the Dashboard (`own`, `host:port`).
pub fn page_state(from: &str, own: &str, message: &str) -> Option<PageState> {
    if !links::is_dashboard(from, own) {
        return None;
    }
    let value: Value = serde_json::from_str(message).ok()?;
    let state = value.get("state")?;
    let theme = state.get("theme")?.as_str().filter(|t| ["system", "light", "dark"].contains(t))?;
    Some(PageState { theme: theme.into(), paused: state.get("paused")?.as_bool()? })
}

/// The menu bar and the items that follow the page. Kept until the loop ends: a dropped menu is
/// gone from the window.
pub struct Bar {
    _menu: Menu,
    themes: Vec<(&'static str, CheckMenuItem)>,
    link: MenuItem,
    state: PageState,
}

impl Bar {
    /// Show what the page says.
    pub fn show(&mut self, state: PageState) {
        self.state = state;
        self.sync();
    }

    /// Put the items as the last state says: a click on a Theme item has toggled its own mark.
    pub fn sync(&self) {
        for (theme, item) in &self.themes {
            item.set_checked(*theme == self.state.theme);
        }
        self.link.set_text(if self.state.paused { RESUME } else { label(LINK) });
    }
}

fn label(id: &str) -> &'static str {
    command(id).map_or("", |c| c.label)
}

/// The menu bar of the window, on `window`, and the handler of its items: it sends
/// [`Message::Command`] with the id. Menu items are made and used on the event loop's thread.
pub fn install(proxy: EventLoopProxy<Message>, window: &tao::window::Window) -> muda::Result<Bar> {
    let mut themes = Vec::new();
    let mut link = None;
    let menu = Menu::new();
    // The Merlit menu comes first on macOS: Settings and Quit are there too, Cmd+Q as it always was.
    #[cfg(target_os = "macos")]
    {
        use muda::accelerator::{Accelerator, Code, Modifiers};
        let quit = MenuItem::with_id(EXIT, label(EXIT), true, Some(Accelerator::new(Modifiers::META, Code::KeyQ)));
        let settings = MenuItem::with_id("file.settings", label("file.settings"), true, None);
        // the Settings shortcut shows here, as on a Mac it always does, and not in File
        attach(&settings, shortcut("file.settings").expect("Settings has a shortcut"))?;
        let about = MenuItem::with_id(ABOUT, label(ABOUT), true, None);
        menu.append(&Submenu::with_items(
            "Merlit",
            true,
            &[&about, &PredefinedMenuItem::separator(), &settings, &PredefinedMenuItem::separator(), &quit],
        )?)?;
    }
    for (title, entries) in MENUS {
        let submenu = Submenu::new(*title, true);
        fill(&submenu, entries, &mut themes, &mut link)?;
        menu.append(&submenu)?;
    }
    // the handler must be Sync, whatever the proxy is
    let handler_proxy = Mutex::new(proxy.clone());
    MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
        if let Ok(proxy) = handler_proxy.lock() {
            let _ = proxy.send_event(Message::Command(event.id.0));
        }
    }));
    #[cfg(target_os = "macos")]
    {
        let _ = window;
        menu.init_for_nsapp();
    }
    #[cfg(windows)]
    {
        use tao::platform::windows::WindowExtWindows;
        // A menu bar takes some of the client area: give the window the size it had.
        let size = window.inner_size();
        // SAFETY: the window's own handle, which outlives the menu (both live as long as the loop).
        unsafe { menu.init_for_hwnd(window.hwnd())? };
        if !window.is_maximized() && window.fullscreen().is_none() {
            window.set_inner_size(size);
        }
        keys::install(proxy.clone());
    }
    let link = link.expect("the table has the agent link item");
    let bar = Bar { _menu: menu, themes, link, state: PageState::default() };
    bar.sync();
    Ok(bar)
}

fn fill(
    into: &Submenu,
    entries: &[Entry],
    themes: &mut Vec<(&'static str, CheckMenuItem)>,
    link: &mut Option<MenuItem>,
) -> muda::Result<()> {
    for entry in entries {
        match entry {
            Entry::Separator => into.append(&PredefinedMenuItem::separator())?,
            Entry::System(make) => into.append(&make(None))?,
            Entry::Submenu(title, entries) => {
                let sub = Submenu::new(*title, true);
                fill(&sub, entries, themes, link)?;
                into.append(&sub)?;
            }
            Entry::Item(id) => {
                let label = label(id);
                let item: Box<dyn IsMenuItem> = if let Some(theme) = id.strip_prefix(THEME) {
                    let item = CheckMenuItem::with_id(*id, label, true, false, None);
                    themes.push((theme, item.clone()));
                    Box::new(item)
                } else {
                    let item = MenuItem::with_id(*id, label, true, None);
                    if let Some(s) = shortcut(id).filter(|_| !(cfg!(target_os = "macos") && *id == "file.settings")) {
                        attach(&item, s)?;
                    }
                    if *id == LINK {
                        *link = Some(item.clone());
                    }
                    Box::new(item)
                };
                into.append(&*item)?;
            }
        }
    }
    Ok(())
}

/// The keys the window itself gets, on Windows: while it, and not the page, has the keyboard.
/// The matching is the page's (`dashboard/web/src/appWindow.ts`) on virtual keys, not an
/// accelerator table: that one wants the exact Shift state, a held key runs again, and the numeric
/// pad is another key. shortcut: on a French keyboard the key of the 6 types `-`; here Ctrl with
/// it is the Semantic view, in the page it zooms out; upgrade by asking the layout for the
/// character of the key (`ToUnicodeEx`) if that matters.
#[cfg(windows)]
mod keys {
    use std::cell::RefCell;
    use std::ffi::c_void;

    use tao::event_loop::EventLoopProxy;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetKeyState, MapVirtualKeyW, MAPVK_VK_TO_CHAR, VIRTUAL_KEY, VK_ADD, VK_CONTROL, VK_DECIMAL, VK_F11, VK_F5,
        VK_MENU, VK_NUMPAD0, VK_OEM_COMMA, VK_OEM_MINUS, VK_OEM_PLUS, VK_SHIFT, VK_SUBTRACT,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{MSG, WM_KEYDOWN};

    use super::{Shortcut, SHORTCUTS};
    use crate::window::Message;

    thread_local! {
        /// Set by `install`, read by the message loop: both run on the thread of the window.
        static HOOK: RefCell<Option<EventLoopProxy<Message>>> = const { RefCell::new(None) };
    }

    /// The virtual key of a shortcut: letters and digits are their capital letter and digit.
    fn vk(s: &Shortcut) -> VIRTUAL_KEY {
        match s.key {
            "," => VK_OEM_COMMA,
            "+" => VK_OEM_PLUS,
            "-" => VK_OEM_MINUS,
            "F5" => VK_F5,
            "F11" => VK_F11,
            k => k.to_ascii_uppercase().bytes().next().map_or(0, VIRTUAL_KEY::from),
        }
    }

    /// `decimal`: the character of the decimal key of the numeric pad (a comma on a French keyboard).
    fn is_key(s: &Shortcut, key: VIRTUAL_KEY, decimal: char) -> bool {
        key == vk(s)
            || match s.key {
                "+" => key == VK_ADD,
                "-" => key == VK_SUBTRACT,
                "," => key == VK_DECIMAL && decimal == ',',
                d if d.len() == 1 && d.as_bytes()[0].is_ascii_digit() => {
                    key == VK_NUMPAD0 + VIRTUAL_KEY::from(d.as_bytes()[0] - b'0')
                }
                _ => false,
            }
    }

    /// The command of a key stroke. Alt is no shortcut (AltGr is Ctrl+Alt: those keys type
    /// characters). Shift is free with Ctrl, since the digits and the plus need it on some
    /// layouts, and not free without it (Shift+F5).
    pub fn shortcut_for(key: VIRTUAL_KEY, ctrl: bool, alt: bool, shift: bool, decimal: char) -> Option<&'static str> {
        if alt {
            return None;
        }
        SHORTCUTS.iter().find(|s| s.ctrl == ctrl && (ctrl || !shift) && is_key(s, key, decimal)).map(|s| s.id)
    }

    pub fn install(proxy: EventLoopProxy<Message>) {
        HOOK.with(|h| *h.borrow_mut() = Some(proxy));
    }

    fn pressed(key: VIRTUAL_KEY) -> bool {
        // SAFETY: a plain query of the keyboard state of this thread.
        unsafe { GetKeyState(key.into()) < 0 }
    }

    /// `tao`'s `with_msg_hook`: true when the message was a shortcut, which the window has run.
    pub fn msg_hook(msg: *const c_void) -> bool {
        // SAFETY: tao hands the MSG it just took from the queue.
        let msg = unsafe { &*(msg as *const MSG) };
        if msg.message != WM_KEYDOWN {
            return false;
        }
        // SAFETY: a plain query of the layout of this thread.
        let decimal =
            char::from_u32(unsafe { MapVirtualKeyW(VK_DECIMAL.into(), MAPVK_VK_TO_CHAR) } & 0x7fff_ffff).unwrap_or(' ');
        let Some(id) =
            shortcut_for(msg.wParam as VIRTUAL_KEY, pressed(VK_CONTROL), pressed(VK_MENU), pressed(VK_SHIFT), decimal)
        else {
            return false;
        };
        // bit 30 of lParam: the key was already down; a held key runs nothing more
        if msg.lParam & (1 << 30) == 0 {
            HOOK.with(|h| {
                if let Some(proxy) = h.borrow().as_ref() {
                    let _ = proxy.send_event(Message::Command(id.into()));
                }
            });
        }
        true
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_NUMPAD1;

        const NONE: char = ' ';

        // scenario: desktop-app/Shortcut runs once
        #[test]
        fn the_window_knows_the_shortcuts_on_the_keys_of_both_layouts() {
            assert_eq!(shortcut_for(b'O' as u16, true, false, false, NONE), Some("file.add_papers"));
            assert_eq!(shortcut_for(VK_OEM_COMMA, true, false, false, NONE), Some("file.settings"));
            assert_eq!(shortcut_for(VK_F5, false, false, false, NONE), Some("view.reload"));
            assert_eq!(shortcut_for(VK_F11, false, false, false, NONE), Some("view.fullscreen"));
            // the digit row, with Shift on a French or Belgian keyboard, and the numeric pad
            assert_eq!(shortcut_for(b'1' as u16, true, false, false, NONE), Some("view.library"));
            assert_eq!(shortcut_for(b'7' as u16, true, false, true, NONE), Some("view.maintenance"));
            assert_eq!(shortcut_for(VK_NUMPAD1, true, false, false, NONE), Some("view.library"));
            assert_eq!(shortcut_for(b'0' as u16, true, false, true, NONE), Some("view.zoom_reset"));
            assert_eq!(shortcut_for(VK_NUMPAD0, true, false, false, NONE), Some("view.zoom_reset"));
            // plus, with and without Shift, and from the pad
            for key in [VK_OEM_PLUS, VK_ADD] {
                assert_eq!(shortcut_for(key, true, false, true, NONE), Some("view.zoom_in"));
                assert_eq!(shortcut_for(key, true, false, false, NONE), Some("view.zoom_in"));
            }
            for key in [VK_OEM_MINUS, VK_SUBTRACT] {
                assert_eq!(shortcut_for(key, true, false, false, NONE), Some("view.zoom_out"));
            }
            // the decimal key of the pad is a comma on some keyboards only
            assert_eq!(shortcut_for(VK_DECIMAL, true, false, false, ','), Some("file.settings"));
            assert_eq!(shortcut_for(VK_DECIMAL, true, false, false, '.'), None);
        }

        #[test]
        fn altgr_a_missing_ctrl_and_an_unknown_key_are_no_shortcut() {
            // AltGr is Ctrl+Alt
            assert_eq!(shortcut_for(b'O' as u16, true, true, false, NONE), None);
            assert_eq!(shortcut_for(b'2' as u16, true, true, false, NONE), None);
            assert_eq!(shortcut_for(b'O' as u16, false, false, false, NONE), None);
            assert_eq!(shortcut_for(VK_F5, false, false, true, NONE), None);
            assert_eq!(shortcut_for(VK_F5, true, false, false, NONE), None);
            assert_eq!(shortcut_for(b'C' as u16, true, false, false, NONE), None, "copy is the page's");
            assert_eq!(shortcut_for(b'Z' as u16, true, false, false, NONE), None);
        }
    }
}

/// The message hook of the Windows event loop (`window::event_loop`).
#[cfg(windows)]
pub use keys::msg_hook;

/// Show the Data root in the file manager.
pub fn open_folder(root: &Path) {
    #[cfg(windows)]
    // Explorer opens the Documents folder for a path with `/`.
    let _ = std::process::Command::new("explorer").arg(root.to_string_lossy().replace('/', "\\")).spawn();
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg(root).spawn();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn menu_ids(entries: &[Entry], into: &mut Vec<&'static str>) {
        for entry in entries {
            match entry {
                Entry::Item(id) => into.push(id),
                Entry::Submenu(_, entries) => menu_ids(entries, into),
                Entry::Separator | Entry::System(_) => {}
            }
        }
    }

    // scenario: desktop-app/Menu command acts on the Dashboard
    #[test]
    fn each_command_is_in_the_table_once_and_in_the_menus_once() {
        let ids: HashSet<_> = COMMANDS.iter().map(|c| c.id).collect();
        assert_eq!(ids.len(), COMMANDS.len(), "an id twice in the table");
        let mut in_menus = Vec::new();
        for (_, entries) in MENUS {
            menu_ids(entries, &mut in_menus);
        }
        // About is in the Merlit menu, which `install` makes
        if cfg!(target_os = "macos") {
            in_menus.push(ABOUT);
        }
        let in_menus_set: HashSet<_> = in_menus.iter().copied().collect();
        assert_eq!(in_menus_set.len(), in_menus.len(), "an item twice in the menus");
        assert_eq!(in_menus_set, ids, "the menus and the table differ");
    }

    #[test]
    fn the_page_knows_every_page_command_and_no_other() {
        let source = include_str!("../../../dashboard/web/src/menuCommands.ts");
        let list = source
            .split("PAGE_COMMANDS = [")
            .nth(1)
            .and_then(|s| s.split(']').next())
            .expect("PAGE_COMMANDS in menuCommands.ts");
        let known: HashSet<_> = list.split('\'').skip(1).step_by(2).collect();
        let page: HashSet<_> = COMMANDS.iter().filter(|c| c.handler == Handler::Page).map(|c| c.id).collect();
        assert_eq!(known, page);
        // the ones the window handles are not for the page
        assert_eq!(command(EXIT).map(|c| c.handler), Some(Handler::Window));
        assert_eq!(command(OPEN_LIBRARY).map(|c| c.handler), Some(Handler::Window));
        assert_eq!(command(SHOW_LIBRARY).map(|c| c.handler), Some(Handler::Window));
        assert!(command("nope").is_none());
    }

    // scenario: desktop-app/Shortcut runs once
    #[test]
    fn no_shortcut_is_twice_and_each_one_is_of_a_command_that_the_menu_has() {
        let keys: HashSet<_> = SHORTCUTS.iter().map(|s| (s.ctrl, s.key)).collect();
        assert_eq!(keys.len(), SHORTCUTS.len(), "a key twice");
        let ids: HashSet<_> = SHORTCUTS.iter().map(|s| s.id).collect();
        assert_eq!(ids.len(), SHORTCUTS.len(), "a command twice");
        for s in SHORTCUTS {
            assert!(command(s.id).is_some(), "{} is not a command", s.id);
            assert!(accel(s).is_ok(), "{} has no accelerator", s.id);
        }
        // the design: Ctrl+O, Ctrl+comma, Ctrl+F, Ctrl+1 to 7, F5, F11, Ctrl with plus, minus and 0
        let keys: Vec<_> =
            SHORTCUTS.iter().map(|s| format!("{}{}", if s.ctrl { "Ctrl+" } else { "" }, s.key)).collect();
        assert_eq!(
            keys,
            [
                "Ctrl+o", "Ctrl+,", "Ctrl+f", "Ctrl+1", "Ctrl+2", "Ctrl+3", "Ctrl+4", "Ctrl+5", "Ctrl+6", "Ctrl+7",
                "F5", "Ctrl++", "Ctrl+-", "Ctrl+0", "F11"
            ]
        );
    }

    // scenario: desktop-app/Shortcut runs once
    #[test]
    fn the_page_gets_the_table_and_may_ask_only_for_a_command_with_a_shortcut() {
        let script = shortcuts_script();
        let json =
            script.strip_prefix("window.merlitShortcuts = ").and_then(|s| s.strip_suffix(';')).expect("an assignment");
        let value: Value = serde_json::from_str(json).unwrap();
        assert_eq!(value["forward"], cfg!(windows));
        assert_eq!(value["list"].as_array().map(Vec::len), Some(SHORTCUTS.len()));
        assert_eq!(value["list"][0], json!({ "id": "file.add_papers", "ctrl": true, "key": "o" }));
        let own = "127.0.0.1:7878";
        let from = "http://127.0.0.1:7878/";
        assert_eq!(page_command(from, own, r#"{"command":"view.tags"}"#), Some("view.tags"));
        assert_eq!(page_command(from, own, r#"{"command":"view.zoom_in"}"#), Some("view.zoom_in"));
        // not one without a shortcut (Exit, a Tools command), not a bad message, not another site
        for message in [
            r#"{"command":"file.exit"}"#,
            r#"{"command":"tools.check"}"#,
            r#"{"command":1}"#,
            r#"{"state":null}"#,
            "no",
        ] {
            assert_eq!(page_command(from, own, message), None, "{message}");
        }
        assert_eq!(page_command("https://evil.example/", own, r#"{"command":"view.tags"}"#), None);
    }

    #[test]
    fn the_theme_items_name_the_themes_of_the_page_state() {
        let themes: Vec<_> = COMMANDS.iter().filter_map(|c| c.id.strip_prefix(THEME)).collect();
        assert_eq!(themes, ["system", "light", "dark"]);
    }

    // scenario: desktop-app/Menu command acts on the Dashboard
    #[test]
    fn only_the_dashboard_page_can_tell_what_the_menu_shows() {
        let own = "127.0.0.1:7878";
        let said = r#"{"state":{"theme":"dark","paused":true}}"#;
        let state = PageState { theme: "dark".into(), paused: true };
        assert_eq!(page_state("http://127.0.0.1:7878/", own, said), Some(state));
        for from in ["http://127.0.0.1:7879/", "https://evil.example/", "about:blank"] {
            assert_eq!(page_state(from, own, said), None, "{from}");
        }
        for message in [
            "",
            "{}",
            r#"{"unsaved":null}"#,
            r#"{"state":{"theme":"blue","paused":true}}"#,
            r#"{"state":{"theme":"dark"}}"#,
            r#"{"state":{"theme":"dark","paused":"yes"}}"#,
        ] {
            assert_eq!(page_state("http://127.0.0.1:7878/", own, message), None, "{message}");
        }
    }
}
