//! Root ShareDash GPUI Application Component

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use futures::StreamExt;
use gpui::*;

use super::engine::{DiscoveredDevice, GuiEngine, TransferProgressSnapshot};
use super::home_view::*;
use super::info_view::*;
use super::pc2pc_view::*;
use super::receive::ReceiveActivity;
use super::settings::Preferences;
use super::receive_view::render_receive_view;
use super::theme;
use super::transfer_view::*;
use super::widgets::*;
use super::wizard_view::*;
use super::wifi;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ActiveView {
    Home,
    Wizard,
    PcToPc,
    Transfer,
    Receive,
    Info,
    Settings,
}

struct HardwareMonitorData {
    usb_ok: bool,
    usb_verified: bool,
    usb_name: Option<String>,
    rndis_ip: Option<String>,
    pc_caps: crate::discovery::WifiCapsInfo,
    wifi_on: bool,
    paired: Option<String>,
    endpoint: Option<(String, u16)>,
    pending_data: Option<PendingPairData>,
}

enum WizardEvent {
    Log(LogEntry),
    UsbStatus {
        connected: bool,
        name: Option<String>,
        is_rndis: bool,
    },
    Phase2Start {
        ip: String,
        port: u16,
    },
    CapsSynchronized {
        phone_wifi_standard: String,
        phone_wifi_phy: u32,
        pc_wifi_on: bool,
    },
    Phase3OptimalHost {
        choice: String,
        reason: String,
    },
    Phase4HotspotActive {
        ssid: String,
        band: String,
    },
    HotspotCredsTransferred,
    WifiConnected {
        ip: String,
    },
    NeedsChoice(String),
    PairConfirmed { usb_ready: bool, wifi_ip: Option<String> },
}

pub struct ShareDashApp {
    pub engine: Arc<GuiEngine>,
    pub active_view: ActiveView,
    pub home_status: HomeStatus,
    pub wizard_state: WizardViewState,
    pub pc2pc_state: PcToPcViewState,
    pub transfer_state: TransferViewState,
    pub info_state: InfoViewState,
    wizard_job: Option<tokio::task::JoinHandle<()>>,
    wizard_generation: u64,
    mode_selected: bool,
    pub(super) preferences: Preferences,
    pub(super) settings_error: Option<String>,
    pub(super) settings_dialog: bool,
    pub(super) system_motion: bool,
    recent_sends: Vec<(String,String)>,
    receive_activity: ReceiveActivity,
}

impl ShareDashApp {
    pub fn new(
        engine: Arc<GuiEngine>,
        initial_share_path: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        theme::apply(engine.preferences.theme);
        let mut app = Self {
            engine: engine.clone(),
            active_view: ActiveView::Transfer,
            home_status: HomeStatus {
                device_name: engine.state.device_name(),
                server_port: engine.state.server_port,
                usb_connected: false,
                usb_name: None,
                wifi_standard: "Wi-Fi 6".into(),
                wifi_phy_rate: 1200,
                wifi_enabled: true,
                paired_peer: None,
                pending_pair: None,
            },
            wizard_state: WizardViewState::default(),
            pc2pc_state: PcToPcViewState::default(),
            transfer_state: TransferViewState::default(),
            info_state: InfoViewState::default(),
            wizard_job: None, wizard_generation: 0, mode_selected: false,
            preferences: engine.preferences.clone(),
            settings_error: None,
            settings_dialog: false,
            system_motion: super::settings::system_motion_enabled(),
            recent_sends: Vec::new(),
            receive_activity: ReceiveActivity::default(),
        };

        if let Some(path) = initial_share_path {
            app.select_share_path(path, cx);
        }

        // Start background polling and event listeners
        app.start_background_monitors(window, cx);

        app
    }

    pub fn select_share_path(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.active_view = ActiveView::Transfer;
        self.settings_dialog = false;
        match std::fs::metadata(&path) {
            Ok(meta) => {
                let is_dir = meta.is_dir();
                let size = if is_dir {
                    super::engine::get_directory_size(&path)
                } else {
                    meta.len()
                };
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .filter(|n| !n.is_empty())
                    .unwrap_or_else(|| path.display().to_string());
                self.transfer_state.is_directory = is_dir;
                self.transfer_state.selected_file_size = size;
                self.transfer_state.selected_file_name = name;
                self.transfer_state.selected_path = Some(path);
                self.transfer_state.completed_result = None;
                self.transfer_state.error_message = None;
            }
            Err(err) => {
                self.transfer_state.error_message = Some(format!(
                    "Could not open {}: {err}",
                    path.display()
                ));
            }
        }
        cx.notify();
    }

