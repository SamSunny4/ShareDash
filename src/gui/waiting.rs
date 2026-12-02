use super::theme;
use gpui::*;
use std::time::Duration;

pub(super) fn connecting(label: &str, animate: bool) -> Div {
    let dot = div().size(px(8.)).rounded_full().bg(theme::accent_green());
    let mut row = div().flex().items_center().gap_2().text_sm();
    if animate {
        row = row.child(dot.with_animation(
            "connection-pulse",
            Animation::new(Duration::from_millis(1400)).repeat(),
            |el, t| el.opacity(0.35 + 0.65 * (t * std::f32::consts::PI).sin()),
        ));
    } else {
        row = row.child(dot);
    }
    row.child(label.to_owned())
}
