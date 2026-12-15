//! The menu bar of the App window, native with `muda` (Windows and macOS).
//!
//! One table, [`COMMANDS`]: id, label, and who handles the item, the page or the window. The page
//! gets `window.merlitCommand(id)` (dashboard/web/src/menuCommands.ts); the window handles the
//! others itself. The page tells the window what the menu shows: the theme in force and whether
//! the Dashboard link is paused ([`page_state`]). Edit items are the system's (`muda`
//! predefined items), which send the key strokes to the focused control.

use std::path::Path;
use std::sync::Mutex;

use muda::{CheckMenuItem, IsMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use serde_json::Value;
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
/// The window opens the Data root in the file manager.
pub const SHOW_LIBRARY: &str = "file.show_library";
const THEME: &str = "view.theme.";
const LINK: &str = "tools.link";

/// The label of the agent link item while the link is paused.
const RESUME: &str = "Resume agent link";

pub const COMMANDS: &[Command] = &[
    page("file.add_papers", "Add papers…"),
    window(SHOW_LIBRARY, if cfg!(target_os = "macos") { "Show library in Finder" } else { "Show library in Explorer" }),
    page("file.settings", "Settings"),
    window(EXIT, if cfg!(target_os = "macos") { "Quit Merlit" } else { "Exit" }),
    page("edit.find", "Find in library"),
    page("view.library", "Library"),
    page("view.issues", "Issues"),
    page("view.tasks", "Tasks"),
    page("view.tags", "Tags"),
    page("view.authors", "Authors"),
    page("view.semantic", "Semantic"),
    page("view.maintenance", "Maintenance"),
    page("view.theme.system", "System"),
    page("view.theme.light", "Light"),
    page("view.theme.dark", "Dark"),
    page("view.reload", "Reload"),
    page("tools.scan", "Scan for new PDFs"),
    page("tools.make_tasks", "Make tasks from decided issues"),
    page("tools.fetch_authors", "Fetch author details"),
    page("tools.check", "Check the base"),
    page("tools.rebuild", "Rebuild generated files"),
    page("tools.vectors", "Update semantic vectors…"),
    page("tools.templates", "Update library templates…"),
    page(LINK, "Pause agent link"),
];

pub fn command(id: &str) -> Option<&'static Command> {
    COMMANDS.iter().find(|c| c.id == id)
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
        &[Item("file.add_papers"), Item(SHOW_LIBRARY), Separator, Item("file.settings"), Separator, Item(EXIT)],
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
            Item("view.authors"),
            Item("view.semantic"),
            Item("view.maintenance"),
            Separator,
            Sub("Theme", &[Item("view.theme.system"), Item("view.theme.light"), Item("view.theme.dark")]),
            Separator,
            Item("view.reload"),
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
        menu.append(&Submenu::with_items("Merlit", true, &[&settings, &PredefinedMenuItem::separator(), &quit])?)?;
    }
    for (title, entries) in MENUS {
        let submenu = Submenu::new(*title, true);
        fill(&submenu, entries, &mut themes, &mut link)?;
        menu.append(&submenu)?;
    }
    // the handler must be Sync, whatever the proxy is
    let proxy = Mutex::new(proxy);
    MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
        if let Ok(proxy) = proxy.lock() {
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
        let in_menus_set: HashSet<_> = in_menus.iter().copied().collect();
        assert_eq!(in_menus_set.len(), in_menus.len(), "an item twice in the menus");
        assert_eq!(in_menus_set, ids, "the menus and the table differ");
    }

    #[test]
    fn the_page_knows_every_page_command_and_no_other() {
        let source = include_str!("../../../dashboard/web/src/menuCommands.ts");
        let list = source.split("PAGE_COMMANDS = [").nth(1).and_then(|s| s.split(']').next()).expect("PAGE_COMMANDS in menuCommands.ts");
        let known: HashSet<_> = list.split('\'').skip(1).step_by(2).collect();
        let page: HashSet<_> = COMMANDS.iter().filter(|c| c.handler == Handler::Page).map(|c| c.id).collect();
        assert_eq!(known, page);
        // the two the window handles are not for the page
        assert_eq!(command(EXIT).map(|c| c.handler), Some(Handler::Window));
        assert_eq!(command(SHOW_LIBRARY).map(|c| c.handler), Some(Handler::Window));
        assert!(command("nope").is_none());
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
