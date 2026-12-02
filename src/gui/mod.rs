pub mod theme;
pub mod widgets;
pub mod engine;
pub mod home_view;
pub mod wizard_view;
pub mod pc2pc_view;
pub mod transfer_view;
pub mod info_view;
pub mod app;
mod adb;
mod wifi;
mod receive;
mod receive_view;
mod transfer_log;
mod chunk_encoding;
#[cfg(windows)]
mod tether;

pub use app::ShareDashApp;
pub use engine::{try_activate_running_instance, GuiEngine};

mod settings;
mod waiting;
mod illustration;
