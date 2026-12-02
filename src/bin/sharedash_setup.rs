#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use futures::StreamExt;
use gpui::*;
use sharedash::gui::{theme, widgets};

const LOGO_PNG: &[u8] = include_bytes!("../../assets/sharedash-mark.png");
const BACKEND_SETUP_EXE: &[u8] = include_bytes!("../../target/installer/ShareDash-Backend.exe");

#[derive(Clone, Debug, PartialEq, Eq)]
enum SetupStage {
    Configure,
    Installing,
    Finished { success: bool, detail: String },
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
    firewall: bool,
    desktop_icon: bool,
    add_to_path: bool,
    auto_start: bool,
    launch_after: bool,
}

impl Default for InstallOptions {
    fn default() -> Self {
        Self {
            install_dir: default_install_dir(),
            context_menu: true,
            send_to: true,
            firewall: true,
            desktop_icon: true,
            add_to_path: true,
            auto_start: false,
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
        if self.firewall {
            tasks.push("firewall");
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
    logo: Arc<Image>,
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
        let logo = Arc::new(Image::from_bytes(ImageFormat::Png, LOGO_PNG.to_vec()));
        Self {
            logo,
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
        self.progress_pct = 4;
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
                                    "Administrator permission was cancelled. Click Install ShareDash when ready."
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

    fn render_toggle(
        &self,
        id: &'static str,
        title: &'static str,
        subtitle: &'static str,
        checked: bool,
        on_toggle: impl Fn(&mut Self, &ClickEvent, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .id(SharedString::from(id))
            .tab_index(0)
            .cursor_pointer()
            .flex()
            .items_start()
            .gap_3()
            .p_3()
            .rounded(theme::corner_md())
            .border_1()
            .bg(if checked {
                theme::bg_active()
            } else {
                theme::bg_inset()
            })
            .border_color(if checked {
                theme::border_active()
            } else {
                theme::border_default()
            })
            .hover(|s| s.bg(theme::bg_hover()))
            .focus(|s| s.border_color(theme::border_active()))
            .child(
                div()
                    .mt(px(2.0))
                    .size(px(18.0))
                    .flex_shrink_0()
                    .rounded(px(5.0))
                    .border_1()
                    .border_color(if checked {
                        theme::button_primary()
                    } else {
                        theme::border_default()
                    })
                    .bg(if checked {
                        theme::button_primary()
                    } else {
                        theme::bg_surface()
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(11.0))
                    .text_color(theme::button_text())
                    .font_family("Segoe Fluent Icons")
                    .child(if checked { "\u{e73e}" } else { "" }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .child(
                        div()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme::text_primary())
                            .child(title),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(theme::text_secondary())
                            .child(subtitle),
                    ),
            )
            .on_click(cx.listener(on_toggle))
    }

    fn render_configure(&self, cx: &mut Context<Self>) -> Div {
        let dir_display = self.options.install_dir.display().to_string();
        let mut body = div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                widgets::panel()
                    .gap_2()
                    .child(widgets::section_title("Install location"))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .px_3()
                                    .py_2()
                                    .rounded(theme::corner_sm())
                                    .bg(theme::bg_inset())
                                    .border_1()
                                    .border_color(theme::border_default())
                                    .text_size(px(13.0))
                                    .text_color(theme::text_primary())
                                    .truncate()
                                    .child(dir_display),
                            )
                            .child(
                                widgets::action_button(
                                    "setup-browse",
                                    if self.browsing_dir {
                                        "Opening..."
                                    } else {
                                        "Browse..."
                                    },
                                    false,
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.pick_install_folder(cx);
                                })),
                            ),
                    ),
            )
            .child(
                widgets::panel()
                    .gap_2()
                    .child(widgets::section_title(
                        "Explorer integration & network permissions",
                    ))
                    .child(self.render_toggle(
                        "opt-context-menu",
                        "Add \"Share via ShareDash\" to Explorer right-click menu",
                        "Registers files and folders in Windows Explorer (Show more options on Windows 11).",
                        self.options.context_menu,
                        |this, _, _, cx| {
                            this.options.context_menu = !this.options.context_menu;
                            cx.notify();
                        },
                        cx,
                    ))
                    .child(self.render_toggle(
                        "opt-send-to",
                        "Add ShareDash to Explorer \"Send to\" menu",
                        "Provides one-click sending from Right-click -> Send to -> ShareDash.",
                        self.options.send_to,
                        |this, _, _, cx| {
                            this.options.send_to = !this.options.send_to;
                            cx.notify();
                        },
                        cx,
                    ))
                    .child(self.render_toggle(
                        "opt-firewall",
                        "Grant full Windows Defender Firewall access during install",
                        "Adds Inbound & Outbound allow rules for ShareDash binaries and TCP 54321, TCP 54325 & UDP 54320 across Private, Public & Domain networks.",
                        self.options.firewall,
                        |this, _, _, cx| {
                            this.options.firewall = !this.options.firewall;
                            cx.notify();
                        },
                        cx,
                    ))
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(div().flex_1().min_w(px(0.0)).child(self.render_toggle(
                                "opt-desktop",
                                "Desktop shortcut",
                                "Create a ShareDash icon on the Desktop.",
                                self.options.desktop_icon,
                                |this, _, _, cx| {
                                    this.options.desktop_icon = !this.options.desktop_icon;
                                    cx.notify();
                                },
                                cx,
                            )))
                            .child(div().flex_1().min_w(px(0.0)).child(self.render_toggle(
                                "opt-path",
                                "Add CLI to system PATH",
                                "Run sharedash from any terminal.",
                                self.options.add_to_path,
                                |this, _, _, cx| {
                                    this.options.add_to_path = !this.options.add_to_path;
                                    cx.notify();
                                },
                                cx,
                            ))),
                    )
                    .child(self.render_toggle(
                        "opt-autostart",
                        "Launch ShareDash at Windows sign-in",
                        "Keeps ShareDash ready to receive transfers in the background.",
                        self.options.auto_start,
                        |this, _, _, cx| {
                            this.options.auto_start = !this.options.auto_start;
                            cx.notify();
                        },
                        cx,
                    )),
            );

        if let Some((msg, is_err)) = &self.notice {
            body = body.child(
                div()
                    .p_3()
                    .rounded(theme::corner_md())
                    .bg(theme::bg_surface())
                    .border_1()
                    .border_color(if *is_err {
                        theme::accent_red()
                    } else {
                        theme::accent_yellow()
                    })
                    .child(if *is_err {
                        widgets::status_fail(msg)
                    } else {
                        widgets::status_warn(msg)
                    }),
            );
        }

        body.child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .pt_2()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_size(px(12.0))
                        .text_color(theme::text_muted())
                        .child(div().font_family("Segoe Fluent Icons").child("\u{ea18}"))
                        .child("Elevation is requested once to apply firewall & shell rules."),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(
                            widgets::action_button("setup-cancel", "Cancel", false)
                                .on_click(cx.listener(|_, _, _, cx| cx.quit())),
                        )
                        .child(
                            widgets::action_button("setup-install", "Install ShareDash", true)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.start_install(cx);
                                })),
                        ),
                ),
        )
    }

    fn render_installing(&self) -> Div {
        let pct = f64::from(self.progress_pct) / 100.0;
        let step_row = |threshold: u8, active_at: u8, label: &'static str| {
            if self.progress_pct >= threshold {
                widgets::status_ok(label)
            } else if self.progress_pct >= active_at {
                widgets::status_spin(label)
            } else {
                widgets::status_info(label)
            }
        };

        div().flex().flex_col().gap_4().child(
            widgets::panel()
                .gap_4()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(widgets::section_title("Installing ShareDash"))
                        .child(
                            div()
                                .text_size(px(14.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme::accent_blue())
                                .child(format!("{}%", self.progress_pct)),
                        ),
                )
                .child(widgets::fluid_progress_bar(pct))
                .child(
                    div()
                        .text_size(px(13.0))
                        .text_color(theme::text_secondary())
                        .child(self.progress_message.clone()),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .pt_2()
                        .border_t_1()
                        .border_color(theme::border_default())
                        .child(step_row(20, 4, "Preparing elevated installer and closing active instances"))
                        .child(step_row(72, 20, "Copying ShareDash Desktop & CLI binaries"))
                        .child(step_row(82, 72, "Registering Explorer right-click & SendTo entries"))
                        .child(step_row(100, 82, "Applying Windows Defender Firewall & PATH rules")),
                ),
        )
    }

    fn render_finished(&self, success: bool, detail: &str, cx: &mut Context<Self>) -> Div {
        if success {
            let mut card = widgets::panel()
                .gap_3()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(widgets::status_pill("Installed", theme::accent_green()))
                        .child(widgets::section_title("ShareDash is ready to use")),
                )
                .child(
                    div()
                        .text_size(px(13.0))
                        .text_color(theme::text_secondary())
                        .child(detail.to_owned()),
                )
                .child(widgets::tree_item(
                    "Install directory",
                    &self.options.install_dir.display().to_string(),
                    false,
                ));

            if self.options.context_menu {
                card = card.child(widgets::tree_item(
                    "Right-click sharing",
                    "Right-click any file or folder -> Show more options -> Share via ShareDash",
                    false,
                ));
            }
            if self.options.firewall {
                card = card.child(widgets::tree_item(
                    "Firewall access",
                    "Allowed Inbound/Outbound for TCP 54321, TCP 54325 & UDP 54320 (All profiles)",
                    true,
                ));
            }

            div()
                .flex()
                .flex_col()
                .gap_4()
                .child(card)
                .child(self.render_toggle(
                    "opt-launch-now",
                    "Launch ShareDash now",
                    "Start ShareDash Desktop immediately after closing setup.",
                    self.options.launch_after,
                    |this, _, _, cx| {
                        this.options.launch_after = !this.options.launch_after;
                        cx.notify();
                    },
                    cx,
                ))
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .pt_2()
                        .child(
                            widgets::action_button("setup-finish", "Finish", true).on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.finish_and_close(cx);
                                }),
                            ),
                        ),
                )
        } else {
            div()
                .flex()
                .flex_col()
                .gap_4()
                .child(
                    widgets::panel()
                        .gap_3()
                        .child(widgets::status_pill("Failed", theme::accent_red()))
                        .child(widgets::section_title("Installation did not complete"))
                        .child(
                            div()
                                .text_size(px(13.0))
                                .text_color(theme::text_secondary())
                                .child(detail.to_owned()),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap_3()
                        .child(
                            widgets::action_button("setup-retry", "Back", false).on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.stage = SetupStage::Configure;
                                    cx.notify();
                                }),
                            ),
                        )
                        .child(
                            widgets::action_button("setup-close", "Close", true)
                                .on_click(cx.listener(|_, _, _, cx| cx.quit())),
                        ),
                )
        }
    }
}

