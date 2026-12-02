pub mod cli;
pub mod cli_widgets;
pub mod discovery;
pub mod hotspot;
pub mod protocol;
pub mod scheduler;
pub mod server;
pub mod storage;
pub mod transport;

pub use cli::TerminalCli;
pub use discovery::{PairingManager, PeerDiscovery};
pub use protocol::{Frame, FrameHeader, FrameType, SessionCrypto};
pub use scheduler::{MultipathScheduler, SchedulerTelemetry};
pub use server::Server;
pub use storage::{AdaptiveChunker, IntegrityVerifier, ManifestDb, SparseWriter, TransferManifest};
pub use transport::{AsyncTransport, LanTransport, MockSimTransport, QuicInetTransport, UsbTransport, WifiDirectTransport};

#[cfg(feature = "gui")]
pub mod gui;

/// Returns a persistent, user-writable data directory for ShareDash state.
///
/// Uses `%LOCALAPPDATA%\ShareDash` on Windows when available, falling back to `./sharedash_data`.
pub fn default_data_dir() -> std::path::PathBuf {
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        if !local.is_empty() {
            return std::path::PathBuf::from(local).join("ShareDash");
        }
    }
    std::path::PathBuf::from("sharedash_data")
}

/// Creates a `std::process::Command` that suppresses console windows on Windows.
pub fn hidden_std_command(program: impl AsRef<std::ffi::OsStr>) -> std::process::Command {
    let mut cmd = std::process::Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    cmd
}

/// Creates a `tokio::process::Command` that suppresses console windows on Windows.
pub fn hidden_tokio_command(program: impl AsRef<std::ffi::OsStr>) -> tokio::process::Command {
    let mut cmd = tokio::process::Command::new(program);
    #[cfg(windows)]
    {
        cmd.creation_flags(0x08000000);
    }
    cmd
}
