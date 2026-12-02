//! Shared visual tokens for the native desktop interface.
use gpui::*;
use serde::{Deserialize, Serialize};
use std::cell::Cell;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub enum ColorTheme {
    #[default]
    Standard,
    Dark,
    Light,
    Ocean,
    Plum,
}
thread_local! { static CURRENT: Cell<ColorTheme> = const { Cell::new(ColorTheme::Standard) }; }
pub fn apply(value: ColorTheme) {
    CURRENT.set(value);
}
pub fn current() -> ColorTheme {
    CURRENT.get()
}

struct Palette {
    base: u32,
    surface: u32,
    inset: u32,
    raised: u32,
    hover: u32,
    selected: u32,
    text: u32,
    secondary: u32,
    muted: u32,
    accent: u32,
    button: u32,
    button_hover: u32,
    border: u32,
    illustration: u32,
}
impl ColorTheme {
    pub const ALL: [Self; 5] = [
        Self::Standard,
        Self::Dark,
        Self::Light,
        Self::Ocean,
        Self::Plum,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Standard => "Standard",
            Self::Dark => "Dark",
            Self::Light => "Light",
            Self::Ocean => "Ocean",
            Self::Plum => "Plum",
        }
    }
    pub fn swatch(self) -> Hsla {
        rgb(self.palette().button).into()
    }
    fn palette(self) -> Palette {
        match self {
            Self::Standard => Palette {
                base: 0x121b20,
                surface: 0x19252b,
                inset: 0x10191e,
                raised: 0x223137,
                hover: 0x304048,
                selected: 0x253a35,
                text: 0xf1f5f3,
                secondary: 0xb4c3c4,
                muted: 0x97a9ad,
                accent: 0xb2edc1,
                button: 0xb2edc1,
                button_hover: 0xc6f7d1,
                border: 0x304048,
                illustration: 0x1c3034,
            },
            Self::Dark => Palette {
                base: 0x121314,
                surface: 0x1b1d1f,
                inset: 0x0d0e10,
                raised: 0x282a2c,
                hover: 0x34373a,
                selected: 0x33363a,
                text: 0xf3f3f4,
                secondary: 0xc4c6c9,
                muted: 0xa1a4aa,
                accent: 0xd8dcdf,
                button: 0xd8dcdf,
                button_hover: 0xe9ecee,
                border: 0x36383b,
                illustration: 0x222528,
            },
            Self::Light => Palette {
                base: 0xf4f7f6,
                surface: 0xffffff,
                inset: 0xeaf1ee,
                raised: 0xe8efed,
                hover: 0xdce9e2,
                selected: 0xd4eadd,
                text: 0x192b24,
                secondary: 0x3c544a,
                muted: 0x53695d,
                accent: 0x205d40,
                button: 0x225f42,
                button_hover: 0x194a33,
                border: 0xbdcfc5,
                illustration: 0xe5f1ea,
            },
            Self::Ocean => Palette {
                base: 0x101c2c,
                surface: 0x16283d,
                inset: 0x0c1725,
                raised: 0x203750,
                hover: 0x2a4662,
                selected: 0x204460,
                text: 0xeff5fb,
                secondary: 0xb6c9de,
                muted: 0x97b0c8,
                accent: 0x9ed9ff,
                button: 0x9ed9ff,
                button_hover: 0xbbe5ff,
                border: 0x31485f,
                illustration: 0x1b3347,
            },
            Self::Plum => Palette {
                base: 0x211a26,
                surface: 0x2c2334,
                inset: 0x19141e,
                raised: 0x3a2c43,
                hover: 0x493650,
                selected: 0x4a3453,
                text: 0xf6f1f7,
                secondary: 0xd0bfd4,
                muted: 0xb59fbc,
                accent: 0xe5b8ed,
                button: 0xe5b8ed,
                button_hover: 0xf0d0f6,
                border: 0x493b50,
                illustration: 0x382a40,
            },
        }
    }
}
pub fn bg_base() -> Hsla {
    rgb(current().palette().base).into()
}
pub fn bg_surface() -> Hsla {
    rgb(current().palette().surface).into()
}
pub fn bg_inset() -> Hsla {
    rgb(current().palette().inset).into()
}
pub fn bg_elevated() -> Hsla {
    rgb(current().palette().raised).into()
}
pub fn bg_hover() -> Hsla {
    rgb(current().palette().hover).into()
}
pub fn bg_active() -> Hsla {
    rgb(current().palette().selected).into()
}
pub fn text_primary() -> Hsla {
    rgb(current().palette().text).into()
}
pub fn text_secondary() -> Hsla {
    rgb(current().palette().secondary).into()
}
pub fn text_muted() -> Hsla {
    rgb(current().palette().muted).into()
}
pub fn accent_blue() -> Hsla {
    rgb(current().palette().accent).into()
}
pub fn button_primary() -> Hsla {
    rgb(current().palette().button).into()
}
pub fn button_hover() -> Hsla {
    rgb(current().palette().button_hover).into()
}
pub fn border_default() -> Hsla {
    rgb(current().palette().border).into()
}
pub fn border_card() -> Hsla {
    rgb(current().palette().border).into()
}
pub fn border_active() -> Hsla {
    rgb(current().palette().accent).into()
}
pub fn illustration() -> Hsla {
    rgb(current().palette().illustration).into()
}
fn contrast(dark: u32, light: u32) -> Hsla {
    rgb(if current() == ColorTheme::Light {
        light
    } else {
        dark
    })
    .into()
}
pub fn accent_cyan() -> Hsla {
    contrast(0x81cefa, 0x125b88)
}
pub fn accent_green() -> Hsla {
    contrast(0x96e7ad, 0x1b7047)
}
pub fn accent_yellow() -> Hsla {
    contrast(0xe5bc78, 0x805000)
}
pub fn accent_red() -> Hsla {
    contrast(0xf29696, 0xa22b3c)
}
pub fn button_text() -> Hsla {
    contrast(0x14231d, 0xffffff)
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