impl Render for SetupApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .p_5()
            .bg(theme::bg_inset())
            .border_b_1()
            .border_color(theme::border_default())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_4()
                    .child(
                        img(self.logo.clone())
                            .size(px(52.0))
                            .rounded(theme::corner_md()),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_size(px(22.0))
                                            .font_weight(FontWeight::BOLD)
                                            .child("ShareDash Setup"),
                                    )
                                    .child(widgets::status_pill(
                                        concat!("v", env!("CARGO_PKG_VERSION")),
                                        theme::accent_blue(),
                                    )),
                            )
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .text_color(theme::text_secondary())
                                    .child(
                                        "High-performance multipath offline P2P transfer for Windows & Android",
                                    ),
                            ),
                    ),
            );

        let content = match &self.stage {
            SetupStage::Configure => self.render_configure(cx),
            SetupStage::Installing => self.render_installing(),
            SetupStage::Finished { success, detail } => {
                self.render_finished(*success, detail, cx)
            }
        };

        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(theme::bg_base())
            .text_color(theme::text_primary())
            .font_family("Segoe UI")
            .child(header)
            .child(
                div()
                    .id("setup-scroll")
                    .flex_1()
                    .min_h(px(0.0))
                    .overflow_y_scroll()
                    .p_6()
                    .child(div().w_full().max_w(px(760.0)).mx_auto().child(content)),
            )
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
        return Err(format!("Could not start elevated installer (Win32 error {err})."));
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
        let bounds = Bounds::centered(None, size(px(780.0), px(640.0)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(680.0), px(540.0))),
            titlebar: Some(TitlebarOptions {
                title: Some("ShareDash Setup".into()),
                ..Default::default()
            }),
            ..Default::default()
        };

        cx.open_window(options, |_window, cx| cx.new(|_| SetupApp::new()))
            .unwrap();
    });
}
