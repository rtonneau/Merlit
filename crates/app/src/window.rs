//! The window of `merlit app`: a `tao` window with a `wry` webview on the Dashboard server.

use std::path::PathBuf;

use crate::geometry::{self, Placement, Rect, Saved, Screen};
use crate::links::{self, Decision};

use merlit_dashboard::{Args, StartError};
use tao::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoop};
use tao::platform::run_return::EventLoopExtRunReturn;
use tao::window::{Icon, WindowBuilder};
use wry::{NewWindowResponse, WebContext, WebViewBuilder};

/// The `ICON` resource of `merlit.exe` (crates/merlit/build.rs).
#[cfg(windows)]
const ICON_RESOURCE: u16 = 1;

fn fail(message: impl Into<String>) -> StartError {
    StartError { message: message.into(), code: 1 }
}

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

pub fn run(data: Option<PathBuf>, args: &Args) -> Result<(), StartError> {
    // Windows without `consoleAllocationPolicy` (before 11 24H2) opens a console for an icon start: close it.
    #[cfg(windows)]
    merlit_cli::setup::leave_own_console();
    // The event loop needs this (main) thread: the server runs on the runtime's own threads.
    let exe = std::env::current_exe().map_err(|e| fail(format!("cannot find merlit's own executable: {e}")))?;
    let runtime = tokio::runtime::Runtime::new().map_err(|e| fail(format!("cannot start the server runtime: {e}")))?;
    let started = runtime.block_on(merlit_dashboard::start(data, args, Some(&exe)))?;
    let url = format!("http://{}", started.addr);
    // The webview keeps its data (cookies, cache) in the state folder, not beside the executable.
    let web_data = merlit_cli::dataroot::state_path(&started.root, "webview");
    let own = started.addr.to_string();
    let geometry_file = merlit_cli::dataroot::state_path(&started.root, "window.json");
    runtime.spawn(started.serve());

    let shown = show(&url, &own, web_data, geometry_file);
    // The server dies with the window: do not wait for its blocking tasks.
    runtime.shutdown_background();
    shown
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

fn show(url: &str, own: &str, web_data: PathBuf, geometry_file: PathBuf) -> Result<(), StartError> {
    let mut event_loop = EventLoop::new();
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
    let (nav_own, win_own) = (own.to_string(), own.to_string());
    let _webview = WebViewBuilder::new_with_web_context(&mut context)
        .with_url(url)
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
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => {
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
