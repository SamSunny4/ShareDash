#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::fs;
use std::path::{Path, PathBuf};

use futures::StreamExt;
use gpui::*;
use sharedash::gui::theme;

const BACKEND_SETUP_EXE: &[u8] = include_bytes!("../../target/installer/ShareDash-Backend.exe");

// Ocean-Standard palette tokens (sourced from sharedash::gui::theme::ColorTheme::Standard)
const BG_WINDOW: u32 = 0x101c2c;
const BG_SIDEBAR: u32 = 0x16283d;
const BG_FOOTER: u32 = 0x0c1725;
const BG_INPUT: u32 = 0x0c1725;
const BG_BTN_SECONDARY: u32 = 0x203750;
const BG_BTN_SECONDARY_HOVER: u32 = 0x2a4662;
const ACCENT_MINT: u32 = 0x9ed9ff;
const ACCENT_MINT_HOVER: u32 = 0xbbe5ff;
const ACCENT_MINT_INK: u32 = 0x0f1a24;
const CHECK_INK: u32 = 0x0f1a24;
const TEXT_HEADING: u32 = 0xeff5fb;
const TEXT_SECTION: u32 = 0xeff5fb;
const TEXT_BODY: u32 = 0xdbe8f5;
const TEXT_SECONDARY: u32 = 0x97b0c8;
const TEXT_TITLEBAR: u32 = 0xb6c9de;
const BORDER_SUBTLE: u32 = 0x31485f;
const BORDER_INPUT: u32 = 0x31485f;
const BORDER_CONTROL: u32 = 0x526f8e;
const STATUS_WARN: u32 = 0xe5bc78;
const STATUS_ERROR: u32 = 0xf29696;

#[derive(Clone, Debug, PartialEq, Eq)]
enum SetupStage {
    Configure,
    Installing,
    Finished { success: bool, detail: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NetworkScope {
    AllNetworks,
    PrivateOnly,
    SkipFirewall,
}

impl NetworkScope {
    fn next(self) -> Self {
        match self {
            Self::AllNetworks => Self::PrivateOnly,
            Self::PrivateOnly => Self::SkipFirewall,
            Self::SkipFirewall => Self::AllNetworks,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::AllNetworks => "All networks (Recommended) \u{25be}",
            Self::PrivateOnly => "Private networks \u{25be}",
            Self::SkipFirewall => "Skip firewall rules \u{25be}",
        }
    }

    fn summary(self) -> &'static str {
        match self {
            Self::AllNetworks => "Inbound/Outbound allowed on Private, Public & Domain (TCP 54321, 54325 & UDP 54320)",
            Self::PrivateOnly => "Inbound/Outbound allowed on Private networks (TCP 54321, 54325 & UDP 54320)",
            Self::SkipFirewall => "No Windows Defender Firewall rules configured",
        }
    }
}

#[derive(Clone, Debug)]
enum InstallEvent {
    Progress { percent: u8, message: String },
    Done { success: bool, detail: String },
}

struct InstallOptions {
    install_dir: PathBuf,
    context_menu: bool,
    send_to: bool,
    desktop_icon: bool,
    add_to_path: bool,
    auto_start: bool,
    network_scope: NetworkScope,
    launch_after: bool,
}

impl Default for InstallOptions {
    fn default() -> Self {
        Self {
            install_dir: default_install_dir(),
            context_menu: true,
            send_to: true,
            desktop_icon: true,
            add_to_path: true,
            auto_start: false,
            network_scope: NetworkScope::AllNetworks,
            launch_after: true,
        }
    }
}

impl InstallOptions {
    fn inno_tasks(&self) -> String {
        let mut tasks = Vec::new();
        if self.context_menu {
            tasks.push("contextmenu");
        }
        if self.send_to {
            tasks.push("sendto");
        }
        match self.network_scope {
            NetworkScope::AllNetworks => tasks.push("firewall"),
            NetworkScope::PrivateOnly => tasks.push("firewall_private"),
            NetworkScope::SkipFirewall => {}
        }
        if self.desktop_icon {
            tasks.push("desktopicon");
        }
        if self.add_to_path {
            tasks.push("addtopath");
        }
        if self.auto_start {
            tasks.push("autostart");
        }
        tasks.join(",")
    }
}

fn default_install_dir() -> PathBuf {
    std::env::var_os("ProgramFiles")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files"))
        .join("ShareDash")
}

struct SetupApp {
    stage: SetupStage,
    options: InstallOptions,
    browsing_dir: bool,
    notice: Option<(String, bool)>,
    progress_pct: u8,
    progress_message: String,
}

impl SetupApp {
    fn new() -> Self {
        theme::apply(theme::ColorTheme::Standard);
        Self {
            stage: SetupStage::Configure,
            options: InstallOptions::default(),
            browsing_dir: false,
            notice: None,
            progress_pct: 0,
            progress_message: "Waiting to start...".to_owned(),
        }
    }

