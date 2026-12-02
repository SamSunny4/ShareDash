#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use clap::Parser;
use gpui::*;
use std::path::PathBuf;
use std::sync::Arc;
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

use sharedash::gui::{try_activate_running_instance, GuiEngine, ShareDashApp};

#[derive(Parser, Debug)]
#[command(name = "sharedash-gui")]
#[command(about = "ShareDash Native Windows GUI — High-Performance Multipath Transfer Engine")]
struct Args {
    /// File or folder path to pre-select for sharing (used by Explorer "Share via ShareDash")
    #[arg(value_name = "PATH")]
    share_path: Option<PathBuf>,

    /// Explicit file or folder path to pre-select for sharing
    #[arg(long = "send", value_name = "PATH")]
    send_path: Option<PathBuf>,

    /// Port to listen on for HTTP & WebSockets
    #[arg(short, long, default_value_t = 54321)]
    port: u16,

    /// Friendly device name
    #[arg(long, default_value = "ShareDash Desktop")]
    name: String,

    /// SQLite Manifest Database path (defaults to `%LOCALAPPDATA%\ShareDash\manifest.db` on Windows)
    #[arg(long)]
    db_path: Option<PathBuf>,
}

fn show_startup_error(message: &str) {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        let title: Vec<u16> = std::ffi::OsStr::new("ShareDash")
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let body: Vec<u16> = std::ffi::OsStr::new(message)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        unsafe {
            windows_sys::Win32::UI::WindowsAndMessaging::MessageBoxW(
                std::ptr::null_mut(),
                body.as_ptr(),
                title.as_ptr(),
                windows_sys::Win32::UI::WindowsAndMessaging::MB_OK
                    | windows_sys::Win32::UI::WindowsAndMessaging::MB_ICONERROR,
            );
        }
    }
    #[cfg(not(windows))]
    {
        eprintln!("ShareDash error: {message}");
    }
}

fn main() -> anyhow::Result<()> {
    tracing_subscriber::registry()
        .with(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "sharedash=warn,tower_http=warn".into()),
        )
        .with(
            tracing_subscriber::fmt::layer()
                .with_target(false)
                .without_time(),
        )
        .init();

    let args = Args::parse();
    let initial_share_path = args.send_path.or(args.share_path);
    let db_path = args
        .db_path
        .unwrap_or_else(|| sharedash::default_data_dir().join("manifest.db"));
    let data_dir = db_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(std::path::Path::to_path_buf)
        .unwrap_or_else(sharedash::default_data_dir);
    let _ = std::fs::create_dir_all(&data_dir);

    if try_activate_running_instance(args.port, initial_share_path.as_deref(), &data_dir) {
        return Ok(());
    }

    // Start background Tokio multi-thread runtime for the networking engine
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;

    let engine: GuiEngine = match rt.block_on(async {
        GuiEngine::start(args.port, args.name, db_path).await
    }) {
        Ok(engine) => engine,
        Err(err) => {
            show_startup_error(&format!(
                "ShareDash could not start on port {}.\n\nDetails: {err}\n\nIf another instance of ShareDash is already running, close it first and try again.",
                args.port
            ));
            return Err(err);
        }
    };

    let engine_arc = Arc::new(engine);

    // Keep Tokio runtime entered on the main thread for the application lifetime
    let rt_leak = Box::leak(Box::new(rt));
    let _enter_guard = Box::leak(Box::new(rt_leak.enter()));

    // Launch GPUI native Windows Application
    Application::new().run(move |cx: &mut App| {
        let engine_clone = engine_arc.clone();
        let initial_path = initial_share_path.clone();

        let bounds = Bounds::centered(None, size(px(1100.0), px(820.0)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(840.0), px(600.0))),
            titlebar: Some(TitlebarOptions {
                title: Some("ShareDash".into()),
                ..Default::default()
            }),
            ..Default::default()
        };

        cx.open_window(options, move |window, cx| {
            cx.new(|cx| ShareDashApp::new(engine_clone, initial_path, window, cx))
        })
        .unwrap();
    });

    Ok(())
}
