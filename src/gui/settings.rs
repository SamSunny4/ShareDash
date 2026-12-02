use super::{
    app::ShareDashApp,
    theme,
    widgets::{action_button, panel, section_title},
};
use gpui::*;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Preferences {
    pub name: Option<String>,
    pub theme: theme::ColorTheme,
    pub folder: Option<PathBuf>,
    pub reduce_motion: bool,
    pub follow_incoming: bool,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            name: None,
            theme: theme::ColorTheme::Standard,
            folder: None,
            reduce_motion: false,
            follow_incoming: true,
        }
    }
}
impl Preferences {
    fn path() -> PathBuf {
        std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("sharedash_data"))
            .join("ShareDash")
            .join("preferences.json")
    }
    pub(super) fn load() -> anyhow::Result<Self> {
        match fs::read(Self::path()) {
            Ok(data) => Ok(serde_json::from_slice(&data).unwrap_or_else(|e| {
                tracing::warn!("Invalid desktop preferences: {e}");
                Self::default()
            })),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.into()),
        }
    }
    pub(super) fn destination(&self) -> PathBuf {
        self.folder
            .clone()
            .unwrap_or_else(crate::server::api::default_receive_directory)
    }
    fn save(&self) -> anyhow::Result<()> {
        let path = Self::path();
        let parent = path.parent().unwrap();
        fs::create_dir_all(parent)?;
        let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
        serde_json::to_writer_pretty(tmp.as_file_mut(), self)?;
        tmp.flush()?;
        tmp.as_file().sync_all()?;
        tmp.persist(path)?;
        Ok(())
    }
}

pub(super) fn system_motion_enabled() -> bool {
    #[cfg(windows)]
    {
        #[link(name = "user32")]
        extern "system" {
            fn SystemParametersInfoW(
                action: u32,
                param: u32,
                value: *mut std::ffi::c_void,
                flags: u32,
            ) -> i32;
        }
        const SPI_GETCLIENTAREAANIMATION: u32 = 0x1042;
        let mut enabled = 1i32;
        // The SPI call writes one BOOL and does not retain the pointer.
        unsafe {
            SystemParametersInfoW(
                SPI_GETCLIENTAREAANIMATION,
                0,
                (&mut enabled as *mut i32).cast(),
                0,
            );
        }
        enabled != 0
    }
    #[cfg(not(windows))]
    {
        true
    }
}

fn valid_name(value: &str) -> anyhow::Result<String> {
    let name = value.trim();
    anyhow::ensure!(
        !name.is_empty() && name.chars().count() <= 64 && !name.chars().any(char::is_control),
        "Use a name between 1 and 64 characters."
    );
    Ok(name.to_owned())
}

fn writable_folder(path: &Path) -> anyhow::Result<()> {
    anyhow::ensure!(
        path.is_absolute() && path.is_dir(),
        "Choose an existing folder."
    );
    tempfile::NamedTempFile::new_in(path)
        .map_err(|e| anyhow::anyhow!("Cannot save files in this folder: {e}"))?;
    Ok(())
}

#[cfg(windows)]
fn ask_name(current: String) -> anyhow::Result<Option<String>> {
    use std::os::windows::process::CommandExt;
    let script = r#"
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding($false)
Add-Type -AssemblyName Microsoft.VisualBasic
$value = [Microsoft.VisualBasic.Interaction]::InputBox('Name shown to nearby devices', 'Rename this PC in ShareDash', $env:SHAREDASH_RENAME_VALUE)
[Console]::Write($value)
"#;
    let out = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-STA", "-Command", script])
        .env("SHAREDASH_RENAME_VALUE", current)
        .creation_flags(0x08000000)
        .output()?;
    anyhow::ensure!(out.status.success(), "The rename dialog could not open.");
    let value = String::from_utf8(out.stdout)?;
    if value.is_empty() {
        Ok(None)
    } else {
        valid_name(&value).map(Some)
    }
}
#[cfg(not(windows))]
fn ask_name(_: String) -> anyhow::Result<Option<String>> {
    anyhow::bail!("The desktop name dialog requires Windows.")
}

fn row(title: &str, value: String, action: impl IntoElement) -> Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap_3()
        .py_3()
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .flex()
                .flex_col()
                .gap_1()
                .child(section_title(title))
                .child(
                    div()
                        .text_sm()
                        .text_color(theme::text_secondary())
                        .child(value),
                ),
        )
        .child(action)
}

