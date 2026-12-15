//! The window of `merlit app`: a `tao` window with a `wry` webview on the Dashboard server.

use std::path::PathBuf;

use merlit_dashboard::{Args, StartError};
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoop};
use tao::platform::run_return::EventLoopExtRunReturn;
use tao::window::{Icon, WindowBuilder};
use wry::{WebContext, WebViewBuilder};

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
    runtime.spawn(started.serve());

    let shown = show(&url, web_data);
    // The server dies with the window: do not wait for its blocking tasks.
    runtime.shutdown_background();
    shown
}

fn show(url: &str, web_data: PathBuf) -> Result<(), StartError> {
    let mut event_loop = EventLoop::new();
    let window = WindowBuilder::new()
        .with_title("Merlit")
        .with_window_icon(window_icon())
        .build(&event_loop)
        .map_err(|e| fail(format!("cannot open the window: {e}")))?;
    let mut context = WebContext::new(Some(web_data));
    let _webview = WebViewBuilder::new_with_web_context(&mut context)
        .with_url(url)
        .build(&window)
        .map_err(|e| fail(format!("the system webview cannot start: {e}; run `merlit dashboard` and open {url} in a browser")))?;
    event_loop.run_return(|event, _, flow| {
        *flow = ControlFlow::Wait;
        if let Event::WindowEvent { event: WindowEvent::CloseRequested, .. } = event {
            *flow = ControlFlow::Exit;
        }
    });
    Ok(())
}