    fn start_background_monitors(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(mut activate_rx) = self.engine.take_activate_rx() {
            let entity = cx.entity().downgrade();
            window
                .spawn(cx, async move |cx| {
                    while let Some(maybe_path) = activate_rx.next().await {
                        let ok = cx.update(|window, cx| {
                            window.activate_window();
                            cx.activate(true);
                            let _ = entity.update(cx, |view, cx| {
                                if let Some(path) = maybe_path {
                                    view.select_share_path(path, cx);
                                } else {
                                    cx.notify();
                                }
                            });
                        });
                        if ok.is_err() {
                            break;
                        }
                    }
                })
                .detach();
        }

        let mut incoming = self.engine.receive_activity.clone();
        cx.spawn(async move |this, cx| loop {
            let activity = incoming.borrow_and_update().clone();
            let updated = this.update(cx, |view, cx| {
                if view.preferences.follow_incoming && !view.settings_dialog && view.active_view != ActiveView::Settings && activity.files.first().map(|file| file.id)
                    != view.receive_activity.files.first().map(|file| file.id)
                {
                    view.active_view = ActiveView::Receive;
                }
                view.receive_activity = activity;
                cx.notify();
            });
            if updated.is_err() || incoming.changed().await.is_err() {
                break;
            }
        })
        .detach();

        // Wireless association can precede USB detection or pairing. Publish it on
        // its own cadence rather than waiting for the USB/ADB hardware sweep.
        let engine = self.engine.clone();
        let (wifi_tx, mut wifi_rx) = futures::channel::mpsc::unbounded();
        self.engine.tokio_handle.spawn(async move {
            loop {
                if !engine.is_transfer_active.load(std::sync::atomic::Ordering::Relaxed) {
                    let networks = wifi::wifi_networks().await;
                    let name = networks.iter().find(|n| n.name.starts_with("DIRECT-"))
                        .or_else(|| networks.first()).map(|n| n.name.clone());
                    let peer = engine.state.active_paired_peer.lock().clone();
                    let endpoint = engine.paired_endpoint.lock().clone()
                        .filter(|p| Some(&p.name) == peer.as_ref());
                    let direct = if peer.is_none() || endpoint.is_some() {
                        engine.direct_peer(&networks, endpoint.as_ref()).await
                    } else { None };
                    if wifi_tx.unbounded_send((peer, name, direct)).is_err() { break; }
                }
                tokio::time::sleep(Duration::from_secs(2)).await;
            }
        });
        cx.spawn(async move |this, cx| {
            while let Some((peer, network, direct)) = wifi_rx.next().await {
                let _ = this.update(cx, |view, cx| {
                    if peer != *view.engine.state.active_paired_peer.lock() { return; }
                    view.transfer_state.wifi_network = network;
                    if direct.is_none() && view.transfer_state.direct_candidate.as_ref() == Some(&view.transfer_state.wifi_target_ip) {
                        view.transfer_state.wifi_ready = false;
                        view.wizard_state.wifi_ready = false;
                        view.wizard_state.wifi_ip = None;
                    }
                    view.transfer_state.direct_candidate = direct.clone();
                    if let (Some(ip), Some(_)) = (direct, peer) {
                        if !view.transfer_state.wifi_ready && !view.mode_selected {
                            view.transfer_state.send_mode = if view.transfer_state.usb_ready {
                                SendModeChoice::Multipath
                            } else { SendModeChoice::WifiOnly };
                        }
                        view.transfer_state.wifi_ready = true;
                        view.transfer_state.wifi_target_ip = ip.clone();
                        view.transfer_state.wifi_target_port = 54321;
                        view.wizard_state.wifi_ready = true;
                        view.wizard_state.wifi_ip = Some(ip);
                    }
                    cx.notify();
                });
            }
        }).detach();

        let engine_clone = self.engine.clone();
        let (tx_hw, mut rx_hw) = futures::channel::mpsc::unbounded::<HardwareMonitorData>();

        self.engine.tokio_handle.spawn(async move {
            loop {
                // If a transfer is actively taking place, pause hardware polling to give 100% USB bandwidth
                if engine_clone
                    .is_transfer_active
                    .load(std::sync::atomic::Ordering::Relaxed)
                {
                    tokio::time::sleep(Duration::from_millis(1000)).await;
                    continue;
                }

                let (usb_ok, usb_name, rndis_ip) = engine_clone.check_usb_status().await;
                let pc_caps = crate::hotspot::detect_pc_wifi_caps().await;
                let wifi_on = wifi::check_pc_wifi_adapter_enabled().await;
                let paired = engine_clone.state.active_paired_peer.lock().clone();
                let pending = engine_clone.state.pending_pair.lock().clone();
                let paired_endpoint = engine_clone.paired_endpoint.lock().clone()
                    .filter(|p| Some(&p.name) == paired.as_ref())
                    .or_else(|| pending.as_ref()
                        .filter(|p| p.status == "ACCEPTED" && Some(&p.initiator_name) == paired.as_ref())
                        .map(|p| super::engine::PairedEndpoint {
                            name: p.initiator_name.clone(), id: Some(p.initiator_device_id.clone()),
                            ip: p.initiator_ip.clone(), port: p.initiator_port,
                        }));
                let usb_return = if let Some(peer) = paired_endpoint.as_ref() {
                    engine_clone.verified_usb_return(rndis_ip.as_deref(), peer).await
                } else { None };
                let usb_verified = usb_return.is_some();
                let usb_ok = usb_ok || usb_verified;
                let rndis_ip = usb_return.map(|(ip, _)| ip).filter(|ip| ip != "127.0.0.1");

                let endpoint = paired_endpoint.as_ref().map(|p| (p.ip.clone(), p.port));
                let pending_data = pending
                    .filter(|request| request.status == "PENDING")
                    .map(|request| PendingPairData {
                        initiator_name: request.initiator_name,
                        initiator_ip: request.initiator_ip,
                        initiator_port: request.initiator_port,
                        pin_code: request.pin_code,
                    });

                if tx_hw
                    .unbounded_send(HardwareMonitorData {
                        usb_ok,
                        usb_verified,
                        usb_name,
                        rndis_ip,
                        pc_caps,
                        wifi_on,
                        paired,
                        pending_data,
                        endpoint,
                    })
                    .is_err()
                {
                    break;
                }

                tokio::time::sleep(Duration::from_millis(1500)).await;
            }
        });

        cx.spawn(async move |this, cx| {
            while let Some(data) = rx_hw.next().await {
                let _ = this.update(cx, |view, cx| {
                    if data.paired != *view.engine.state.active_paired_peer.lock() { return; }
                    view.home_status.usb_connected = data.usb_ok;
                    view.home_status.usb_name = data.usb_name.clone();
                    view.home_status.wifi_standard = data.pc_caps.wifi_standard.clone();
                    view.home_status.wifi_phy_rate = data.pc_caps.max_phy_rate_mbps;
                    view.home_status.wifi_enabled = data.wifi_on;
                    let peer_changed = view.home_status.paired_peer != data.paired;
                    view.home_status.paired_peer = data.paired.clone();
                    if view.home_status.pending_pair.is_none() && data.pending_data.is_some() && !view.transfer_state.is_transferring {
                        view.active_view = ActiveView::Home;
                    }
                    view.home_status.pending_pair = data.pending_data;

                    view.wizard_state.usb_connected = data.usb_ok;
                    view.wizard_state.usb_name = data.usb_name;
                    view.wizard_state.pc_wifi_standard = data.pc_caps.wifi_standard;
                    view.wizard_state.pc_wifi_phy = data.pc_caps.max_phy_rate_mbps;
                    view.wizard_state.pc_wifi_enabled = data.wifi_on;

                    let same_wifi_target = view.transfer_state.wifi_ready &&
                        data.rndis_ip.as_ref() == Some(&view.transfer_state.wifi_target_ip);
                    if data.usb_verified && !same_wifi_target {
                        view.transfer_state.usb_ready = true;
                        // Prioritize RNDIS Tethering (direct NIC ~35-42 MB/s) over ADB forward (127.0.0.1:54325, ~20 MB/s)
                        if let Some(ref r_ip) = data.rndis_ip {
                            view.transfer_state.usb_target_ip = r_ip.clone();
                            view.transfer_state.usb_target_port = 54321;
                        } else {
                            view.transfer_state.usb_target_ip = "127.0.0.1".to_string();
                            view.transfer_state.usb_target_port = 54325;
                        }
                    } else {
                        view.transfer_state.usb_ready = false;
                    }

                    if peer_changed && data.paired.is_none() {
                        view.transfer_state = TransferViewState::default();
                        view.wizard_state = WizardViewState::default();
                        view.pc2pc_state = PcToPcViewState::default();
                        view.active_view = ActiveView::Home;
                    }
                    if let Some(ref peer) = data.paired {
                        view.transfer_state.target_name = peer.clone();
                        if let Some((ip, port)) = data.endpoint {
                            if peer_changed && ip != "127.0.0.1" && data.rndis_ip.as_ref() != Some(&ip) {
                                view.transfer_state.wifi_target_ip = ip;
                                view.transfer_state.wifi_target_port = port;
                                view.transfer_state.wifi_ready = true;
                                if !view.transfer_state.usb_ready { view.transfer_state.send_mode = SendModeChoice::WifiOnly; }
                            } else if peer_changed {
                                view.transfer_state.wifi_ready = view.wizard_state.wifi_ready;
                            }
                            if peer_changed && (view.active_view == ActiveView::PcToPc ||
                                (view.active_view == ActiveView::Wizard && view.wizard_state.waiting_for_usb)) {
                                view.active_view = ActiveView::Transfer;
                            }
                        }
                    }

                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn respond_to_pair(&mut self, action: &str, cx: &mut Context<Self>) {
        use crate::server::api::{respond_to_pair_request, PairRespondRequest};

        let state = self.engine.state.clone();
        if action.eq_ignore_ascii_case("accept") {
            if let Some(req) = state.pending_pair.lock().as_ref() {
                *self.engine.paired_endpoint.lock() = Some(super::engine::PairedEndpoint { name: req.initiator_name.clone(), id: Some(req.initiator_device_id.clone()), ip: req.initiator_ip.clone(), port: req.initiator_port });
            }
        }
        let request = PairRespondRequest {
            action: action.to_owned(),
            target_name: None,
            step: None,
            target_device_id: None,
        };
        self.engine.tokio_handle.spawn(async move {
            respond_to_pair_request(axum::extract::State(state), axum::Json(request)).await;
        });
        self.home_status.pending_pair = None;
        cx.notify();
    }

    // ── Navigation Transitions ────────────────────────────────
    pub fn navigate_to(&mut self, view: ActiveView, cx: &mut Context<Self>) {
        if self.active_view == ActiveView::Wizard && view != ActiveView::Wizard {
            self.wizard_generation += 1;
            if let Some(job) = self.wizard_job.take() { job.abort(); }
        }
        self.active_view = view;
        if view == ActiveView::Settings {self.system_motion=super::settings::system_motion_enabled();}
        match view {
            ActiveView::Wizard => self.start_wizard_flow(false, cx),
            ActiveView::PcToPc => self.start_pc2pc_flow(cx),
            ActiveView::Info => self.load_info_view(cx),
            _ => {}
        }
        cx.notify();
    }

    // ── Wizard Workflow Automation ────────────────────────────
    fn start_wizard_flow(&mut self, usb_only: bool, cx: &mut Context<Self>) {
        if let Some(job) = self.wizard_job.take() { job.abort(); }
        self.wizard_generation += 1;
        let generation = self.wizard_generation;
        self.mode_selected = usb_only;
        self.wizard_state = WizardViewState::default();
        self.wizard_state.current_phase = 1;
        self.wizard_state.logs.clear();
        self.wizard_state
            .logs
            .push(LogEntry::info("Step 1: Checking USB Fast-Path link..."));

        let engine = self.engine.clone();
        let (tx, mut rx) = futures::channel::mpsc::unbounded::<WizardEvent>();

        self.wizard_job = Some(self.engine.tokio_handle.spawn(async move {
            let (usb_ok, usb_name, rndis_ip) = engine.check_usb_status().await;

            if usb_ok {
                let name = usb_name.clone().unwrap_or_else(|| "Android Device".to_string());
                let _ = tx.unbounded_send(WizardEvent::UsbStatus {
                    connected: true,
                    name: Some(name.clone()),
                    is_rndis: rndis_ip.is_some(),
                });
                let _ = tx.unbounded_send(WizardEvent::Log(LogEntry::ok(format!("USB Connected: {}", name))));

                // Phase 2: Hardware Capabilities
                let (usb_ip, usb_port) = if let Some(ref ip) = rndis_ip {
                    (ip.clone(), 54321)
                } else {
                    let _ = engine.setup_adb_forward().await;
                    ("127.0.0.1".to_string(), 54325)
                };

                let _ = tx.unbounded_send(WizardEvent::Phase2Start {
                    ip: usb_ip.clone(),
                    port: usb_port,
                });
                let mut wifi_ip = None;
                if !usb_only {
                    let _ = tx.unbounded_send(WizardEvent::Log(LogEntry::info("Step 2: Exchanging Wi-Fi specifications over USB...")));

                    // Older APKs omit device_id in the hotspot reply. Read it while USB is still up.
                    let (phone_caps, usb_info) = tokio::join!(
                        engine.query_phone_wifi_caps_http(&usb_ip, usb_port),
                        engine.peer_info_at(&usb_ip, usb_port)
                    );
                    let usb_id = usb_info.as_ref().and_then(|info| info["device_id"].as_str()).filter(|id| !id.is_empty());
                    let pc_wifi_on = wifi::check_pc_wifi_adapter_enabled().await;

                    let (phone_wifi_standard, phone_wifi_phy) = if let Some(ref p_caps) = phone_caps {
                        (p_caps.wifi_standard.clone(), p_caps.max_phy_rate_mbps)
                    } else {
                        ("Unknown".to_string(), 0)
                    };

                    let _ = tx.unbounded_send(WizardEvent::CapsSynchronized {
                        phone_wifi_standard,
                        phone_wifi_phy,
                        pc_wifi_on,
                    });
                    let _ = tx.unbounded_send(WizardEvent::Log(LogEntry::ok("Hardware capabilities synchronized.")));

                    if !pc_wifi_on {
                        let _ = tx.unbounded_send(WizardEvent::NeedsChoice("Turn on PC Wi-Fi to add the wireless connection.".into()));
                        return;
                    }

                    // Phase 3 & 4: Optimal Host & Hotspot Provisioning (Phone Wi-Fi Direct Primary, PC Hotspot Fallback)
                    let _ = tx.unbounded_send(WizardEvent::Phase3OptimalHost {
                        choice: "Phone".into(),
                        reason: "Wi-Fi Direct".into(),
                    });
                    // ── Primary Strategy: Request Phone to host 5GHz Wi-Fi Direct / LocalHotspot ──
                    let _ = tx.unbounded_send(WizardEvent::Log(LogEntry::info("Waiting for the phone to start Wi-Fi Direct…")));

                    let result = wifi::request_phone_hotspot(&usb_ip, usb_port).await;
                    match result {
                        wifi::PhoneHotspot::Ready { ssid, password, gateway, device_id } => {
                            let Some(phone_id) = device_id.as_deref().or(usb_id) else {
                                let _ = tx.unbounded_send(WizardEvent::NeedsChoice("Could not read the phone’s identity over USB. Check ShareDash on the phone and retry.".into()));
                                return;
                            };
                            let _ = tx.unbounded_send(WizardEvent::Phase4HotspotActive {
                                ssid: ssid.clone(), band: String::new(),
                            });
                            let _ = tx.unbounded_send(WizardEvent::Log(LogEntry::info(format!("Checking the connection to {ssid}…"))));
                            match engine.join_phone_wifi(&ssid, &password, phone_id, &gateway, usb_info.as_ref(), |status| {
                                let _ = tx.unbounded_send(WizardEvent::Log(LogEntry::info(status)));
                            }).await {
                                Ok(ip) => {
                                    wifi_ip = Some(ip.clone());
                                    let _ = tx.unbounded_send(WizardEvent::WifiConnected { ip });
                                }
                                Err(error) => {
                                    let _ = tx.unbounded_send(WizardEvent::NeedsChoice(error.to_string()));
                                    return;
                                }
                            }
                        }
                        wifi::PhoneHotspot::UsbOnly => {}
                        wifi::PhoneHotspot::Unknown => {
                            let _ = tx.unbounded_send(WizardEvent::NeedsChoice("The phone did not confirm Wi-Fi Direct setup.".into()));
                            return;
                        }
                        wifi::PhoneHotspot::Unavailable => {
                            if wifi::connected_wifi_ssids().await.iter().any(|ssid| ssid.starts_with("DIRECT-")) {
                                let _ = tx.unbounded_send(WizardEvent::NeedsChoice("The phone could not confirm its existing Wi-Fi Direct group.".into()));
                                return;
                            }
                            let _ = tx.unbounded_send(WizardEvent::Log(LogEntry::warn("Phone Wi-Fi Direct not active. Falling back to PC Hotspot...")));

                            let (ssid, password) = crate::hotspot::generate_hotspot_credentials();
                            if let Ok(info) = crate::hotspot::create_hotspot(&ssid, &password, true).await {
                                let _ = tx.unbounded_send(WizardEvent::Phase4HotspotActive {
                                    ssid: info.ssid.clone(),
                                    band: info.band.clone(),
                                });
                                let _ = tx.unbounded_send(WizardEvent::Log(LogEntry::ok(format!("PC Fallback Hotspot Active (SSID: {}, Band: {})", info.ssid, info.band))));

                                let sent = engine
                                    .send_wifi_connect_over_usb(&usb_ip, usb_port, &info.ssid, &info.password)
                                    .await;

                                if sent {
                                    let _ = tx.unbounded_send(WizardEvent::HotspotCredsTransferred);
                                    let _ = tx.unbounded_send(WizardEvent::Log(LogEntry::ok("Hotspot credentials transferred via USB.")));

                                    for _ in 0..25 {
                                        if let Some(ip) = crate::hotspot::fast_scan_hotspot_clients(54321).await {
                                            if usb_id.is_some() && engine.peer_id_at(&ip, 54321).await.as_deref() == usb_id {
                                                let _ = tx.unbounded_send(WizardEvent::WifiConnected { ip: ip.clone() });
                                                let _ = tx.unbounded_send(WizardEvent::Log(LogEntry::ok(format!("Phone connected to PC fallback hotspot (IP: {})", ip))));
                                                wifi_ip = Some(ip);
                                                break;
                                            }
                                        }
                                        tokio::time::sleep(Duration::from_millis(400)).await;
                                    }
                                }
                            }
                            if wifi_ip.is_none() {
                                let _ = tx.unbounded_send(WizardEvent::NeedsChoice("The phone did not connect to the PC hotspot.".into()));
                                return;
                            }
                        }
                    }
                }

                let _ = tx.unbounded_send(WizardEvent::Log(LogEntry::info("Confirm pairing on the phone…")));
                let (pair_ip, pair_port) = wifi_ip.as_deref().map_or((usb_ip.as_str(), usb_port), |ip| (ip, 54321));
                if engine.pair_handshake_target(pair_ip, pair_port).await {
                    let paired_id = engine.paired_endpoint.lock().as_ref().and_then(|p| p.id.clone());
                    let usb_ready = wifi_ip.is_none() || (wifi_ip.as_ref() != Some(&usb_ip) && paired_id.is_some()
                        && engine.peer_id_at(&usb_ip, usb_port).await == paired_id);
                    let _ = tx.unbounded_send(WizardEvent::PairConfirmed { usb_ready, wifi_ip });
                } else {
                    let _ = tx.unbounded_send(WizardEvent::NeedsChoice("Pairing did not finish. Check ShareDash on the phone and try again.".into()));
                }
            } else {
                let _ = tx.unbounded_send(WizardEvent::UsbStatus {
                    connected: false,
                    name: None,
                    is_rndis: false,
                });
                let _ = tx.unbounded_send(WizardEvent::Log(LogEntry::warn("USB not detected. Plug in USB cable or click 'Continue in Wireless Mode'.")));
            }
        }));

        cx.spawn(async move |this, cx| {
            while let Some(ev) = rx.next().await {
                let _ = this.update(cx, |view, cx| {
                    if generation != view.wizard_generation { return; }
                    match ev {
                        WizardEvent::Log(entry) => {
                            view.wizard_state.logs.push(entry);
                        }
                        WizardEvent::UsbStatus {
                            connected,
                            name,
                            is_rndis,
                        } => {
                            view.wizard_state.usb_connected = connected;
                            view.wizard_state.usb_name = name;
                            view.wizard_state.is_rndis = is_rndis;
                            view.wizard_state.waiting_for_usb = !connected;
                        }
                        WizardEvent::Phase2Start { ip, port } => {
                            view.wizard_state.current_phase = 2;
                            view.wizard_state.usb_ip = ip;
                            view.wizard_state.usb_port = port;
                            view.wizard_state.waiting_for_usb = false;
                        }
                        WizardEvent::CapsSynchronized {
                            phone_wifi_standard,
                            phone_wifi_phy,
                            pc_wifi_on,
                        } => {
                            view.wizard_state.phone_wifi_standard = phone_wifi_standard;
                            view.wizard_state.phone_wifi_phy = phone_wifi_phy;
                            view.wizard_state.pc_wifi_enabled = pc_wifi_on;
                        }
                        WizardEvent::Phase3OptimalHost { choice, reason } => {
                            view.wizard_state.current_phase = 3;
                            view.wizard_state.host_choice = choice;
                            view.wizard_state.host_reason = reason;
                        }
                        WizardEvent::Phase4HotspotActive { ssid, band } => {
                            view.wizard_state.current_phase = 4;
                            view.wizard_state.hotspot_ssid = ssid;
                            view.wizard_state.hotspot_band = band;
                        }
                        WizardEvent::HotspotCredsTransferred => {}
                        WizardEvent::WifiConnected { ip } => {
                            view.wizard_state.wifi_ip = Some(ip);
                            view.wizard_state.wifi_ready = true;
                        }
                        WizardEvent::NeedsChoice(reason) => {
                            view.wizard_state.needs_choice = true;
                            view.wizard_state.logs.push(LogEntry::warn(reason));
                        }
                        WizardEvent::PairConfirmed { usb_ready, wifi_ip } => {
                            view.wizard_state.wifi_ready = wifi_ip.is_some();
                            view.wizard_state.wifi_ip = wifi_ip;
                            view.mode_selected = !view.wizard_state.wifi_ready;
                            view.wizard_state.current_phase = 5;
                            view.wizard_state.usb_ready = usb_ready;
                            view.transfer_state.usb_ready = usb_ready;
                            view.transfer_state.wifi_ready = view.wizard_state.wifi_ready;
                            view.transfer_state.send_mode = match (usb_ready, view.wizard_state.wifi_ready) {
                                (true, true) => SendModeChoice::Multipath,
                                (_, true) => SendModeChoice::WifiOnly,
                                _ => SendModeChoice::UsbOnly,
                            };
                            view.transfer_state.usb_target_ip = view.wizard_state.usb_ip.clone();
                            view.transfer_state.usb_target_port = view.wizard_state.usb_port;
                            if let Some(ip) = &view.wizard_state.wifi_ip {
                                view.transfer_state.wifi_target_ip = ip.clone();
                                view.transfer_state.wifi_ready = true;
                            }
                            if matches!(view.active_view, ActiveView::Wizard) {
                                view.active_view = ActiveView::Transfer;
                            }
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    // ── PC-to-PC Workflow Automation ──────────────────────────
    fn start_pc2pc_flow(&mut self, cx: &mut Context<Self>) {
        self.pc2pc_state.current_phase = 2;
        self.pc2pc_state.is_scanning = true;
        self.pc2pc_state.logs.clear();
        self.pc2pc_state.logs.push(LogEntry::info(
            "Looking for nearby computers…",
        ));

        let engine = self.engine.clone();
        let (tx, rx) = futures::channel::oneshot::channel::<Vec<DiscoveredDevice>>();

        self.engine.tokio_handle.spawn(async move {
            tokio::time::sleep(Duration::from_millis(1500)).await;
            let devices = engine.scan_devices().await;
            let _ = tx.send(devices);
        });

        cx.spawn(async move |this, cx| {
            if let Ok(devices) = rx.await {
                let _ = this.update(cx, |view, cx| {
                    view.pc2pc_state.is_scanning = false;
                    view.pc2pc_state.discovered_pcs = devices.clone();
                    view.pc2pc_state.logs.push(LogEntry::ok(format!(
                        "Found {} nearby device(s).",
                        devices.len()
                    )));
                    cx.notify();
                });
            }
        })
        .detach();
    }

    // ── Load Network Info View ────────────────────────────────
    fn load_info_view(&mut self, cx: &mut Context<Self>) {
        let engine = self.engine.clone();
        let (tx, rx) = futures::channel::oneshot::channel::<InfoViewState>();

        self.engine.tokio_handle.spawn(async move {
            let mut ifaces = Vec::new();
            if let Ok(interfaces) = local_ip_address::list_afinet_netifas() {
                for (name, ip) in interfaces {
                    let ip_str = ip.to_string();
                    if ip_str.starts_with("127.") || ip_str.contains("::1") {
                        continue;
                    }
                    let name_lower = name.to_lowercase();
                    let is_usb = name_lower.contains("rndis")
                        || name_lower.contains("ndis")
                        || name_lower.contains("usb")
                        || name_lower.contains("tether")
                        || ip_str.starts_with("192.168.42.");

                    let label = if is_usb {
                        "USB Tethering".to_string()
                    } else if ip_str.starts_with("192.168.137.") {
                        "PC Hotspot Gateway".to_string()
                    } else if ip_str.starts_with("192.168.43.") || ip_str.starts_with("192.168.49.")
                    {
                        "Phone Hotspot".to_string()
                    } else {
                        "LAN".to_string()
                    };

                    ifaces.push(InterfaceEntry {
                        name,
                        ip: ip_str,
                        label,
                        is_usb,
                    });
                }
            }

            let tether_peer = crate::hotspot::detect_usb_tethering_peer_detailed().await;
            let (adb_ok, model) = engine.check_adb().await;
            let pc_caps = crate::hotspot::detect_pc_wifi_caps().await;

            let download_dir = engine.state.receive_directory.lock().clone().to_string_lossy().into_owned();

            let _ = tx.send(InfoViewState {
                interfaces: ifaces,
                usb_tether_device: tether_peer.map(|(ip, name)| format!("{} ({})", name, ip)),
                usb_adb_device: if adb_ok { model } else { None },
                wifi_standard: pc_caps.wifi_standard,
                wifi_phy: pc_caps.max_phy_rate_mbps,
                wifi_bands: pc_caps.supported_bands,
                server_port: engine.state.server_port,
                download_dir,
            });
        });

        cx.spawn(async move |this, cx| {
            if let Ok(state) = rx.await {
                let _ = this.update(cx, |view, cx| {
                    view.info_state = state;
                    cx.notify();
                });
            }
        })
        .detach();
    }

    // ── Execute Transfer Action ───────────────────────────────
    pub fn trigger_start_transfer(&mut self, cx: &mut Context<Self>) {
        if let Some(ref path) = self.transfer_state.selected_path.clone() {
            let ready = match self.transfer_state.send_mode {
                SendModeChoice::UsbOnly => self.transfer_state.usb_ready,
                SendModeChoice::WifiOnly => self.transfer_state.wifi_ready,
                SendModeChoice::Multipath => self.transfer_state.usb_ready || self.transfer_state.wifi_ready,
            };
            if !ready {
                super::transfer_log::record("send_blocked", serde_json::json!({
                    "reason":"Selected link unavailable", "usb_ready":self.transfer_state.usb_ready,
                    "wifi_ready":self.transfer_state.wifi_ready, "mode":format!("{:?}", self.transfer_state.send_mode)}));
                self.transfer_state.error_message = Some("Connect a device on the selected link first.".into());
                cx.notify();
                return;
            }
            self.transfer_state.is_transferring = true;
            self.transfer_state.error_message = None;
            self.transfer_state.completed_result = None;
            self.transfer_state.live_progress = None;

            let engine = self.engine.clone();
            let file_path = path.clone();

            let mut targets = Vec::new();
            match self.transfer_state.send_mode {
                SendModeChoice::UsbOnly => {
                    targets.push((
                        self.transfer_state.usb_target_ip.clone(),
                        self.transfer_state.usb_target_port,
                        "USB".to_string(),
                    ));
                }
                SendModeChoice::WifiOnly => {
                    targets.push((
                        self.transfer_state.wifi_target_ip.clone(),
                        self.transfer_state.wifi_target_port,
                        "Wi-Fi".to_string(),
                    ));
                }
                SendModeChoice::Multipath => {
                    if self.transfer_state.usb_ready {
                        targets.push((
                            self.transfer_state.usb_target_ip.clone(),
                            self.transfer_state.usb_target_port,
                            "USB".to_string(),
                        ));
                    }
                    if self.transfer_state.wifi_ready {
                        targets.push((
                            self.transfer_state.wifi_target_ip.clone(),
                            self.transfer_state.wifi_target_port,
                            "Wi-Fi".to_string(),
                        ));
                    }
                    if targets.is_empty() {
                        targets.push((
                            self.transfer_state.wifi_target_ip.clone(),
                            self.transfer_state.wifi_target_port,
                            "Wi-Fi".to_string(),
                        ));
                    }
                }
            }

            let (tx, mut rx) = futures::channel::mpsc::unbounded::<TransferProgressSnapshot>();
            let (result_tx, mut result_rx) =
                futures::channel::oneshot::channel::<anyhow::Result<TransferResultData>>();

            let engine_transfer = engine.clone();
            self.engine.tokio_handle.spawn(async move {
                let res = engine_transfer
                    .execute_file_transfer(file_path, targets, move |snap| {
                        let _ = tx.unbounded_send(snap);
                    })
                    .await;
                let _ = result_tx.send(res);
            });

            cx.spawn(async move |this, cx| {
                loop {
                    futures::select_biased! {
                        res = result_rx => {
                            let _ = this.update(cx, |view, cx| {
                                view.transfer_state.is_transferring = false;
                                match res {
                                    Ok(Ok(result_data)) => {
                                        if result_data.integrity_ok {
                                            view.recent_sends.insert(0,(result_data.file_name.clone(),view.transfer_state.target_name.clone()));
                                            view.recent_sends.truncate(8);
                                        }
                                        view.transfer_state.completed_result = Some(result_data);
                                    }
                                    Ok(Err(e)) => {
                                        view.transfer_state.error_message = Some(format!("Transfer failed: {}", e));
                                    }
                                    Err(e) => {
                                        view.transfer_state.error_message = Some(format!("Transfer task error: {}", e));
                                    }
                                }
                                cx.notify();
                            });
                            break;
                        }
                        snap = rx.next() => {
                            if let Some(snap) = snap {
                                let _ = this.update(cx, |view, cx| {
                                    view.transfer_state.live_progress = Some(snap);
                                    cx.notify();
                                });
                            }
                        }
                    }
                }
            }).detach();
        }
    }
}

impl Render for ShareDashApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut root = div()
            .flex()
            .flex_row()
            .size_full()
            .bg(theme::bg_base())
            .text_color(theme::text_primary())
            .font_family("Segoe UI");

        let mut sidebar = div().w(px(192.)).flex_shrink_0().h_full().flex().flex_col().p_3().gap_2()
            .bg(theme::bg_inset()).border_r_1().border_color(theme::border_card())
            .child(div().flex().items_center().gap_2().mb_5().child(android_mark()).child(section_title("ShareDash")));
        for (view,id,label) in [(ActiveView::Transfer,"nav-send","Send"),(ActiveView::Receive,"nav-receive","Receive"),(ActiveView::Home,"nav-devices","Devices")] {
            let selected = self.active_view == view || (view==ActiveView::Home && matches!(self.active_view,ActiveView::Wizard|ActiveView::PcToPc|ActiveView::Info));
            sidebar=sidebar.child(nav_button(id,label,selected).on_click(cx.listener(move |this,_,_,cx|this.navigate_to(view,cx))));
        }
        if self.home_status.paired_peer.is_some() && !self.transfer_state.is_transferring
            && !self.receive_activity.files.iter().any(|f| f.status.is_active()) {
            sidebar = sidebar.child(action_button("disconnect-peer", "Disconnect device", false)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.wizard_generation += 1;
                    if let Some(job) = this.wizard_job.take() { job.abort(); }
                    *this.engine.state.active_paired_peer.lock() = None;
                    let endpoint = this.engine.paired_endpoint.lock().take();
                    if let Some(endpoint) = endpoint {
                        let ip = endpoint.ip;
                        let port = endpoint.port;
                        let id = this.engine.state.device_id.clone();
                        let name = this.engine.state.device_name();
                        this.engine.tokio_handle.spawn(async move {
                            if let Ok(client) = reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(3)).build() {
                                let _ = client.post(format!("http://{ip}:{port}/api/v1/pair/respond"))
                                    .json(&serde_json::json!({"action":"REJECT", "step":"DISCONNECT", "target_device_id":id, "target_name":name}))
                                    .send().await;
                            }
                        });
                    }
                    *this.engine.state.pending_pair.lock() = None;
                    *this.engine.state.outgoing_pair.lock() = None;
                    this.home_status.paired_peer = None;
                    this.home_status.pending_pair = None;
                    this.transfer_state = TransferViewState::default();
                    this.wizard_state = WizardViewState::default();
                    this.pc2pc_state = PcToPcViewState::default();
                    this.mode_selected = false;
                    this.navigate_to(ActiveView::Home, cx);
                })));
        }

        let settings_tile = div().id("sidebar-settings").tab_index(0).cursor_pointer()
            .rounded(theme::corner_md()).p_3().flex().items_center().gap_2()
            .bg(if self.active_view==ActiveView::Settings {theme::bg_active()}else{theme::bg_inset()})
            .hover(|el|el.bg(theme::bg_hover())).focus(|el|el.bg(theme::bg_active()))
            .child(div().flex_1().min_w(px(0.)).flex().flex_col()
                .child(div().truncate().child(self.home_status.device_name.clone()))
                .child(div().text_xs().text_color(theme::text_muted()).child("Settings")))
            .child(div().font_family("Segoe Fluent Icons").child("\u{e713}"))
            .on_click(cx.listener(|this,_,_,cx|this.navigate_to(ActiveView::Settings,cx)));
        root = root.child(sidebar.child(div().flex_1()).child(settings_tile));
        let animate = self.system_motion && !self.preferences.reduce_motion;
        // ── Active View Dispatcher ────────────────────────────
        let content = match self.active_view {
            ActiveView::Settings => self.settings_view(cx),
            ActiveView::Home => {
                render_home_view(
                    &self.home_status,
                    cx.listener(|this, _, _, cx| this.navigate_to(ActiveView::Wizard, cx)),
                    cx.listener(|this, _, _, cx| this.navigate_to(ActiveView::PcToPc, cx)),
                    cx.listener(|this, _, _, cx| this.navigate_to(ActiveView::Transfer, cx)),
                    cx.listener(|this, _, _, cx| this.navigate_to(ActiveView::Info, cx)),
                    cx.listener(|this, _, _, _| open_download_directory(this.preferences.destination())),
                    cx.listener(|this, _, _, cx| this.respond_to_pair("ACCEPT", cx)),
                    cx.listener(|this, _, _, cx| this.respond_to_pair("REJECT", cx)),
                )
            }
            ActiveView::Wizard => {
                render_wizard_view(
                    &self.wizard_state, animate,
                    cx.listener(|this, _, _, cx| this.navigate_to(ActiveView::Home, cx)),
                    cx.listener(|this, _, _, cx| {
                        this.wizard_state.logs.push(LogEntry::info("Join the Wi-Fi Direct network shown on your phone."));
                        let engine = this.engine.clone();
                        let (tx, rx) = futures::channel::oneshot::channel();
                        this.engine.tokio_handle.spawn(async move {
                            let networks = wifi::wifi_networks().await;
                            if let Some(ip) = engine.direct_peer(&networks, None).await {
                                if engine.pair_handshake_target(&ip, 54321).await {
                                    let _ = tx.send(Some((ip, 54321)));
                                    return;
                                }
                            }
                            let _ = tx.send(None);
                        });
                        cx.spawn(async move |this, cx| {
                            let target = rx.await.ok().flatten();
                            let _ = this.update(cx, |view, cx| {
                                if let Some((ip, port)) = target {
                                    view.transfer_state.wifi_target_ip = ip;
                                    view.transfer_state.wifi_target_port = port;
                                    view.transfer_state.wifi_ready = true;
                                    view.transfer_state.send_mode = SendModeChoice::WifiOnly;
                                    view.active_view = ActiveView::Transfer;
                                } else {
                                    view.wizard_state.logs.push(LogEntry::warn("Start Wi-Fi Direct on your phone, join its network on this PC, then try again."));
                                }
                                cx.notify();
                            });
                        }).detach();
                        cx.notify();
                    }),
                    cx.listener(|_, _, _, _| {
                        crate::hotspot::open_windows_wifi_settings();
                    }),
                    cx.listener(|this, _, _, cx| this.start_wizard_flow(false, cx)),
                    cx.listener(|this, _, _, cx| this.start_wizard_flow(true, cx)),
                    cx.listener(|this, _, _, cx| {
                        // Proceed to send files with wizard settings
                        this.transfer_state.usb_ready = this.wizard_state.usb_ready;
                        if !this.wizard_state.usb_ip.is_empty() {
                            this.transfer_state.usb_target_ip = this.wizard_state.usb_ip.clone();
                            this.transfer_state.usb_target_port = this.wizard_state.usb_port;
                        }
                        this.transfer_state.wifi_ready = this.wizard_state.wifi_ready;
                        if let Some(ref w_ip) = this.wizard_state.wifi_ip {
                            this.transfer_state.wifi_target_ip = w_ip.clone();
                        }
                        this.navigate_to(ActiveView::Transfer, cx);
                    }),
                )
            }
            ActiveView::PcToPc => {
                render_pc2pc_view(
                    &self.pc2pc_state, animate,
                    cx.listener(|this, _, _, cx| this.navigate_to(ActiveView::Home, cx)),
                    cx.listener(|this, _, _, cx| this.start_pc2pc_flow(cx)),
                    cx.listener(|this, target: &(String,u16), _, cx| {
                        if this.pc2pc_state.connecting {return;}
                        this.pc2pc_state.connecting=true;
                        cx.notify();
                        let engine=this.engine.clone();
                        let (ip,port)=target.clone();
                        let (tx,rx)=futures::channel::oneshot::channel();
                        this.engine.tokio_handle.spawn(async move {
                            let _=tx.send(engine.pair_handshake_target(&ip,port).await);
                        });
                        cx.spawn(async move |this,cx| {
                            let ok=rx.await.unwrap_or(false);
                            let _=this.update(cx, |view,cx| {
                                view.pc2pc_state.connecting=false;
                                if !ok {view.pc2pc_state.logs.push(LogEntry::fail("Could not connect to the other PC."));}
                                cx.notify();
                            });
                        }).detach();
                    }),
                    cx.listener(|this, _, _, cx| {
                        if this.pc2pc_state.connecting {return;}
                        this.pc2pc_state.connecting=true;
                        cx.notify();
                        // Manual connect by IP
                        let ip = this.pc2pc_state.manual_ip_input.clone();
                        let ip_for_tokio = ip.clone();
                        let ip_for_ui = ip.clone();
                        let engine = this.engine.clone();
                        let (tx, rx) = futures::channel::oneshot::channel::<bool>();

                        this.engine.tokio_handle.spawn(async move {
                            let parts: Vec<&str> = ip_for_tokio.split(':').collect();
                            let target_ip = parts[0].to_string();
                            let target_port: u16 =
                                parts.get(1).and_then(|p| p.parse().ok()).unwrap_or(54321);

                            if engine.http_probe(&target_ip, target_port).await {
                                let ok =
                                    engine.pair_handshake_target(&target_ip, target_port).await;
                                let _ = tx.send(ok);
                            } else {
                                let _ = tx.send(false);
                            }
                        });

                        cx.spawn(async move |this, cx| {
                            let ok = rx.await.unwrap_or(false);
                            let _ = this.update(cx, |view, cx| {
                                view.pc2pc_state.connecting=false;
                                let parts: Vec<&str> = ip_for_ui.split(':').collect();
                                let target_ip = parts[0].to_string();
                                let target_port: u16 =
                                    parts.get(1).and_then(|p| p.parse().ok()).unwrap_or(54321);
                                if ok {
                                    view.pc2pc_state.current_phase = 5;
                                    view.pc2pc_state.wifi_ready = true;
                                    view.pc2pc_state.target_ip = target_ip.clone();
                                    view.pc2pc_state.target_port = target_port;
                                    view.pc2pc_state.logs.push(LogEntry::ok(format!(
                                        "Connected to PC at {}:{}",
                                        target_ip, target_port
                                    )));
                                } else {
                                    view.pc2pc_state.logs.push(LogEntry::fail(
                                        "Pairing handshake rejected or host unreachable.",
                                    ));
                                }
                                cx.notify();
                            });
                        })
                        .detach();
                    }),
                    cx.listener(|this, _, _, cx| {
                        this.transfer_state.wifi_ready = true;
                        this.transfer_state.wifi_target_ip = this.pc2pc_state.target_ip.clone();
                        this.transfer_state.wifi_target_port = this.pc2pc_state.target_port;
                        this.transfer_state.target_name = this.pc2pc_state.selected_pc_name.clone();
                        this.mode_selected = true;
                        this.transfer_state.send_mode = SendModeChoice::WifiOnly;
                        this.navigate_to(ActiveView::Transfer, cx);
                    }),
                )
            }
            ActiveView::Transfer => {
                render_transfer_view(
                    &self.transfer_state,
                    self.home_status.paired_peer.as_deref(), animate,
                    cx.listener(|this, _, _, cx| {
                        let Some(ip) = this.transfer_state.direct_candidate.clone() else { return };
                        let engine = this.engine.clone();
                        let (tx, rx) = futures::channel::oneshot::channel();
                        this.transfer_state.pairing_direct = true;
                        this.engine.tokio_handle.spawn(async move {
                            let ok = engine.pair_handshake_target(&ip, 54321).await;
                            let _ = tx.send((ok, ip));
                        });
                        cx.spawn(async move |this, cx| {
                            let result = rx.await;
                            let _ = this.update(cx, |view, cx| {
                                view.transfer_state.pairing_direct = false;
                                if let Ok((true, ip)) = result {
                                    view.transfer_state.wifi_target_ip = ip;
                                    view.transfer_state.wifi_ready = true;
                                    view.transfer_state.send_mode = SendModeChoice::WifiOnly;
                                    view.transfer_state.error_message = None;
                                } else {
                                    view.transfer_state.error_message = Some("Phone pairing was not confirmed.".into());
                                }
                                cx.notify();
                            });
                        }).detach();
                        cx.notify();
                    }),
                    cx.listener(|this,paths: &ExternalPaths,_,cx|{
                        let [path]=paths.paths() else {this.transfer_state.error_message=Some("Choose one file or folder.".into());cx.notify();return;};
                        let path=path.clone();
                        let Ok(meta)=std::fs::metadata(&path) else {return;};
                        this.transfer_state.is_directory=meta.is_dir();
                        this.transfer_state.selected_file_size=if meta.is_dir(){super::engine::get_directory_size(&path)}else{meta.len()};
                        this.transfer_state.selected_file_name=path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                        this.transfer_state.selected_path=Some(path);
                        this.transfer_state.error_message=None;
                        cx.notify();
                    }),
                    cx.listener(|this, _, _, cx| this.navigate_to(ActiveView::Home, cx)),
                    cx.listener(|_this, _, _, cx| {
                        // Browse file via native Windows dialog on a dedicated thread to avoid COM conflicts
                        let (tx, rx) = futures::channel::oneshot::channel::<Option<PathBuf>>();
                        std::thread::spawn(move || {
                            let file = rfd::FileDialog::new().pick_file();
                            let _ = tx.send(file);
                        });

                        cx.spawn(async move |this, cx| {
                            if let Ok(Some(file)) = rx.await {
                                let size = std::fs::metadata(&file).map(|m| m.len()).unwrap_or(0);
                                let name = file
                                    .file_name()
                                    .and_then(|n| n.to_str())
                                    .unwrap_or("file")
                                    .to_string();
                                let _ = this.update(cx, |view, cx| {
                                    view.transfer_state.selected_path = Some(file);
                                    view.transfer_state.selected_file_name = name;
                                    view.transfer_state.selected_file_size = size;
                                    view.transfer_state.is_directory = false;
                                    view.transfer_state.completed_result = None;
                                    cx.notify();
                                });
                            }
                        })
                        .detach();
                    }),
                    cx.listener(|_this, _, _, cx| {
                        // Browse folder via native Windows dialog on a dedicated thread to avoid COM conflicts
                        let (tx, rx) = futures::channel::oneshot::channel::<Option<PathBuf>>();
                        std::thread::spawn(move || {
                            let folder = rfd::FileDialog::new().pick_folder();
                            let _ = tx.send(folder);
                        });

                        cx.spawn(async move |this, cx| {
                            if let Ok(Some(folder)) = rx.await {
                                let size = crate::gui::engine::get_directory_size(&folder);
                                let name = folder
                                    .file_name()
                                    .and_then(|n| n.to_str())
                                    .unwrap_or("folder")
                                    .to_string();
                                let _ = this.update(cx, |view, cx| {
                                    view.transfer_state.selected_path = Some(folder);
                                    view.transfer_state.selected_file_name = name;
                                    view.transfer_state.selected_file_size = size;
                                    view.transfer_state.is_directory = true;
                                    view.transfer_state.completed_result = None;
                                    cx.notify();
                                });
                            }
                        })
                        .detach();
                    }),
                    cx.listener(|this, _, _, cx| {
                        this.mode_selected = true;
                        this.transfer_state.send_mode = SendModeChoice::UsbOnly;
                        cx.notify();
                    }),
                    cx.listener(|this, _, _, cx| {
                        this.mode_selected = true;
                        this.transfer_state.send_mode = SendModeChoice::WifiOnly;
                        cx.notify();
                    }),
                    cx.listener(|this, _, _, cx| {
                        this.mode_selected = true;
                        this.transfer_state.send_mode = SendModeChoice::Multipath;
                        cx.notify();
                    }),
                    cx.listener(|this, _, _, cx| {
                        this.trigger_start_transfer(cx);
                    }),
                    cx.listener(|this, _, _, cx| {
                        this.engine
                            .state
                            .active_sender_cancel_flag
                            .store(true, std::sync::atomic::Ordering::SeqCst);
                        this.transfer_state.is_transferring = false;
                        cx.notify();
                    }),
                    cx.listener(|this, _, _, cx| {
                        this.transfer_state.selected_path = None;
                        this.transfer_state.completed_result = None;
                        cx.notify();
                    }),
                )
            }
            ActiveView::Receive => render_receive_view(
                &self.receive_activity,
                &self.home_status.device_name,
                self.home_status.paired_peer.as_deref().or_else(|| (self.transfer_state.usb_ready || self.transfer_state.wifi_ready).then_some(self.transfer_state.target_name.as_str())),
                &self.preferences.destination(), animate,
                cx.listener(|this, _, _, _| open_download_directory(this.preferences.destination())),
            ),
            ActiveView::Info => render_info_view(
                &self.info_state,
                cx.listener(|this, _, _, cx| this.navigate_to(ActiveView::Home, cx)),
                cx.listener(|_, _, _, _| {
                    crate::hotspot::open_windows_wifi_settings();
                }),
                cx.listener(|_, _, _, _| {
                    let _ = std::process::Command::new("powershell")
                        .args([
                            "-NoProfile",
                            "-Command",
                            "Start-Process 'ms-settings:network-mobilehotspot'",
                        ])
                        .spawn();
                }),
                cx.listener(|this, _, _, _| {
                    open_download_directory(this.preferences.destination());
                }),
                cx.listener(|_, _, _, _| {
                    let dir = super::transfer_log::directory();
                    if let Err(e) = std::fs::create_dir_all(&dir)
                        .and_then(|_| std::process::Command::new("explorer").arg(dir).spawn()) {
                        tracing::warn!("Could not open transfer logs: {e}");
                    }
                }),
            ),
        };

        let content = if self.active_view == ActiveView::Transfer && !self.recent_sends.is_empty() {
            content.child(panel().child(section_title("Recently sent")).children(self.recent_sends.iter().map(|(name,peer)|
                div().flex().justify_between().child(name.clone()).child(div().text_color(theme::text_secondary()).child(peer.clone()))
            )))
        } else {content};
        root.child(
            div()
                .id(SharedString::from(format!(
                    "view-scroll-{:?}",
                    self.active_view
                )))
                .flex_1()
                .min_h(px(0.0))
                .w_full()
                .overflow_y_scroll()
                .child(div().w_full().max_w(px(1160.0)).mx_auto().child(content)),
        )
    }
}

fn open_download_directory(path: PathBuf) {
    if let Err(error) = std::fs::create_dir_all(&path)
        .and_then(|()| std::process::Command::new("explorer").arg(path).spawn())
    {
        tracing::warn!("Could not open the received files folder: {error}");
    }
}