impl ShareDashApp {
    fn save_setting(&mut self, edit: impl FnOnce(&mut Preferences), cx: &mut Context<Self>) {
        let mut next = self.preferences.clone();
        edit(&mut next);
        match next.save() {
            Ok(()) => {
                if next.name != self.preferences.name {
                    if let Some(name) = &next.name {
                        *self.engine.state.pairing_mgr.device_name.lock() = name.clone();
                        self.home_status.device_name = name.clone();
                    }
                }
                *self.engine.state.receive_directory.lock() = next.destination();
                theme::apply(next.theme);
                self.preferences = next;
                self.settings_error = None;
            }
            Err(e) => self.settings_error = Some(format!("Could not save settings: {e}")),
        }
        cx.notify();
    }
    fn edit_setting<T: Send + 'static>(
        &mut self,
        cx: &mut Context<Self>,
        pick: impl FnOnce() -> anyhow::Result<Option<T>> + Send + 'static,
        apply: impl FnOnce(&mut Preferences, T) + 'static,
    ) {
        if self.settings_dialog {
            return;
        }
        self.settings_dialog = true;
        self.settings_error = None;
        let (tx, rx) = futures::channel::oneshot::channel();
        std::thread::spawn(move || {
            let _ = tx.send(pick());
        });
        cx.spawn(async move |this, cx| {
            let result = rx
                .await
                .unwrap_or_else(|_| Err(anyhow::anyhow!("Dialog closed unexpectedly.")));
            let _ = this.update(cx, |view, cx| {
                view.settings_dialog = false;
                match result {
                    Ok(Some(value)) => view.save_setting(|p| apply(p, value), cx),
                    Ok(None) => (),
                    Err(e) => view.settings_error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub(super) fn settings_view(&self, cx: &mut Context<Self>) -> Div {
        let name = self.home_status.device_name.clone();
        let folder = self.preferences.destination();
        let rename = action_button("settings-name", "Rename", false).on_click(cx.listener(
            |this, _, _, cx| {
                let current = this.home_status.device_name.clone();
                this.edit_setting(cx, move || ask_name(current), |p, name| p.name = Some(name));
            },
        ));
        let change = action_button("settings-folder", "Choose folder", false).on_click(
            cx.listener(|this, _, _, cx| {
                let current = this.preferences.destination();
                this.edit_setting(
                    cx,
                    move || {
                        let mut dialog = rfd::FileDialog::new();
                        if let Some(start) = current.ancestors().find(|p| p.is_dir()) {
                            dialog = dialog.set_directory(start);
                        }
                        let Some(path) = dialog.pick_folder() else {
                            return Ok(None);
                        };
                        writable_folder(&path)?;
                        Ok(Some(path))
                    },
                    |p, path| p.folder = Some(path),
                );
            }),
        );
        let mut folder_actions = div().flex().gap_2().child(change);
        if self.preferences.folder.is_some() {
            folder_actions = folder_actions.child(
                action_button("settings-default", "Use default", false).on_click(
                    cx.listener(|this, _, _, cx| this.save_setting(|p| p.folder = None, cx)),
                ),
            );
        }
        let motion = action_button(
            "settings-motion",
            if self.preferences.reduce_motion {
                "On"
            } else {
                "Off"
            },
            self.preferences.reduce_motion,
        )
        .on_click(cx.listener(|this, _, _, cx| {
            this.save_setting(|p| p.reduce_motion = !p.reduce_motion, cx)
        }));
        let follow = action_button(
            "settings-follow",
            if self.preferences.follow_incoming {
                "On"
            } else {
                "Off"
            },
            self.preferences.follow_incoming,
        )
        .on_click(cx.listener(|this, _, _, cx| {
            this.save_setting(|p| p.follow_incoming = !p.follow_incoming, cx)
        }));
        let themes =
            div()
                .flex()
                .flex_wrap()
                .gap_2()
                .children(theme::ColorTheme::ALL.into_iter().map(|choice| {
                    let selected = self.preferences.theme == choice;
                    div()
                        .id(SharedString::from(format!("theme-{}", choice.label())))
                        .tab_index(0)
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .gap_2()
                        .px_3()
                        .py_2()
                        .rounded_md()
                        .border_1()
                        .bg(if selected {
                            theme::bg_active()
                        } else {
                            theme::bg_inset()
                        })
                        .border_color(if selected {
                            theme::border_active()
                        } else {
                            theme::border_card()
                        })
                        .hover(|s| s.bg(theme::bg_hover()))
                        .focus(|s| s.border_color(theme::border_active()))
                        .child(div().size(px(13.)).rounded_full().bg(choice.swatch()))
                        .child(choice.label())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.save_setting(|p| p.theme = choice, cx)
                        }))
                }));
        let mut root = div()
            .flex()
            .flex_col()
            .gap_5()
            .p_6()
            .child(
                div()
                    .text_size(px(30.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Settings"),
            )
            .child(panel().child(row("Device name", name, rename)).child(row(
                "Save received files to",
                folder.display().to_string(),
                folder_actions,
            )))
            .child(panel().child(section_title("Color theme")).child(themes))
            .child(
                panel()
                    .child(row(
                        "Open Receive automatically",
                        "Show an incoming transfer when it starts.".into(),
                        follow,
                    ))
                    .child(row(
                        "Reduce motion",
                        if self.system_motion {
                            "Keep connection indicators still.".into()
                        } else {
                            "Windows animation effects are off.".into()
                        },
                        motion,
                    )),
            );
        if let Some(err) = &self.settings_error {
            root = root.child(
                div()
                    .text_sm()
                    .text_color(theme::accent_red())
                    .child(err.clone()),
            );
        }
        root
    }
}
