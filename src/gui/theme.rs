//! Shared visual tokens for the native desktop interface.
use gpui::*;
pub fn bg_base() -> Hsla {
    rgb(0x121b20).into()
}
pub fn bg_surface() -> Hsla {
    rgb(0x19252b).into()
}
pub fn bg_inset() -> Hsla {
    rgb(0x10191e).into()
}
pub fn bg_elevated() -> Hsla {
    rgb(0x223137).into()
}
pub fn bg_hover() -> Hsla {
    rgb(0x304048).into()
}
pub fn bg_active() -> Hsla {
    rgb(0x253a35).into()
}
pub fn text_primary() -> Hsla {
    rgb(0xf1f5f3).into()
}
pub fn text_secondary() -> Hsla {
    rgb(0xb4c3c4).into()
}
pub fn text_muted() -> Hsla {
    rgb(0x97a9ad).into()
}
pub fn accent_blue() -> Hsla {
    rgb(0xb2edc1).into()
}
pub fn accent_cyan() -> Hsla {
    rgb(0x81cefa).into()
}
pub fn accent_green() -> Hsla {
    rgb(0x96e7ad).into()
}
pub fn accent_yellow() -> Hsla {
    rgb(0xe5bc78).into()
}
pub fn accent_red() -> Hsla {
    rgb(0xf29696).into()
}
pub fn button_primary() -> Hsla {
    rgb(0xb2edc1).into()
}
pub fn button_hover() -> Hsla {
    rgb(0xc6f7d1).into()
}
pub fn border_default() -> Hsla {
    rgb(0x304048).into()
}
pub fn border_card() -> Hsla {
    rgb(0x304048).into()
}
pub fn border_active() -> Hsla {
    rgb(0xb2edc1).into()
}
pub fn corner_sm() -> Pixels {
    px(6.0)
}
pub fn corner_md() -> Pixels {
    px(10.0)
}
pub fn corner_lg() -> Pixels {
    px(12.0)
}
pub fn corner_xl() -> Pixels {
    px(16.0)
}