    fn pick_install_folder(&mut self, cx: &mut Context<Self>) {
        if self.browsing_dir {
            return;
        }
        self.browsing_dir = true;
        self.notice = None;
        let current = self.options.install_dir.clone();
        let (tx, rx) = futures::channel::oneshot::channel();
        std::thread::spawn(move || {
            let mut dialog = rfd::FileDialog::new();
            if let Some(existing) = current.ancestors().find(|p| p.is_dir()) {
                dialog = dialog.set_directory(existing);
            }
            let _ = tx.send(dialog.pick_folder());
        });

        cx.spawn(async move |this, cx| {
            let picked = rx.await.ok().flatten();
            let _ = this.update(cx, |view, cx| {
                view.browsing_dir = false;
                if let Some(dir) = picked {
                    let final_dir = if dir
                        .file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.eq_ignore_ascii_case("ShareDash"))
                    {
                        dir
                    } else {
                        dir.join("ShareDash")
                    };
                    view.options.install_dir = final_dir;
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn start_install(&mut self, cx: &mut Context<Self>) {
        if !self.options.install_dir.is_absolute() {
            self.notice = Some((
                "Choose an absolute installation folder path.".to_owned(),
                true,
            ));
            cx.notify();
            return;
        }

        self.notice = None;
        self.stage = SetupStage::Installing;
        self.progress_pct = 5;
        self.progress_message = "Requesting administrator permission...".to_owned();
        cx.notify();

        let install_dir = self.options.install_dir.clone();
        let tasks = self.options.inno_tasks();
        let (tx, mut rx) = futures::channel::mpsc::unbounded::<InstallEvent>();

        std::thread::spawn(move || {
            run_elevated_backend(install_dir, tasks, tx);
        });

        cx.spawn(async move |this, cx| {
            while let Some(ev) = rx.next().await {
                let alive = this.update(cx, |view, cx| {
                    match ev {
                        InstallEvent::Progress { percent, message } => {
                            view.progress_pct = percent;
                            view.progress_message = message;
                        }
                        InstallEvent::Done { success, detail } => {
                            if success {
                                view.progress_pct = 100;
                                view.progress_message = "Installation complete!".to_owned();
                                view.stage = SetupStage::Finished {
                                    success: true,
                                    detail,
                                };
                            } else if detail == "UAC_CANCELLED" {
                                view.stage = SetupStage::Configure;
                                view.notice = Some((
                                    "Administrator permission was cancelled. Click Install to retry."
                                        .to_owned(),
                                    false,
                                ));
                            } else {
                                view.stage = SetupStage::Finished {
                                    success: false,
                                    detail,
                                };
                            }
                        }
                    }
                    cx.notify();
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    fn finish_and_close(&self, cx: &mut App) {
        if let SetupStage::Finished { success: true, .. } = &self.stage {
            if self.options.launch_after {
                let gui_exe = self.options.install_dir.join("sharedash-gui.exe");
                if gui_exe.is_file() {
                    let _ = std::process::Command::new(&gui_exe)
                        .current_dir(&self.options.install_dir)
                        .spawn();
                }
            }
        }
        cx.quit();
    }

    fn sidebar_mark(&self) -> Div {
        // Matches the 3-node multipath ShareDash mark from output/previews/download.svg
        let graphic = canvas(
            |_, _, _| (),
            |bounds, _, window, _| {
                let p = |x: f32, y: f32| {
                    point(bounds.origin.x + px(x), bounds.origin.y + px(y))
                };
                for (y, color) in [(13.0, 0x20a8bd), (43.0, 0x3b82f6)] {
                    let mut path = PathBuilder::stroke(px(4.5));
                    path.move_to(p(16.0, 28.0));
                    path.line_to(p(44.0, y));
                    if let Ok(built) = path.build() {
                        window.paint_path(built, rgb(color));
                    }
                }
                for (cx, cy, r, color) in [
                    (16.0, 28.0, 10.5, 0x468aff),
                    (44.0, 13.0, 8.5, 0x13b2c8),
                    (44.0, 43.0, 8.5, 0x1eb68d),
                    (16.0, 28.0, 3.6, 0xffffff),
                ] {
                    window.paint_quad(
                        fill(
                            Bounds::new(p(cx - r, cy - r), size(px(r * 2.0), px(r * 2.0))),
                            rgb(color),
                        )
                        .corner_radii(px(r)),
                    );
                }
            },
        )
        .w(px(60.0))
        .h(px(56.0));

        div().flex().items_center().child(graphic)
    }

    fn step_row(&self, step_idx: u8, label: &'static str) -> Div {
        let current = match &self.stage {
            SetupStage::Configure => 1,
            SetupStage::Installing => 2,
            SetupStage::Finished { .. } => 3,
        };
        let is_done = step_idx < current || (step_idx == 3 && matches!(self.stage, SetupStage::Finished { success: true, .. }));
        let is_active = step_idx == current;
        let highlighted = is_done || is_active;

        let circle = div()
            .size(px(18.0))
            .flex_shrink_0()
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .border_1()
            .border_color(if highlighted {
                rgb(ACCENT_MINT)
            } else {
                rgb(BORDER_CONTROL)
            })
            .bg(if highlighted {
                rgb(ACCENT_MINT)
            } else {
                rgba(0x00000000)
            })
            .text_size(px(10.0))
            .text_color(rgb(CHECK_INK))
            .font_family("Segoe Fluent Icons")
            .child(if is_done { "\u{e73e}" } else { "" });

        div()
            .flex()
            .items_center()
            .gap_3()
            .child(circle)
            .child(
                div()
                    .text_size(px(14.0))
                    .font_weight(if highlighted {
                        FontWeight::MEDIUM
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(if highlighted {
                        rgb(ACCENT_MINT)
                    } else {
                        rgb(TEXT_SECONDARY)
                    })
                    .child(label),
            )
    }

    fn render_sidebar(&self) -> Div {
        div()
            .w(px(220.0))
            .flex_shrink_0()
            .h_full()
            .bg(rgb(BG_SIDEBAR))
            .border_r_1()
            .border_color(rgb(BORDER_SUBTLE))
            .p(px(24.0))
            .flex()
            .flex_col()
            .child(self.sidebar_mark())
            .child(
                div()
                    .mt_3()
                    .text_size(px(20.0))
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(TEXT_HEADING))
                    .child("ShareDash"),
            )
            .child(
                div()
                    .mt_1()
                    .text_size(px(12.0))
                    .text_color(rgb(TEXT_SECONDARY))
                    .child(concat!("Version ", env!("CARGO_PKG_VERSION"))),
            )
            .child(
                div()
                    .mt(px(32.0))
                    .flex()
                    .flex_col()
                    .gap(px(18.0))
                    .child(self.step_row(1, "Configuration"))
                    .child(self.step_row(2, "Installation"))
                    .child(self.step_row(3, "Complete")),
            )
    }

    fn render_checkbox(
        &self,
        id: &'static str,
        label: &'static str,
        checked: bool,
        on_toggle: impl Fn(&mut Self, &ClickEvent, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        div()
            .id(SharedString::from(id))
            .tab_index(0)
            .cursor_pointer()
            .flex()
            .items_center()
            .gap(px(12.0))
            .py(px(4.0))
            .rounded(px(6.0))
            .hover(|s| s.opacity(0.92))
            .child(
                div()
                    .size(px(18.0))
                    .flex_shrink_0()
                    .rounded(px(4.0))
                    .border_1()
                    .border_color(if checked {
                        rgb(ACCENT_MINT)
                    } else {
                        rgb(BORDER_CONTROL)
                    })
                    .bg(if checked {
                        rgb(ACCENT_MINT)
                    } else {
                        rgba(0x00000000)
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(11.0))
                    .font_family("Segoe Fluent Icons")
                    .text_color(rgb(CHECK_INK))
                    .child(if checked { "\u{e73e}" } else { "" }),
            )
            .child(
                div()
                    .text_size(px(14.0))
                    .text_color(rgb(TEXT_BODY))
                    .child(label),
            )
            .on_click(cx.listener(on_toggle))
    }

    fn secondary_button(&self, id: &'static str, label: &'static str) -> Stateful<Div> {
        div()
            .id(SharedString::from(id))
            .tab_index(0)
            .cursor_pointer()
            .h(px(36.0))
            .px(px(18.0))
            .rounded(px(6.0))
            .bg(rgb(BG_BTN_SECONDARY))
            .hover(|s| s.bg(rgb(BG_BTN_SECONDARY_HOVER)))
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(14.0))
            .text_color(rgb(TEXT_SECTION))
            .child(label)
    }

    fn primary_button(&self, id: &'static str, label: &'static str) -> Stateful<Div> {
        div()
            .id(SharedString::from(id))
            .tab_index(0)
            .cursor_pointer()
            .h(px(36.0))
            .px(px(22.0))
            .rounded(px(6.0))
            .bg(rgb(ACCENT_MINT))
            .hover(|s| s.bg(rgb(ACCENT_MINT_HOVER)))
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(14.0))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(rgb(ACCENT_MINT_INK))
            .child(label)
    }

    fn render_configure_content(&self, cx: &mut Context<Self>) -> Div {
        let dir_display = self.options.install_dir.display().to_string();

        let mut content = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.0))
            .p(px(24.0))
            .child(
                div()
                    .text_size(px(24.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(TEXT_HEADING))
                    .child("Install ShareDash"),
            )
            .child(
                div()
                    .mt_1()
                    .text_size(px(12.0))
                    .text_color(rgb(TEXT_SECONDARY))
                    .child("Configure your installation preferences."),
            )
            .child(
                div()
                    .mt(px(20.0))
                    .text_size(px(14.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(TEXT_SECTION))
                    .child("Installation location"),
            )
            .child(
                div()
                    .mt(px(8.0))
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .h(px(36.0))
                            .px(px(12.0))
                            .rounded(px(6.0))
                            .bg(rgb(BG_INPUT))
                            .border_1()
                            .border_color(rgb(BORDER_INPUT))
                            .flex()
                            .items_center()
                            .child(
                                div()
                                    .text_size(px(14.0))
                                    .text_color(rgb(TEXT_BODY))
                                    .truncate()
                                    .child(dir_display),
                            ),
                    )
                    .child(
                        self.secondary_button(
                            "setup-browse",
                            if self.browsing_dir {
                                "Opening..."
                            } else {
                                "Browse"
                            },
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.pick_install_folder(cx);
                        })),
                    ),
            )
            .child(
                div()
                    .mt(px(20.0))
                    .text_size(px(14.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(TEXT_SECTION))
                    .child("Windows integration"),
            )
            .child(
                div()
                    .mt(px(8.0))
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(self.render_checkbox(
                        "opt-context-menu",
                        "Explorer context menu (Share via ShareDash)",
                        self.options.context_menu,
                        |this, _, _, cx| {
                            this.options.context_menu = !this.options.context_menu;
                            cx.notify();
                        },
                        cx,
                    ))
                    .child(self.render_checkbox(
                        "opt-send-to",
                        "Explorer Send to menu",
                        self.options.send_to,
                        |this, _, _, cx| {
                            this.options.send_to = !this.options.send_to;
                            cx.notify();
                        },
                        cx,
                    ))
                    .child(self.render_checkbox(
                        "opt-desktop",
                        "Create desktop shortcut",
                        self.options.desktop_icon,
                        |this, _, _, cx| {
                            this.options.desktop_icon = !this.options.desktop_icon;
                            cx.notify();
                        },
                        cx,
                    ))
                    .child(self.render_checkbox(
                        "opt-path",
                        "Add CLI to system PATH",
                        self.options.add_to_path,
                        |this, _, _, cx| {
                            this.options.add_to_path = !this.options.add_to_path;
                            cx.notify();
                        },
                        cx,
                    ))
                    .child(self.render_checkbox(
                        "opt-autostart",
                        "Launch at Windows sign-in",
                        self.options.auto_start,
                        |this, _, _, cx| {
                            this.options.auto_start = !this.options.auto_start;
                            cx.notify();
                        },
                        cx,
                    )),
            )
            .child(div().mt(px(14.0)).h(px(1.0)).w_full().bg(rgb(BORDER_SUBTLE)))
            .child(
                div()
                    .mt(px(14.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_size(px(14.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(TEXT_SECTION))
                                    .child("Network permissions"),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(rgb(TEXT_SECONDARY))
                                    .child(self.options.network_scope.summary()),
                            ),
                    )
                    .child(
                        div()
                            .id("opt-network-scope")
                            .tab_index(0)
                            .cursor_pointer()
                            .flex_shrink_0()
                            .px(px(10.0))
                            .py(px(6.0))
                            .rounded(px(6.0))
                            .hover(|s| s.bg(rgb(BG_BTN_SECONDARY)))
                            .text_size(px(12.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(ACCENT_MINT))
                            .child(self.options.network_scope.label())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.options.network_scope = this.options.network_scope.next();
                                cx.notify();
                            })),
                    ),
            );

        if let Some((msg, is_err)) = &self.notice {
            content = content.child(
                div()
                    .mt(px(12.0))
                    .px(px(12.0))
                    .py(px(8.0))
                    .rounded(px(6.0))
                    .bg(rgb(BG_INPUT))
                    .border_1()
                    .border_color(rgb(if *is_err {
                        STATUS_ERROR
                    } else {
                        STATUS_WARN
                    }))
                    .text_size(px(12.0))
                    .text_color(rgb(if *is_err {
                        STATUS_ERROR
                    } else {
                        STATUS_WARN
                    }))
                    .child(msg.clone()),
            );
        }

        content
    }

    fn render_installing_content(&self) -> Div {
        let pct = (f32::from(self.progress_pct) / 100.0).clamp(0.0, 1.0);
        let step_line = |done_at: u8, active_at: u8, label: &'static str| {
            let color = if self.progress_pct >= done_at {
                rgb(ACCENT_MINT)
            } else if self.progress_pct >= active_at {
                rgb(TEXT_BODY)
            } else {
                rgb(TEXT_SECONDARY)
            };
            let prefix = if self.progress_pct >= done_at {
                "\u{e73e}"
            } else if self.progress_pct >= active_at {
                "\u{e768}"
            } else {
                "\u{ea3a}"
            };
            div()
                .flex()
                .items_center()
                .gap(px(10.0))
                .child(
                    div()
                        .w(px(16.0))
                        .font_family("Segoe Fluent Icons")
                        .text_size(px(12.0))
                        .text_color(color)
                        .child(prefix),
                )
                .child(div().text_size(px(14.0)).text_color(color).child(label))
        };

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.0))
            .p(px(24.0))
            .child(
                div()
                    .text_size(px(24.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(TEXT_HEADING))
                    .child("Installing ShareDash"),
            )
            .child(
                div()
                    .mt_1()
                    .text_size(px(12.0))
                    .text_color(rgb(TEXT_SECONDARY))
                    .child("Please keep this window open until installation finishes."),
            )
            .child(
                div()
                    .mt(px(24.0))
                    .p(px(20.0))
                    .rounded(px(8.0))
                    .bg(rgb(BG_SIDEBAR))
                    .border_1()
                    .border_color(rgb(BORDER_SUBTLE))
                    .flex()
                    .flex_col()
                    .gap(px(14.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(14.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(TEXT_SECTION))
                                    .child(self.progress_message.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(14.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(ACCENT_MINT))
                                    .child(format!("{}%", self.progress_pct)),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(px(8.0))
                            .rounded_full()
                            .bg(rgb(BG_INPUT))
                            .overflow_hidden()
                            .child(
                                div()
                                    .h_full()
                                    .w(relative(pct))
                                    .rounded_full()
                                    .bg(rgb(ACCENT_MINT)),
                            ),
                    )
                    .child(div().h(px(1.0)).w_full().bg(rgb(BORDER_SUBTLE)))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(10.0))
                            .child(step_line(20, 5, "Stopping active instances & preparing destination"))
                            .child(step_line(72, 20, "Copying ShareDash Desktop & CLI binaries"))
                            .child(step_line(82, 72, "Registering Explorer right-click & SendTo entries"))
                            .child(step_line(100, 82, "Applying Windows Defender Firewall & PATH rules")),
                    ),
            )
    }

    fn render_finished_content(
        &self,
        success: bool,
        detail: &str,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut container = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.0))
            .p(px(24.0))
            .child(
                div()
                    .text_size(px(24.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(if success { TEXT_HEADING } else { STATUS_ERROR }))
                    .child(if success {
                        "ShareDash is installed"
                    } else {
                        "Installation did not complete"
                    }),
            )
            .child(
                div()
                    .mt_1()
                    .text_size(px(12.0))
                    .text_color(rgb(TEXT_SECONDARY))
                    .child(detail.to_owned()),
            );

        if success {
            let summary_row = |label: &'static str, value: String| {
                div()
                    .flex()
                    .justify_between()
                    .gap_4()
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(rgb(TEXT_SECONDARY))
                            .child(label),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(rgb(TEXT_BODY))
                            .truncate()
                            .child(value),
                    )
            };

            let mut card = div()
                .mt(px(22.0))
                .p(px(20.0))
                .rounded(px(8.0))
                .bg(rgb(BG_SIDEBAR))
                .border_1()
                .border_color(rgb(BORDER_SUBTLE))
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(summary_row(
                    "Install folder",
                    self.options.install_dir.display().to_string(),
                ));

            if self.options.context_menu {
                card = card.child(summary_row(
                    "Explorer menu",
                    "Right-click -> Show more options -> Share via ShareDash".to_owned(),
                ));
            }
            if self.options.network_scope != NetworkScope::SkipFirewall {
                card = card.child(summary_row(
                    "Firewall",
                    self.options.network_scope.summary().to_owned(),
                ));
            }

            container = container.child(card).child(
                div().mt(px(18.0)).child(self.render_checkbox(
                    "opt-launch-now",
                    "Launch ShareDash now",
                    self.options.launch_after,
                    |this, _, _, cx| {
                        this.options.launch_after = !this.options.launch_after;
                        cx.notify();
                    },
                    cx,
                )),
            );
        }

        container
    }

    fn render_footer(&self, cx: &mut Context<Self>) -> Div {
        let left_text = match &self.stage {
            SetupStage::Configure => "Administrator access required",
            SetupStage::Installing => "Applying system changes...",
            SetupStage::Finished { success: true, .. } => "Ready to launch ShareDash",
            SetupStage::Finished { success: false, .. } => "Review error and retry or close",
        };

        let mut right_actions = div().flex().items_center().gap(px(12.0));
        match &self.stage {
            SetupStage::Configure => {
                right_actions = right_actions
                    .child(
                        self.secondary_button("setup-cancel", "Cancel")
                            .on_click(cx.listener(|_, _, _, cx| cx.quit())),
                    )
                    .child(
                        self.primary_button("setup-install", "Install")
                            .on_click(cx.listener(|this, _, _, cx| this.start_install(cx))),
                    );
            }
            SetupStage::Installing => {
                right_actions = right_actions.child(
                    div()
                        .h(px(36.0))
                        .px(px(18.0))
                        .rounded(px(6.0))
                        .bg(rgb(BG_BTN_SECONDARY))
                        .opacity(0.55)
                        .flex()
                        .items_center()
                        .text_size(px(14.0))
                        .text_color(rgb(TEXT_SECONDARY))
                        .child("Installing..."),
                );
            }
            SetupStage::Finished { success: true, .. } => {
                right_actions = right_actions.child(
                    self.primary_button("setup-finish", "Finish")
                        .on_click(cx.listener(|this, _, _, cx| this.finish_and_close(cx))),
                );
            }
            SetupStage::Finished { success: false, .. } => {
                right_actions = right_actions
                    .child(
                        self.secondary_button("setup-back", "Back")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.stage = SetupStage::Configure;
                                cx.notify();
                            })),
                    )
                    .child(
                        self.primary_button("setup-close", "Close")
                            .on_click(cx.listener(|_, _, _, cx| cx.quit())),
                    );
            }
        }

        div()
            .h(px(64.0))
            .flex_shrink_0()
            .w_full()
            .bg(rgb(BG_FOOTER))
            .border_t_1()
            .border_color(rgb(BORDER_SUBTLE))
            .px(px(24.0))
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_size(px(12.0))
                    .text_color(rgb(TEXT_SECONDARY))
                    .child(left_text),
            )
            .child(right_actions)
    }
}

impl Render for SetupApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let titlebar = div()
            .h(px(38.0))
            .flex_shrink_0()
            .w_full()
            .bg(rgb(BG_WINDOW))
            .border_b_1()
            .border_color(rgb(BORDER_INPUT))
            .flex()
            .items_center()
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .px(px(16.0))
                    .window_control_area(WindowControlArea::Drag)
                    .flex()
                    .items_center()
                    .text_size(px(12.0))
                    .text_color(rgb(TEXT_TITLEBAR))
                    .child("ShareDash Setup"),
            )
            .child(
                div()
                    .id("titlebar-min")
                    .cursor_pointer()
                    .w(px(38.0))
                    .h_full()
                    .hover(|s| s.bg(rgb(BG_BTN_SECONDARY)))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(14.0))
                    .text_color(rgb(TEXT_TITLEBAR))
                    .child("\u{2013}")
                    .on_click(cx.listener(|_, _, window, _| window.minimize_window())),
            )
            .child(
                div()
                    .id("titlebar-close")
                    .cursor_pointer()
                    .w(px(42.0))
                    .h_full()
                    .hover(|s| s.bg(rgb(0x8c2f39)))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(16.0))
                    .text_color(rgb(TEXT_TITLEBAR))
                    .child("\u{00d7}")
                    .on_click(cx.listener(|_, _, _, cx| cx.quit())),
            );

        let main_pane = match &self.stage {
            SetupStage::Configure => self.render_configure_content(cx),
            SetupStage::Installing => self.render_installing_content(),
            SetupStage::Finished { success, detail } => {
                self.render_finished_content(*success, detail, cx)
            }
        };

        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(rgb(BG_WINDOW))
            .text_color(rgb(TEXT_BODY))
            .font_family("Segoe UI Variable")
            .child(titlebar)
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.0))
                    .flex()
                    .flex_row()
                    .child(self.render_sidebar())
                    .child(
                        div()
                            .id("setup-main-scroll")
                            .flex_1()
                            .min_w(px(0.0))
                            .h_full()
                            .overflow_y_scroll()
                            .child(main_pane),
                    ),
            )
            .child(self.render_footer(cx))
    }
}

