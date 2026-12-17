//! The window of `merlit app`: a `tao` window with a `wry` webview on the Dashboard server.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc;

use crate::close::{self, Purpose};
use crate::geometry::{self, Kept, Placement, Rect, Saved, Screen, Seen, Zoom};
use crate::help;
use crate::instance::Open;
use crate::links::{self, Decision};
use crate::menu::{self, Handler, PageState};
use crate::reopen::{self, Next};
use crate::start::{self, fail};

use merlit_cli::dataroot::state_path;
use merlit_cli::open::Target;
use merlit_cli::setup;
use merlit_dashboard::{canonicalize, StartError};
use tao::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoop, EventLoopBuilder, EventLoopProxy};
use tao::platform::run_return::EventLoopExtRunReturn;
use tao::window::{Fullscreen, Icon, WindowBuilder};
#[cfg(windows)]
use wry::WebViewBuilderExtWindows;
use wry::{NewWindowResponse, WebContext, WebViewBuilder};

/// The `ICON` resource of `merlit.exe` (crates/merlit/build.rs).
#[cfg(windows)]
const ICON_RESOURCE: u16 = 1;

fn window_icon() -> Option<Icon> {
    // macOS: the Dock icon is the one of Merlit.app.
    #[cfg(windows)]
    {
        use tao::platform::windows::IconExtWindows;
        Icon::from_resource(ICON_RESOURCE, None).ok()
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Sent to the event loop by the other threads.
#[derive(Debug)]
pub enum Message {
    /// A later `merlit app`: bring the window to the front.
    Forward,
    /// What a later `merlit app`, or this one, was asked to show: to be looked up first.
    Open(Open),
    /// It is in the library: the page shows it, once it is there.
    Show(Target),
    /// The check of a close, or of a restart on another library, has ended: the question to ask
    /// first, or None to go on.
    Checked(Option<String>),
    /// The user answered that question: true to go on.
    Answered(bool),
    /// Open library folder: the user chose this folder (`true`: the subfolder that was offered).
    Chosen(PathBuf, bool),
    /// Open library folder: a step ended with no folder to use; true to ask for the folder again.
    Again(bool),
    /// Open library folder: the folder (as the next start names it) was made and set, or why it was not.
    Applied(Result<PathBuf, String>),
    /// Exit or Quit of the menu: it takes the way of the close button.
    Quit,
    /// A menu item was chosen: its id.
    Command(String),
    /// The page says what the menu shows.
    State(PageState),
}

/// What the window knows about the library it shows, for Open library folder and for a close.
pub struct Library {
    /// The server is this process's own: it ends with the window, and so do its Maintenance commands.
    pub own_server: bool,
    /// Why the library folder cannot be changed from the window ([`reopen::fixed_library`]).
    pub fixed: Option<String>,
}

/// Where the page's answer to the close in progress goes.
type Asked = Rc<RefCell<Option<mpsc::Sender<Option<String>>>>>;

/// Ask the page what is unsaved and, on a thread, the server what runs: [`Message::Checked`] has the question.
fn check(
    webview: &wry::WebView,
    asked: &Asked,
    proxy: &EventLoopProxy<Message>,
    port: u16,
    purpose: Purpose,
    own_server: bool,
) {
    let (to, page) = mpsc::channel();
    *asked.borrow_mut() = Some(to);
    // an error is no answer
    let _ = webview.evaluate_script(close::ASK_PAGE);
    let proxy = proxy.clone();
    std::thread::spawn(move || {
        proxy.send_event(Message::Checked(close::question(port, &page, close::PATIENCE, purpose, own_server)))
    });
}

/// The page asks first when this leaves unsaved input (dashboard/web/src/appWindow.ts).
fn show_in_page(webview: &wry::WebView, target: &Target) {
    // JSON is JavaScript: no name can end the string it is in
    let target = serde_json::to_string(target).expect("plain data");
    let _ = webview.evaluate_script(&format!("window.merlitOpen?.({target})"));
}

/// Keep the place and the zoom of the window for the next start.
fn save_place(file: &Path, kept: &Kept, zoom: f64) {
    if let Some(rect) = kept.rect {
        geometry::save(file, &Saved { rect, maximized: kept.maximized, zoom: Some(zoom) });
    }
}

pub fn event_loop() -> EventLoop<Message> {
    let mut builder = EventLoopBuilder::with_user_event();
    // the shortcuts the window itself gets: WebView2 has the other keys (menu.rs)
    #[cfg(windows)]
    {
        use tao::platform::windows::EventLoopBuilderExtWindows;
        builder.with_msg_hook(menu::msg_hook);
    }
    builder.build()
}

/// The screens, the primary one first, as physical rectangles of the virtual desktop.
fn screens<T>(event_loop: &EventLoop<T>) -> Vec<Screen> {
    let primary = event_loop.primary_monitor();
    let mut list: Vec<_> = primary
        .iter()
        .cloned()
        .chain(event_loop.available_monitors().filter(|m| Some(m) != primary.as_ref()))
        .collect();
    list.dedup();
    list.iter()
        .map(|m| Screen {
            rect: Rect { x: m.position().x, y: m.position().y, w: m.size().width, h: m.size().height },
            scale: m.scale_factor(),
        })
        .collect()
}

/// Show the Dashboard on `port`, which serves the Data root `root`, until the user closes the window,
/// or has chosen another library folder (true: the caller starts Merlit again). The questions of a
/// close and the dialogs of Open library folder wait for their answers on `runtime`. `open`: what the
/// window opens on.
pub fn show(
    mut event_loop: EventLoop<Message>,
    port: u16,
    root: &Path,
    runtime: &tokio::runtime::Handle,
    library: Library,
    open: Option<Open>,
) -> Result<bool, StartError> {
    let own = format!("127.0.0.1:{port}");
    let url = format!("http://{own}");
    // The webview keeps its data (cookies, cache) in the state folder, not beside the executable.
    let web_data = state_path(root, "webview");
    let geometry_file = state_path(root, "window.json");
    let saved = geometry::load(&geometry_file);
    let placement = geometry::place(saved, &screens(&event_loop));
    // the zoom of the last run: the View menu changes it, the close saves it
    let mut zoom = saved.and_then(|s| s.zoom).unwrap_or(1.0);
    let mut builder = WindowBuilder::new().with_title("Merlit").with_window_icon(window_icon());
    builder = match placement {
        Some(Placement { rect, maximized }) => builder
            .with_position(PhysicalPosition::new(rect.x, rect.y))
            .with_inner_size(PhysicalSize::new(rect.w, rect.h))
            .with_maximized(maximized),
        // No screen information: the system places it; the default size is logical.
        None => builder.with_inner_size(LogicalSize::new(1280.0, 860.0)),
    };
    let window = builder.build(&event_loop).map_err(|e| fail(format!("cannot open the window: {e}")))?;
    let mut context = WebContext::new(Some(web_data));
    let (nav_own, win_own) = (own.clone(), own.clone());
    let asked = Asked::default();
    let answers = asked.clone();
    let proxy = event_loop.create_proxy();
    let state_to = proxy.clone();
    let builder = WebViewBuilder::new_with_web_context(&mut context)
        .with_url(&url)
        // the page gets the shortcut table (menu.rs): no second copy of it in the page
        .with_initialization_script(menu::shortcuts_script())
        // A link to another site, and a new window (`target="_blank"`), open in the browser: the
        // window shows the Dashboard only. Not `with_drag_drop_handler`: it would stop the HTML
        // drop of Add papers.
        .with_navigation_handler(move |to| match links::navigation(&to, &nav_own) {
            Decision::Stay => true,
            Decision::Browser => {
                links::open_in_browser(&to);
                false
            }
        })
        .with_new_window_req_handler(move |to, _| {
            if links::new_window(&to, &win_own) == Decision::Browser {
                links::open_in_browser(&to);
            }
            NewWindowResponse::Deny
        })
        .with_ipc_handler(move |message| {
            let from = message.uri().to_string();
            if let Some(unsaved) = close::page_answer(&from, &own, message.body()) {
                if let Some(to) = answers.borrow().as_ref() {
                    let _ = to.send(unsaved);
                }
            } else if let Some(state) = menu::page_state(&from, &own, message.body()) {
                let _ = state_to.send_event(Message::State(state));
            } else if let Some(id) = menu::page_command(&from, &own, message.body()) {
                // a shortcut the page saw: it runs as the menu item does
                let _ = state_to.send_event(Message::Command(id.into()));
            }
        });
    // F5, Ctrl+F, Ctrl+plus and the other keys of the browser would also run its own command
    #[cfg(windows)]
    let builder = builder.with_browser_accelerator_keys(false);
    let webview = builder.build(&window).map_err(|e| {
        fail(format!("the system webview cannot start: {e}; run `merlit dashboard` and open {url} in a browser"))
    })?;
    if (zoom - 1.0).abs() > f64::EPSILON {
        let _ = webview.zoom(zoom);
    }
    // The place to save: the last one while the window was neither maximised, minimised nor full
    // screen, and whether it was maximised.
    let mut kept = Kept { rect: placement.map(|p| p.rect), maximized: placement.is_some_and(|p| p.maximized) };
    // Moved and Resized only mark the place as changed. It is read once the loop has handled the
    // whole batch: on Windows a maximising window sends Moved (to the maximised rectangle) before
    // Resized sets its maximised flag, so reading at Moved would save the maximised rectangle.
    let mut changed = false;
    // From the close button, or the choice of Open library folder, until the window closes, Merlit
    // restarts or the user cancels: another command or click changes nothing, and no second flow starts.
    let mut busy = false;
    // The folder chosen by Open library folder, from its check until it is made and set.
    let mut reopen: Option<setup::Chosen> = None;
    // The new library is set: the caller starts Merlit again.
    let mut restart = false;
    // Kept until the loop ends: a dropped menu is gone from the menu bar.
    // A page answers scripts once it has sent its state; what to show waits here until then.
    let (mut page_there, mut waiting) = (false, None);
    if let Some(open) = open {
        // Windows may leave the window of a start by a background program, the Word service, behind the others
        window.set_focus();
        let _ = proxy.send_event(Message::Open(open));
    }
    let mut bar = menu::install(proxy.clone(), &window).map_err(|e| fail(format!("cannot make the menu: {e}")))?;
    event_loop.run_return(|event, _, flow| {
        *flow = ControlFlow::Wait;
        match event {
            Event::WindowEvent { event: WindowEvent::Moved(_) | WindowEvent::Resized(_), .. } => changed = true,
            Event::MainEventsCleared if changed => {
                changed = false;
                let rect = window.outer_position().ok().map(|pos| {
                    let size = window.inner_size();
                    Rect { x: pos.x, y: pos.y, w: size.width, h: size.height }
                });
                kept.see(Seen {
                    minimized: window.is_minimized(),
                    fullscreen: window.fullscreen().is_some(),
                    maximized: window.is_maximized(),
                    rect,
                });
            }
            Event::UserEvent(Message::State(state)) => {
                bar.show(state);
                page_there = true;
                if let Some(target) = waiting.take() {
                    show_in_page(&webview, &target);
                }
            }
            Event::UserEvent(Message::Open(open)) => {
                let (proxy, root) = (proxy.clone(), root.to_path_buf());
                // reads the disk: not on the event loop
                runtime.spawn_blocking(move || {
                    start::target_here(&open, &root).map(|t| proxy.send_event(Message::Show(t)))
                });
            }
            // Dropped while a close is asked, as a command is.
            Event::UserEvent(Message::Show(target)) if !busy => {
                if page_there {
                    show_in_page(&webview, &target);
                } else {
                    waiting = Some(target);
                }
            }
            // A command while a close is asked is dropped.
            Event::UserEvent(Message::Command(id)) if !busy => {
                // an item that took its own mark (Theme): put it back as the page says, whatever the command does
                bar.sync();
                match menu::command(&id).map(|c| c.handler) {
                    // an error is no answer; the id is one of the table's
                    Some(Handler::Page) => {
                        let _ = webview.evaluate_script(&format!("window.merlitCommand?.({id:?})"));
                    }
                    Some(Handler::Window) => match id.as_str() {
                        menu::EXIT => {
                            let _ = proxy.send_event(Message::Quit);
                        }
                        menu::SHOW_LIBRARY => menu::open_folder(root),
                        menu::OPEN_LIBRARY => {
                            busy = true;
                            match &library.fixed {
                                Some(why) => reopen::tell(&window, runtime, &proxy, why, false),
                                None => reopen::pick_folder(&window, runtime, &proxy, root),
                            }
                        }
                        menu::ZOOM_IN | menu::ZOOM_OUT | menu::ZOOM_RESET => {
                            zoom = geometry::zoomed(
                                zoom,
                                match id.as_str() {
                                    menu::ZOOM_IN => Zoom::In,
                                    menu::ZOOM_OUT => Zoom::Out,
                                    _ => Zoom::Reset,
                                },
                            );
                            let _ = webview.zoom(zoom);
                        }
                        menu::DOCUMENTATION => links::open_in_browser(&help::documentation_url()),
                        menu::REPORT_BUG => {
                            links::open_in_browser(&help::bug_report_url(merlit_cli::VERSION, &help::system()))
                        }
                        // Not a blocking dialog, as for a close.
                        menu::ABOUT => {
                            runtime.spawn(help::about(&window));
                        }
                        menu::FULL_SCREEN => {
                            window.set_fullscreen(window.fullscreen().is_none().then_some(Fullscreen::Borderless(None)))
                        }
                        _ => {}
                    },
                    None => {}
                }
            }
            Event::UserEvent(Message::Forward) => {
                window.set_minimized(false);
                window.set_focus();
                #[cfg(windows)]
                focus_question(&window);
            }
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } | Event::UserEvent(Message::Quit)
                if !busy =>
            {
                busy = true;
                check(&webview, &asked, &proxy, port, Purpose::Close, library.own_server);
            }
            // Open library folder: the folder window, the check of the folder (nothing is made or
            // written), the question of the close if there is one, then the folder is made and set
            // and this window ends; a cancel anywhere leaves everything as it was.
            Event::UserEvent(Message::Again(true)) => reopen::pick_folder(&window, runtime, &proxy, root),
            Event::UserEvent(Message::Again(false)) => busy = false,
            Event::UserEvent(Message::Chosen(path, subfolder)) => match reopen::next(&path, subfolder, root) {
                Next::Same => busy = false,
                Next::Use(chosen) => {
                    reopen = Some(chosen);
                    check(&webview, &asked, &proxy, port, Purpose::Reopen, library.own_server);
                }
                Next::Offer(sub) => reopen::offer_subfolder(&window, runtime, &proxy, &path, sub),
                Next::Refused(why) => reopen::tell(&window, runtime, &proxy, &why, true),
            },
            Event::UserEvent(Message::Checked(Some(question))) => {
                // Not a blocking dialog: the event loop goes on, so a later start still brings the window forward.
                let purpose = if reopen.is_some() { Purpose::Reopen } else { Purpose::Close };
                let answer = close::ask(&window, &question, purpose);
                let proxy = proxy.clone();
                runtime.spawn(async move { proxy.send_event(Message::Answered(answer.await)) });
            }
            Event::UserEvent(Message::Answered(false)) => {
                busy = false;
                reopen = None;
            }
            Event::UserEvent(Message::Checked(None) | Message::Answered(true)) => match reopen.take() {
                // Making the folder may take a moment: not on the event loop.
                Some(chosen) => {
                    let proxy = proxy.clone();
                    runtime.spawn_blocking(move || {
                        let path = chosen.path().to_path_buf();
                        let applied = chosen.apply(&mut std::io::sink()).map(|()| canonicalize(&path).unwrap_or(path));
                        proxy.send_event(Message::Applied(applied))
                    });
                }
                None => {
                    save_place(&geometry_file, &kept, zoom);
                    *flow = ControlFlow::Exit;
                }
            },
            Event::UserEvent(Message::Applied(Ok(next))) => {
                save_place(&geometry_file, &kept, zoom);
                // the state folder is per library: the window comes back as it is now, zoom included
                save_place(&state_path(&next, "window.json"), &kept, zoom);
                restart = true;
                *flow = ControlFlow::Exit;
            }
            // Nothing was set: the window stays as it was.
            Event::UserEvent(Message::Applied(Err(why))) => reopen::tell(&window, runtime, &proxy, &why, false),
            _ => {}
        }
    });
    Ok(restart)
}

/// The question of a close is over the window, which takes no input meanwhile: give it the keyboard.
#[cfg(windows)]
fn focus_question(window: &tao::window::Window) {
    use tao::platform::windows::WindowExtWindows;
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetLastActivePopup, SetForegroundWindow};
    // SAFETY: plain calls on this thread's own window; without a question it is the window itself.
    unsafe { SetForegroundWindow(GetLastActivePopup(window.hwnd() as _)) };
}
