//! ShareDash Transfer View — Live Multipath File & Folder Transmission
//!
//! Visualizes real-time aggregate speed, ETA, channel progress (USB + Wi-Fi),
//! and completion verification statistics.

use super::theme;
use super::widgets::*;
use gpui::*;
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SendModeChoice {
    UsbOnly,
    WifiOnly,
    Multipath,
}

#[derive(Clone, Debug)]
pub struct TransferViewState {
    pub target_name: String,
    pub usb_target_ip: String,
    pub usb_target_port: u16,
    pub usb_ready: bool,
    pub wifi_target_ip: String,
    pub wifi_target_port: u16,
    pub wifi_ready: bool,
    pub wifi_network: Option<String>,
    pub direct_candidate: Option<String>,
    pub pairing_direct: bool,
    pub selected_path: Option<PathBuf>,
    pub selected_file_name: String,
    pub selected_file_size: u64,
    pub is_directory: bool,
    pub send_mode: SendModeChoice,
    pub is_transferring: bool,
    pub live_progress: Option<crate::gui::engine::TransferProgressSnapshot>,
    pub completed_result: Option<TransferResultData>,
    pub error_message: Option<String>,
}

impl Default for TransferViewState {
    fn default() -> Self {
        Self {
            target_name: "Android Device".into(),
            usb_target_ip: "127.0.0.1".into(),
            usb_target_port: 54325,
            usb_ready: false,
            wifi_target_ip: "192.168.137.1".into(),
            wifi_target_port: 54321,
            wifi_ready: false,
            wifi_network: None,
            direct_candidate: None,
            pairing_direct: false,
            selected_path: None,
            selected_file_name: String::new(),
            selected_file_size: 0,
            is_directory: false,
            send_mode: SendModeChoice::Multipath,
            is_transferring: false,
            live_progress: None,
            completed_result: None,
            error_message: None,
        }
    }
}

pub fn render_transfer_view(
    state: &TransferViewState,
    peer: Option<&str>,
    animate: bool,
    on_connect_direct: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_drop: impl Fn(&ExternalPaths, &mut Window, &mut App) + 'static,
    on_back: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_browse_file: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_browse_folder: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_set_mode_usb: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_set_mode_wifi: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_set_mode_multipath: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_start_transfer: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_cancel_transfer: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_reset: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Div {
    use super::waiting;
    let connected = peer.is_some() || state.usb_ready || state.wifi_ready;
    let mut root = div().flex().flex_col().w_full().gap_5().p_6().child(
        div()
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_size(px(30.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(if state.is_transferring {
                        format!("Sending to {}", state.target_name)
                    } else {
                        "Send files".to_owned()
                    }),
            )
            .child(
                action_button(
                    "send-devices",
                    if connected {
                        "Devices"
                    } else {
                        "Connect device"
                    },
                    !connected,
                )
                .on_click(on_back),
            ),
    );
    if !state.wifi_ready && state.direct_candidate.is_some() {
        if state.pairing_direct {
            root = root.child(waiting::connecting("Connecting to phone", animate));
        } else {
            root = root.child(
                action_button("pair-direct-phone", "Connect to phone", true)
                    .on_click(on_connect_direct),
            );
        }
    }
    if let Some(result) = &state.completed_result {
        return root
            .child(transfer_result_box(result))
            .child(div().flex().child(
                action_button("btn-send-another", "Send another file", true).on_click(on_reset),
            ));
    }
    if state.is_transferring {
        if let Some(telem) = &state.live_progress {
            let usb = telem
                .channels
                .iter()
                .filter(|c| c.name.contains("USB"))
                .map(|c| c.bytes_sent)
                .sum::<u64>();
            root = root.child(link_progress(
                &telem.file_name,
                telem.bytes_transferred,
                Some(telem.total_bytes),
                Some((telem.bytes_transferred.saturating_sub(usb), usb)),
                telem.speed_mb_s,
            ));
        } else {
            root = root.child(panel()
                .child(section_title("Preparing your transfer"))
                .child(status_spin("Preparing the file and opening connections. Folders are packaged as ZIP archives.")));
        }
        return root.child(
            div().flex().child(
                action_button("btn-cancel-transfer", "Cancel transfer", false)
                    .on_click(on_cancel_transfer),
            ),
        );
    }

    let mut details = div()
        .flex_1()
        .min_w(px(0.))
        .flex()
        .flex_col()
        .justify_center()
        .gap_5()
        .p_6();
    let title = if state.selected_path.is_some() {
        state.selected_file_name.clone()
    } else {
        "Drop files or a folder".to_owned()
    };
    details = details.child(
        div()
            .text_size(px(25.))
            .font_weight(FontWeight::SEMIBOLD)
            .truncate()
            .child(title),
    );
    if state.selected_path.is_some() {
        details = details.child(format_bytes(state.selected_file_size));
    }
    details = details.child(
        div()
            .flex()
            .flex_wrap()
            .gap_2()
            .child(action_button("btn-browse-file", "Choose file", true).on_click(on_browse_file))
            .child(
                action_button("btn-browse-folder", "Choose folder", false)
                    .on_click(on_browse_folder),
            ),
    );

    details = details.child(
        div()
            .border_t_1()
            .border_color(theme::border_card())
            .pt_4()
            .text_sm()
            .text_color(theme::text_secondary())
            .child(if connected {
                format!("Send to   {}", peer.unwrap_or(&state.target_name))
            } else {
                "Waiting for USB or Wi-Fi".to_owned()
            }),
    );
    root = root.child(
        split_card()
            .on_drop(on_drop)
            .child(super::illustration::illustration(
                super::illustration::Illustration::Send,
                animate,
            ))
            .child(details),
    );
    if state.selected_path.is_some() {
        root = root.child(
            panel().child(section_title("Connection")).child(
                div()
                    .flex()
                    .gap_3()
                    .child(
                        action_button(
                            "btn-mode-usb",
                            "USB only",
                            state.send_mode == SendModeChoice::UsbOnly,
                        )
                        .on_click(on_set_mode_usb),
                    )
                    .child(
                        action_button(
                            "btn-mode-wifi",
                            "Wi-Fi only",
                            state.send_mode == SendModeChoice::WifiOnly,
                        )
                        .on_click(on_set_mode_wifi),
                    )
                    .child(
                        action_button(
                            "btn-mode-both",
                            "USB + Wi-Fi",
                            state.send_mode == SendModeChoice::Multipath,
                        )
                        .on_click(on_set_mode_multipath),
                    ),
            ),
        );
        root =
            root.child(div().flex().items_center().justify_between().gap_4().child(
                action_button("btn-start-transfer", "Send", true).on_click(on_start_transfer),
            ));
    }
    if let Some(err) = &state.error_message {
        root = root.child(
            panel()
                .border_color(theme::accent_red())
                .child(status_fail(err)),
        );
    }
    root
}