fn run_elevated_backend(
    install_dir: PathBuf,
    tasks: String,
    tx: futures::channel::mpsc::UnboundedSender<InstallEvent>,
) {
    let temp_dir = std::env::temp_dir().join(format!("ShareDashSetup-{}", std::process::id()));
    if let Err(err) = fs::create_dir_all(&temp_dir) {
        let _ = tx.unbounded_send(InstallEvent::Done {
            success: false,
            detail: format!("Could not prepare temporary setup directory: {err}"),
        });
        return;
    }

    let backend_path = temp_dir.join("ShareDash-Backend.exe");
    let status_path = temp_dir.join("status.txt");
    if let Err(err) = fs::write(&backend_path, BACKEND_SETUP_EXE) {
        let _ = fs::remove_dir_all(&temp_dir);
        let _ = tx.unbounded_send(InstallEvent::Done {
            success: false,
            detail: format!("Could not extract installer payload: {err}"),
        });
        return;
    }

    let params = format!(
        "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /SP- /DIR=\"{}\" /TASKS=\"{}\" /STATUSFILE=\"{}\"",
        install_dir.display(),
        tasks,
        status_path.display()
    );

    let outcome = execute_elevated_and_wait(&backend_path, &params, &status_path, &tx);
    let _ = fs::remove_dir_all(&temp_dir);

    match outcome {
        Ok(0) => {
            let _ = tx.unbounded_send(InstallEvent::Done {
                success: true,
                detail: "ShareDash Desktop, CLI tools, Explorer menu integration, and firewall rules were configured.".to_owned(),
            });
        }
        Ok(code) => {
            let _ = tx.unbounded_send(InstallEvent::Done {
                success: false,
                detail: format!("Installer exited with status code {code}."),
            });
        }
        Err(err) => {
            let _ = tx.unbounded_send(InstallEvent::Done {
                success: false,
                detail: err,
            });
        }
    }
}

