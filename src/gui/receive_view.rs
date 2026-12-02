use gpui::{prelude::FluentBuilder, *};

use super::receive::{ReceiveActivity, ReceiveStatus, ReceivedFile};
use super::theme;
use super::widgets::{action_button, format_bytes, panel, section_title, status_pill};

pub(super) fn render_receive_view(
    activity: &ReceiveActivity,
    device_name: &str,
    peer: Option<&str>,
    destination: &std::path::Path,
    animate: bool,
    open_folder: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Div {
    let featured = activity
        .files
        .iter()
        .find(|file| file.status.is_active())
        .or_else(|| {
            activity
                .files
                .first()
                .filter(|f| peer.is_none() || f.status == ReceiveStatus::Failed)
        });
    let heading = match featured.map(|f| f.status) {
        Some(ReceiveStatus::Receiving) => "Receiving",
        Some(ReceiveStatus::Saving) => "Saving",
        Some(ReceiveStatus::Completed) => "File received",
        Some(ReceiveStatus::Failed) => "Transfer interrupted",
        None => "Receive files",
    };

    let folder_button =
        action_button("receive-open-folder", "Open folder", false).on_click(open_folder);
    let mut root = div().flex().flex_col().gap_5().p_6().child(
        div()
            .text_size(px(30.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(heading),
    );
    if let Some(file) = featured {
        root = root
            .child(featured_card(Some(file), 0))
            .child(div().flex().child(folder_button));
    } else {
        root = root.child(
            super::widgets::split_card()
                .child(super::illustration::illustration(
                    super::illustration::Illustration::Receive,
                    animate,
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .p_6()
                        .flex()
                        .flex_col()
                        .justify_center()
                        .gap_3()
                        .child(
                            div()
                                .text_size(px(25.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(if peer.is_some() {
                                    "Waiting for files"
                                } else {
                                    "Ready to receive"
                                }),
                        )
                        .child(
                            div().text_color(theme::text_secondary()).child(
                                peer.map(|p| format!("Connected to {p}"))
                                    .unwrap_or_else(|| format!("Visible nearby as {device_name}")),
                            ),
                        )
                        .child(
                            div()
                                .border_t_1()
                                .border_color(theme::border_card())
                                .pt_3()
                                .text_sm()
                                .child("Save location"),
                        )
                        .child(
                            div()
                                .text_sm()
                                .text_color(theme::text_secondary())
                                .child(destination.display().to_string()),
                        )
                        .child(div().flex().child(folder_button)),
                ),
        );
    }
    root.when(
        activity.files.len() > usize::from(featured.is_some()),
        |el| {
            el.child(
                panel()
                    .gap_2()
                    .child(section_title("Recent transfers"))
                    .children(
                        activity
                            .files
                            .iter()
                            .filter(|file| featured.is_none_or(|featured| file.id != featured.id))
                            .map(file_row),
                    ),
            )
        },
    )
}

fn featured_card(file: Option<&ReceivedFile>, _port: u16) -> Div {
    if let Some(f) = file.filter(|f| f.status.is_active() || f.status == ReceiveStatus::Completed) {
        return super::widgets::link_progress(
            &f.name,
            f.received_bytes,
            f.total_bytes,
            f.link_bytes,
            f.bytes_per_second / 1048576.,
        );
    }
    let (label, color, symbol) = match file.map(|file| file.status) {
        Some(ReceiveStatus::Completed) => ("Saved", theme::accent_green(), "✓"),
        Some(ReceiveStatus::Failed) => ("Could not save", theme::accent_red(), "!"),
        Some(ReceiveStatus::Saving) => ("Saving", theme::accent_cyan(), "↓"),
        Some(ReceiveStatus::Receiving) => ("Receiving", theme::accent_cyan(), "↓"),
        None => ("Listening", theme::accent_green(), "↓"),
    };
    let title = file
        .map(|file| file.name.as_str())
        .unwrap_or("Ready to receive");
    let detail = file.map_or_else(|| "Visible to nearby devices".to_string(), file_detail);

    div()
        .flex()
        .flex_col()
        .gap_5()
        .p_6()
        .rounded(theme::corner_xl())
        .border_1()
        .border_color(theme::border_card())
        .bg(linear_gradient(
            125.,
            linear_color_stop(theme::illustration(), 0.),
            linear_color_stop(theme::bg_surface(), 1.),
        ))
        .child(
            div()
                .flex()
                .justify_between()
                .items_start()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(66.))
                        .rounded(theme::corner_lg())
                        .border_1()
                        .border_color(theme::border_card())
                        .bg(theme::bg_active())
                        .text_color(color)
                        .text_size(px(36.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(symbol),
                )
                .child(status_pill(label, color)),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .min_w(px(0.))
                .child(
                    div()
                        .text_size(px(25.))
                        .line_height(px(34.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .truncate()
                        .child(title.to_owned()),
                )
                .child(
                    div()
                        .text_size(px(13.))
                        .text_color(theme::text_secondary())
                        .child(detail),
                ),
        )
        .when_some(file, |el, file| el.child(progress_details(file, color)))
}

fn file_detail(file: &ReceivedFile) -> String {
    match (file.usb, file.wifi) {
        (true, true) => "USB + Wi-Fi".into(),
        (true, false) => "USB".into(),
        (false, true) => "Wi-Fi / LAN".into(),
        (false, false) => "Incoming transfer".into(),
    }
}

fn progress_details(file: &ReceivedFile, color: Hsla) -> Div {
    let progress = file.progress();
    let bytes = match (file.status, file.total_bytes) {
        (ReceiveStatus::Completed, _) => format!("{} saved", format_bytes(file.received_bytes)),
        (_, Some(total)) => format!(
            "{} of {}",
            format_bytes(file.received_bytes),
            format_bytes(total)
        ),
        _ => format!("{} received", format_bytes(file.received_bytes)),
    };
    let speed = (file.status == ReceiveStatus::Receiving && file.bytes_per_second > 0.)
        .then(|| format!("{}/s", format_bytes(file.bytes_per_second as u64)));

    div()
        .flex()
        .flex_col()
        .gap_2()
        .when_some(progress, |el, progress| {
            el.child(
                div()
                    .w_full()
                    .h(px(8.))
                    .overflow_hidden()
                    .rounded_full()
                    .bg(theme::bg_inset())
                    .child(
                        div()
                            .h_full()
                            .w(relative(progress))
                            .rounded_full()
                            .bg(color),
                    ),
            )
        })
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_3()
                .text_size(px(13.))
                .child(div().text_color(theme::text_secondary()).child(bytes))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .when_some(speed, |el, speed| {
                            el.child(div().text_color(theme::text_secondary()).child(speed))
                        })
                        .when_some(progress, |el, progress| {
                            el.child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(color)
                                    .child(format!("{:.0}%", progress * 100.)),
                            )
                        }),
                ),
        )
}

fn file_row(file: &ReceivedFile) -> Div {
    let (label, color) = match file.status {
        ReceiveStatus::Receiving => ("Receiving", theme::accent_cyan()),
        ReceiveStatus::Saving => ("Saving", theme::accent_cyan()),
        ReceiveStatus::Completed => ("Saved", theme::accent_green()),
        ReceiveStatus::Failed => ("Could not save", theme::accent_red()),
    };
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap_4()
        .px_3()
        .py_2()
        .rounded(theme::corner_sm())
        .bg(theme::bg_inset())
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .truncate()
                .text_size(px(13.))
                .child(file.name.clone()),
        )
        .child(
            div()
                .text_size(px(12.))
                .text_color(theme::text_muted())
                .child(format_bytes(file.received_bytes)),
        )
        .child(status_pill(label, color))
}
