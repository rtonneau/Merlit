//! The window of `merlit app`: a `tao` window with a `wry` webview on the Dashboard server.

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::sync::mpsc;

use crate::close;
use crate::geometry::{self, Placement, Rect, Saved, Screen};
use crate::links::{self, Decision};
use crate::start::fail;

use merlit_cli::dataroot::state_path;
use merlit_dashboard::StartError;
use tao::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoop, EventLoopBuilder};
use tao::platform::run_return::EventLoopExtRunReturn;
use tao::window::{Icon, WindowBuilder};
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
    /// The check of a close has ended: the question to ask first, or None to close.
    Checked(Option<String>),
    /// The user answered that question: true to close.
    Answered(bool),
    /// Cmd+Q or Quit of the macOS menu: it takes the way of the close button.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    Quit,
}

pub fn event_loop() -> EventLoop<Message> {
    EventLoopBuilder::with_user_event().build()
}

/// The screens, the primary one first, as physical rectangles of the virtual desktop.
fn screens<T>(event_loop: &EventLoop<T>) -> Vec<Screen> {
    let primary = event_loop.primary_monitor();
    let mut list: Vec<_> = primary.iter().cloned().chain(event_loop.available_monitors().filter(|m| Some(m) != primary.as_ref())).collect();
    list.dedup();
    list.iter()
        .map(|m| Screen {
            rect: Rect { x: m.position().x, y: m.position().y, w: m.size().width, h: m.size().height },
            scale: m.scale_factor(),
        })
        .collect()
}

/// Show the Dashboard on `port`, which serves the Data root `root`, until the user closes the window.
/// The question of a close waits for its answer on `runtime`.
pub fn show(mut event_loop: EventLoop<Message>, port: u16, root: &Path, runtime: &tokio::runtime::Handle) -> Result<(), StartError> {
    let own = format!("127.0.0.1:{port}");
    let url = format!("http://{own}");
    // The webview keeps its data (cookies, cache) in the state folder, not beside the executable.
    let web_data = state_path(root, "webview");
    let geometry_file = state_path(root, "window.json");
    let placement = geometry::place(geometry::load(&geometry_file), &screens(&event_loop));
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
    // Where the page's answer to the close in progress goes.
    let asked: Rc<RefCell<Option<mpsc::Sender<Option<String>>>>> = Rc::default();
    let answers = asked.clone();
    let webview = WebViewBuilder::new_with_web_context(&mut context)
        .with_url(&url)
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
            let Some(unsaved) = close::page_answer(&message.uri().to_string(), &own, message.body()) else { return };
            if let Some(to) = answers.borrow().as_ref() {
                let _ = to.send(unsaved);
            }
        })
        .build(&window)
        .map_err(|e| fail(format!("the system webview cannot start: {e}; run `merlit dashboard` and open {url} in a browser")))?;
    // The place to save: the last one while the window was neither maximised nor minimised (a
    // minimised window sits at a far-off position), and whether it was maximised.
    let mut normal = placement.map(|p| p.rect);
    let mut maximized = placement.is_some_and(|p| p.maximized);
    // Moved and Resized only mark the place as changed. It is read once the loop has handled the
    // whole batch: on Windows a maximising window sends Moved (to the maximised rectangle) before
    // Resized sets its maximised flag, so reading at Moved would save the maximised rectangle.
    let mut changed = false;
    // From the close button until the window closes or the user cancels: another click changes nothing.
    let mut closing = false;
    let proxy = event_loop.create_proxy();
    // Kept until the loop ends: a dropped menu is gone from the menu bar.
    #[cfg(target_os = "macos")]
    let _menu = menu::install(proxy.clone()).map_err(|e| fail(format!("cannot make the menu: {e}")))?;
    event_loop.run_return(|event, _, flow| {
        *flow = ControlFlow::Wait;
        match event {
            Event::WindowEvent { event: WindowEvent::Moved(_) | WindowEvent::Resized(_), .. } => changed = true,
            Event::MainEventsCleared if changed => {
                changed = false;
                if !window.is_minimized() {
                    maximized = window.is_maximized();
                    if !maximized && window.fullscreen().is_none() {
                        if let Ok(pos) = window.outer_position() {
                            let size = window.inner_size();
                            normal = Some(Rect { x: pos.x, y: pos.y, w: size.width, h: size.height });
                        }
                    }
                }
            }
            Event::UserEvent(Message::Forward) => {
                window.set_minimized(false);
                window.set_focus();
                #[cfg(windows)]
                focus_question(&window);
            }
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } | Event::UserEvent(Message::Quit) if !closing => {
                closing = true;
                let (to, page) = mpsc::channel();
                *asked.borrow_mut() = Some(to);
                // an error is no answer
                let _ = webview.evaluate_script(close::ASK_PAGE);
                let proxy = proxy.clone();
                std::thread::spawn(move || proxy.send_event(Message::Checked(close::question(port, &page, close::PATIENCE))));
            }
            Event::UserEvent(Message::Checked(Some(question))) => {
                // Not a blocking dialog: the event loop goes on, so a later start still brings the window forward.
                let answer = close::ask(&window, &question);
                let proxy = proxy.clone();
                runtime.spawn(async move { proxy.send_event(Message::Answered(answer.await)) });
            }
            Event::UserEvent(Message::Answered(false)) => closing = false,
            Event::UserEvent(Message::Checked(None) | Message::Answered(true)) => {
                if let Some(rect) = normal {
                    geometry::save(&geometry_file, &Saved { rect, maximized });
                }
                *flow = ControlFlow::Exit;
            }
            _ => {}
        }
    });
    Ok(())
}