#[cfg(windows)]
fn to_wide_null(s: &str) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    std::ffi::OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

#[cfg(windows)]
fn execute_elevated_and_wait(
    exe_path: &Path,
    params: &str,
    status_path: &Path,
    tx: &futures::channel::mpsc::UnboundedSender<InstallEvent>,
) -> Result<u32, String> {
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_CANCELLED, WAIT_TIMEOUT};
    use windows_sys::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};
    use windows_sys::Win32::UI::Shell::{
        ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let verb = to_wide_null("runas");
    let file = to_wide_null(&exe_path.to_string_lossy());
    let args = to_wide_null(params);

    let mut sei: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    sei.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
    sei.fMask = SEE_MASK_NOCLOSEPROCESS;
    sei.lpVerb = verb.as_ptr();
    sei.lpFile = file.as_ptr();
    sei.lpParameters = args.as_ptr();
    sei.nShow = SW_SHOWNORMAL;

    let launched = unsafe { ShellExecuteExW(&mut sei) };
    if launched == 0 {
        let err = unsafe { GetLastError() };
        if err == ERROR_CANCELLED {
            return Err("UAC_CANCELLED".to_owned());
        }
        return Err(format!(
            "Could not start elevated installer (Win32 error {err})."
        ));
    }

    let process = sei.hProcess;
    if process.is_null() {
        return Err("Elevated installer process handle was null.".to_owned());
    }

    let mut last_status = String::new();
    loop {
        let wait = unsafe { WaitForSingleObject(process, 80) };
        if let Ok(raw) = fs::read_to_string(status_path) {
            let trimmed = raw.trim().to_owned();
            if !trimmed.is_empty() && trimmed != last_status {
                last_status = trimmed.clone();
                if let Some((pct_str, msg)) = trimmed.split_once('|') {
                    if let Ok(pct) = pct_str.trim().parse::<u8>() {
                        let _ = tx.unbounded_send(InstallEvent::Progress {
                            percent: pct.min(99),
                            message: msg.trim().to_owned(),
                        });
                    }
                }
            }
        }
        if wait != WAIT_TIMEOUT {
            break;
        }
    }

    let mut exit_code: u32 = 1;
    unsafe {
        GetExitCodeProcess(process, &mut exit_code);
        CloseHandle(process);
    }
    Ok(exit_code)
}

#[cfg(not(windows))]
fn execute_elevated_and_wait(
    _exe_path: &Path,
    _params: &str,
    _status_path: &Path,
    _tx: &futures::channel::mpsc::UnboundedSender<InstallEvent>,
) -> Result<u32, String> {
    Err("ShareDash Setup only runs on Windows.".to_owned())
}

fn main() {
    Application::new().run(|cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(840.0), px(600.0)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(840.0), px(600.0))),
            is_resizable: false,
            titlebar: Some(TitlebarOptions {
                title: Some("ShareDash Setup".into()),
                appears_transparent: true,
                ..Default::default()
            }),
            ..Default::default()
        };

        cx.open_window(options, |_window, cx| cx.new(|_| SetupApp::new()))
            .unwrap();
    });
}