/// The question of a close is over the window, which takes no input meanwhile: give it the keyboard.
#[cfg(windows)]
fn focus_question(window: &tao::window::Window) {
    use tao::platform::windows::WindowExtWindows;
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetLastActivePopup, SetForegroundWindow};
    // SAFETY: plain calls on this thread's own window; without a question it is the window itself.
    unsafe { SetForegroundWindow(GetLastActivePopup(window.hwnd() as _)) };
}

/// The standard macOS menu. A WKWebView has no Cmd+C, V, X, A or Z without one, and Cmd+Q does
/// nothing. Quit is not the system's: it asks the loop to close, as the close button does, so the
/// question about running work and unsaved input is not skipped.
#[cfg(target_os = "macos")]
mod menu {
    use std::sync::Mutex;

    use muda::accelerator::{Accelerator, Code, Modifiers};
    use muda::{Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
    use tao::event_loop::EventLoopProxy;

    use super::Message;

    pub fn install(proxy: EventLoopProxy<Message>) -> muda::Result<Menu> {
        let quit = MenuItem::new("Quit Merlit", true, Some(Accelerator::new(Modifiers::META, Code::KeyQ)));
        let quit_id = quit.id().clone();
        let app = Submenu::with_items("Merlit", true, &[&quit])?;
        let edit = Submenu::with_items(
            "Edit",
            true,
            &[
                &PredefinedMenuItem::undo(None),
                &PredefinedMenuItem::redo(None),
                &PredefinedMenuItem::separator(),
                &PredefinedMenuItem::cut(None),
                &PredefinedMenuItem::copy(None),
                &PredefinedMenuItem::paste(None),
                &PredefinedMenuItem::select_all(None),
            ],
        )?;
        let menu = Menu::with_items(&[&app, &edit])?;
        // the handler must be Sync, whatever the proxy is
        let proxy = Mutex::new(proxy);
        MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
            if event.id == quit_id {
                if let Ok(proxy) = proxy.lock() {
                    let _ = proxy.send_event(Message::Quit);
                }
            }
        }));
        menu.init_for_nsapp();
        Ok(menu)
    }
}
