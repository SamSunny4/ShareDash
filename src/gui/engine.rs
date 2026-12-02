//! ShareDash GUI Backend Engine
//!
//! Spawns the Axum HTTP & WebSocket server, handles background discovery (UDP, ADB),
//! and provides all transfer & wizard capabilities for the GUI without touching CLI code.

use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::{
    extract::{ConnectInfo, State},
    response::IntoResponse,
    routing::{get, post},
    Json, Router,
};
use parking_lot::Mutex;
use tower_http::cors::{Any, CorsLayer};

use super::{adb, receive, transfer_log, wifi};
use serde_json::json;
use crate::discovery::{PairingManager, PeerDiscovery, WifiCapsInfo};
use crate::hotspot;
use crate::scheduler::metrics::SchedulerTelemetry;
use crate::server::api::{
    cancel_all_active_transfers, cancel_transfer, confirm_pair_session, connect_to_remote_peer,
    create_pair_session, detect_transports, get_connection_bridges, get_device_info,
    get_discovered_peers, get_pairing_status, get_pending_pair_request, get_wifi_caps_handler,
    handle_incoming_pair_request, handle_start_hotspot, list_transfers,
    open_received_folder, open_windows_hotspot_settings, prepare_transfer,
    respond_to_pair_request, start_benchmark_transfer, upload_and_transfer_files, verify_pair_pin,
    AppState, IncomingPairRequest, PairRespondRequest, WifiConnectPayload,
};
use crate::server::ws_telemetry::ws_telemetry_handler;
use crate::storage::manifest_db::ManifestDb;

/// Live channel telemetry state for GUI
#[derive(Clone, Debug, Default)]
pub struct ChannelStats {
    pub name: String,
    pub icon: String,
    pub bytes_sent: u64,
    body_bytes_sent: u64,
    pub speed_mb_s: f64,
    pub speed_gbps: f64,
    pub chunks_sent: usize,
}

/// Overall transfer progress snapshot
#[derive(Clone, Debug, Default)]
pub struct TransferProgressSnapshot {
    pub file_name: String,
    pub total_bytes: u64,
    pub bytes_transferred: u64,
    pub progress_pct: f64,
    pub speed_mb_s: f64,
    pub speed_gbps: f64,
    pub eta_seconds: f64,
    pub channels: Vec<ChannelStats>,
    pub status: String,
}

/// Discovered network device for the GUI list
#[derive(Clone, Debug)]
pub struct DiscoveredDevice {
    pub name: String,
    pub address: String,
    pub port: u16,
    pub transport: String,
}

#[derive(Clone)]
pub struct PairedEndpoint {
    pub name: String,
    pub id: Option<String>,
    pub ip: String,
    pub port: u16,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct GuiInstanceLock {
    port: u16,
    token: String,
    pid: u32,
}

#[derive(Clone)]
struct GuiActivateState {
    token: String,
    tx: futures::channel::mpsc::UnboundedSender<Option<PathBuf>>,
}

#[derive(serde::Deserialize)]
struct GuiActivatePayload {
    token: String,
    path: Option<PathBuf>,
}

async fn handle_gui_activate(
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    State(state): State<GuiActivateState>,
    Json(payload): Json<GuiActivatePayload>,
) -> impl IntoResponse {
    if !addr.ip().is_loopback() {
        return (axum::http::StatusCode::FORBIDDEN, "Loopback access only").into_response();
    }
    if payload.token != state.token {
        return (axum::http::StatusCode::UNAUTHORIZED, "Invalid instance token").into_response();
    }
    let _ = state.tx.unbounded_send(payload.path);
    (
        axum::http::StatusCode::OK,
        Json(serde_json::json!({ "ok": true })),
    )
        .into_response()
}

/// Forward a file/folder path or activation signal to an already-running ShareDash GUI instance.
pub fn try_activate_running_instance(
    port: u16,
    share_path: Option<&Path>,
    data_dir: &Path,
) -> bool {
    use std::io::{Read, Write};
    let lock_file = data_dir.join("gui-instance.json");
    let Ok(raw) = std::fs::read_to_string(&lock_file) else {
        return false;
    };
    let Ok(lock) = serde_json::from_str::<GuiInstanceLock>(&raw) else {
        return false;
    };
    if lock.port != port {
        return false;
    }

    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let Ok(mut stream) = std::net::TcpStream::connect_timeout(&addr, Duration::from_millis(600))
    else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));

    let body = serde_json::json!({
        "token": lock.token,
        "path": share_path.map(|p| p.to_path_buf()),
    })
    .to_string();
    let req = format!(
        "POST /api/v1/gui/activate HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    if stream.write_all(req.as_bytes()).is_err() {
        return false;
    }

    let mut resp = [0u8; 64];
    let Ok(n) = stream.read(&mut resp) else {
        return false;
    };
    let status_line = String::from_utf8_lossy(&resp[..n]);
    if !(status_line.starts_with("HTTP/1.1 200") || status_line.starts_with("HTTP/1.0 200")) {
        return false;
    }

    #[cfg(windows)]
    unsafe {
        windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(lock.pid);
    }

    true
}

pub struct GuiEngine {
    pub(super) preferences: super::settings::Preferences,
    pub state: AppState,
    pub paired_endpoint: Mutex<Option<PairedEndpoint>>,
    pub tokio_handle: tokio::runtime::Handle,
    pub is_transfer_active: Arc<std::sync::atomic::AtomicBool>,
    pub(super) receive_activity: tokio::sync::watch::Receiver<receive::ReceiveActivity>,
    pub(super) activate_rx: Mutex<Option<futures::channel::mpsc::UnboundedReceiver<Option<PathBuf>>>>,
    adb_model_cache: Arc<Mutex<HashMap<String, String>>>,
    verified_wifi_route: Mutex<Option<(Ipv4Addr, Ipv4Addr)>>,
}

impl GuiEngine {
    pub(super) fn take_activate_rx(
        &self,
    ) -> Option<futures::channel::mpsc::UnboundedReceiver<Option<PathBuf>>> {
        self.activate_rx.lock().take()
    }

    /// Initialize the background engine (HTTP server, discovery, telemetry)
    pub async fn start(port: u16, name: String, db_path: PathBuf) -> anyhow::Result<Self> {
        Self::start_on(SocketAddr::from(([0, 0, 0, 0], port)), name, db_path, true).await
    }

    async fn start_on(addr: SocketAddr, name: String, db_path: PathBuf, manage_adb: bool) -> anyhow::Result<Self> {
        let preferences = if manage_adb { super::settings::Preferences::load()? } else { Default::default() };
        let name = if name == "ShareDash Desktop" { preferences.name.clone().unwrap_or(name) } else { name };
        let listener = tokio::net::TcpListener::bind(addr).await?;
        let port = listener.local_addr()?.port();
        transfer_log::record("gui_start", json!({"version":env!("CARGO_PKG_VERSION"), "port":port}));
        let (telemetry_tx, _) = tokio::sync::broadcast::channel::<SchedulerTelemetry>(512);
        let is_transfer_active = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let adb_model_cache = Arc::new(Mutex::new(HashMap::new()));

        let data_dir = db_path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .unwrap_or_else(crate::default_data_dir);
        let _ = std::fs::create_dir_all(&data_dir);

        // Persistent Device ID
        let device_id_file = data_dir.join("device_id.txt");
        let device_id = if let Ok(existing_id) = std::fs::read_to_string(&device_id_file) {
            let trimmed = existing_id.trim().to_string();
            if !trimmed.is_empty() {
                trimmed
            } else {
                let new_id = uuid::Uuid::new_v4().to_string();
                let _ = std::fs::write(&device_id_file, &new_id);
                new_id
            }
        } else {
            let new_id = uuid::Uuid::new_v4().to_string();
            let _ = std::fs::write(&device_id_file, &new_id);
            new_id
        };

        let instance_token = uuid::Uuid::new_v4().to_string();
        if manage_adb {
            let lock = GuiInstanceLock {
                port,
                token: instance_token.clone(),
                pid: std::process::id(),
            };
            if let Ok(json_str) = serde_json::to_string(&lock) {
                let _ = std::fs::write(data_dir.join("gui-instance.json"), json_str);
            }
        }
        let (activate_tx, activate_rx) = futures::channel::mpsc::unbounded();
        let activate_state = GuiActivateState {
            token: instance_token,
            tx: activate_tx,
        };

        let manifest_db = Arc::new(ManifestDb::open(&db_path)?);
        let pairing_mgr = Arc::new(PairingManager::new(device_id.clone(), name.clone()));
        let discovery = Arc::new(PeerDiscovery::with_name(
            device_id.clone(),
            pairing_mgr.device_name.clone(),
            std::env::consts::OS.to_string(),
            port,
        ));

        // Start UDP peer discovery
        if let Err(e) = discovery.start().await {
            tracing::warn!("Could not start UDP discovery: {}", e);
        }



        let state = AppState {
            device_id,
            receive_directory: Arc::new(Mutex::new(preferences.destination())),
            server_port: port,
            pairing_mgr,
            discovery,
            manifest_db,
            telemetry_tx: telemetry_tx.clone(),
            active_transfers: Arc::new(Mutex::new(HashMap::new())),
            pending_pair: Arc::new(Mutex::new(None)),
            active_paired_peer: Arc::new(Mutex::new(None)),
            outgoing_pair: Arc::new(Mutex::new(None)),
            active_sender_cancel_flag: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        };

        let cors = CorsLayer::new()
            .allow_origin(Any)
            .allow_methods(Any)
            .allow_headers(Any);

        let (incoming_tx, incoming_rx) = tokio::sync::broadcast::channel(512);
        let (activity_tx, receive_activity) =
            tokio::sync::watch::channel(receive::ReceiveActivity::default());
        tokio::spawn(receive::monitor(incoming_rx, activity_tx, telemetry_tx.clone()));
        let receive_state = AppState {
            telemetry_tx: incoming_tx,
            ..state.clone()
        };
        let chunk_state = receive_state.clone();
        let chunk_receiver = Arc::new(receive::ChunkReceiver::default());
        let ws_telemetry_tx = telemetry_tx.clone();
        let app = Router::new()
            .route("/api/v1/info", get(get_device_info))
            .route("/api/v1/peers", get(get_discovered_peers))
            .route("/api/v1/bridges", get(get_connection_bridges))
            .route("/api/v1/transports/detect", get(detect_transports))
            .route("/api/v1/pair/create", post(create_pair_session))
            .route("/api/v1/pair/verify", post(verify_pair_pin))
            .route("/api/v1/pair/request", post(incoming_pair_request))
            .route("/api/v1/pair/incoming", get(get_pending_pair_request))
            .route("/api/v1/pair/respond", post(gui_pair_response))
            .route("/api/v1/pair/confirm", post(confirm_pair_session))
            .route("/api/v1/pair/connect", post(connect_to_remote_peer))
            .route("/api/v1/pair/status", get(get_pairing_status))
            .route("/api/v1/storage/open_folder", post(open_received_folder))
            .route("/api/v1/wifi_caps", get(get_wifi_caps_handler))
            .route("/api/v1/wifi_connect", post(handle_wifi_connect))
            .route("/api/v1/hotspot/start", post(handle_start_hotspot))
            .route("/api/v1/hotspot/open-settings", post(open_windows_hotspot_settings))
            .route("/api/v1/transfers", get(list_transfers))
            .route(
                "/api/v1/transfers/chunk",
                post(move |headers, body| async move {
                    chunk_receiver.receive(chunk_state, headers, body).await
                }),
            )
            .route(
                "/api/v1/transfers/send",
                post(upload_and_transfer_files).with_state(receive_state),
            )
            .route("/api/v1/transfers/prepare", post(prepare_transfer))
            .route("/api/v1/transfers/:id/cancel", post(cancel_transfer))
            .route("/api/v1/transfers/cancel", post(cancel_all_active_transfers))
            .route("/api/v1/benchmark/start", post(start_benchmark_transfer))
            .route(
                "/api/v1/gui/activate",
                post(handle_gui_activate).with_state(activate_state),
            )
            .route(
                "/ws/telemetry",
                get(move |ws| ws_telemetry_handler(ws, ws_telemetry_tx.subscribe())),
            )
            .layer(cors)
            .layer(axum::extract::DefaultBodyLimit::disable())
            .with_state(state.clone());

        tokio::spawn(async move {
            let service = app.into_make_service_with_connect_info::<SocketAddr>();
            if let Err(error) = axum::serve(listener, service).await {
                tracing::error!("GUI HTTP listener stopped: {error}");
            }
        });

        let transfer_active = is_transfer_active.clone();
        tokio::spawn(async move {
            if !manage_adb { return; }
            let mut adb_path = None;
            let mut interval = tokio::time::interval(Duration::from_secs(3));
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                interval.tick().await;
                if transfer_active.load(std::sync::atomic::Ordering::Relaxed) {
                    continue;
                }
                if adb_path.is_none() {
                    adb_path = adb::find().await;
                }
                if let Some(path) = &adb_path {
                    let devices = adb::devices(path).await;
                    for serial in &devices {
                        adb::ensure_reverse(path, serial, port).await;
                    }
                    if let Some(serial) = devices.first() {
                        adb::ensure_forward(path, serial).await;
                    }
                }
            }
        });

        Ok(Self {
            preferences,
            paired_endpoint: Mutex::new(None),
            state,
            tokio_handle: tokio::runtime::Handle::current(),
            is_transfer_active,
            receive_activity,
            activate_rx: Mutex::new(Some(activate_rx)),
            adb_model_cache,
            verified_wifi_route: Mutex::new(None),
        })
    }

    // ═══════════════════════════════════════════════════════════
    //  USB & HARDWARE DETECTION
    // ═══════════════════════════════════════════════════════════

    pub async fn check_usb_status(&self) -> (bool, Option<String>, Option<String>) {
        let mut usb_connected = false;
        let mut usb_name = None;
        let mut rndis_ip = None;

        // 1. Check RNDIS Tethering FIRST (Direct hardware line speed ~35-42 MB/s)
        if let Some((ip, name)) = hotspot::detect_usb_tethering_peer_detailed().await {
            rndis_ip = Some(ip);
            usb_name = Some(name);
            usb_connected = true;
        }

        // 2. Check direct USB network peers if not already detected
        if !usb_connected {
            let direct_peers = hotspot::scan_direct_usb_pc_peers().await;
            if let Some(peer) = direct_peers.into_iter().find(|p| {
                p.is_usb_direct
                    || p.ip.starts_with("169.254.")
                    || p.ip.starts_with("192.168.42.")
                    || p.ip.starts_with("192.168.43.")
            }) {
                rndis_ip = Some(peer.ip);
                usb_name = Some(peer.device_name);
                usb_connected = true;
            }
        }

        // 3. Check ADB (Fallback fast-path ~20 MB/s or device identification)
        let (adb_ok, adb_name) = self.check_adb().await;
        if adb_ok {
            usb_connected = true;
            if usb_name.is_none() {
                usb_name = adb_name;
            }
        }

        (usb_connected, usb_name, rndis_ip)
    }

    pub(super) async fn verified_usb_return(&self, rndis: Option<&str>, peer: &PairedEndpoint) -> Option<(String, u16)> {
        let wireless = self.verified_wifi_route.lock().as_ref()
            .filter(|(dst, local)| route_source(*dst) == Some(*local)).map(|(dst, _)| dst.to_string());
        let rndis = rndis.filter(|ip| Some(*ip) != wireless.as_deref());
        for (ip, port) in rndis.map(|ip| (ip, adb::PHONE_PORT)).into_iter()
            .chain(std::iter::once(("127.0.0.1", adb::BRIDGE_PORT))) {
            if let Some(id) = self.peer_id_at(ip, port).await {
                if peer.id.as_ref().map_or(peer.ip == ip && peer.port == port, |expected| expected == &id) {
                    return Some((ip.to_string(), port));
                }
            }
        }
        None
    }

    pub async fn check_adb(&self) -> (bool, Option<String>) {
        let Some(path) = adb::find().await else {
            return (false, None);
        };
        let devices = adb::devices(&path).await;
        let Some(serial) = devices.first() else {
            return (false, None);
        };

        let cached_model = self.adb_model_cache.lock().get(serial).cloned();
        let model = if let Some(model) = cached_model {
            model
        } else {
            let model = adb::run_on_device(&path, serial, &["shell", "getprop", "ro.product.model"])
                .await
                .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
                .filter(|model| !model.is_empty());
            if let Some(model) = &model {
                self.adb_model_cache.lock().insert(serial.clone(), model.clone());
            }
            model.unwrap_or_else(|| "Android Device".into())
        };
        (true, Some(format!("{model} ({serial})")))
    }

    pub async fn setup_adb_forward(&self) -> bool {
        let Some(path) = adb::find().await else {
            return false;
        };
        let devices = adb::devices(&path).await;
        let Some(serial) = devices.first() else {
            return false;
        };
        adb::ensure_reverse(&path, serial, self.state.server_port).await;
        let forwarded = adb::ensure_forward(&path, serial).await;
        adb::run_on_device(
            &path,
            serial,
            &["shell", "am", "start", "-n", "com.sharedash.app/.MainActivity"],
        )
        .await;
        forwarded
    }

    // ═══════════════════════════════════════════════════════════
    //  HTTP HELPER METHODS
    // ═══════════════════════════════════════════════════════════

    pub async fn http_probe(&self, ip: &str, port: u16) -> bool {
        let url = format!("http://{}:{}/api/v1/info", ip, port);
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(3))
            .build()
            .unwrap_or_default();
        matches!(client.get(&url).send().await, Ok(resp) if resp.status().is_success())
    }

    pub async fn query_phone_wifi_caps_http(&self, ip: &str, port: u16) -> Option<WifiCapsInfo> {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(3))
            .build()
            .ok()?;
        let url = format!("http://{}:{}/api/v1/wifi_caps", ip, port);
        let resp = client.get(&url).send().await.ok()?;
        if resp.status().is_success() {
            resp.json::<WifiCapsInfo>().await.ok()
        } else {
            None
        }
    }

    pub async fn send_wifi_connect_over_usb(
        &self,
        ip: &str,
        port: u16,
        ssid: &str,
        password: &str,
    ) -> bool {
        if let Ok(client) = reqwest::Client::builder().timeout(Duration::from_secs(4)).build() {
            let url = format!("http://{}:{}/api/v1/wifi_connect", ip, port);
            let body = serde_json::json!({
                "ssid": ssid,
                "password": password
            });
            for _ in 0..3 {
                if let Ok(resp) = client.post(&url).json(&body).send().await {
                    if resp.status().is_success() {
                        return true;
                    }
                }
                tokio::time::sleep(Duration::from_millis(600)).await;
            }
        }

        // ADB broadcast intent fallback
        if let Some(path) = adb::find().await {
            if let Some(serial) = adb::devices(&path).await.first() {
                return adb::run_on_device(&path, serial, &[
                    "shell", "am", "broadcast",
                    "-a", "com.sharedash.app.WIFI_CONNECT",
                    "--es", "ssid", ssid,
                    "--es", "password", password,
                ]).await.is_some();
            }
        }

        false
    }


    pub async fn send_start_hotspot_with_band(&self, ip: &str, port: u16, band: &str) -> Option<(String, String, String)> {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(10))
            .build()
            .ok()?;
        let url = format!("http://{}:{}/api/v1/hotspot/start", ip, port);
        let body = serde_json::json!({ "band": band });
        for _ in 0..3 {
            if let Ok(resp) = client.post(&url).json(&body).send().await {
                if resp.status().is_success() {
                    if let Ok(json) = resp.json::<serde_json::Value>().await {
                        let ssid = json.get("ssid")?.as_str()?.to_string();
                        let password = json.get("password")?.as_str()?.to_string();
                        let gw = json.get("gateway").and_then(|g| g.as_str()).unwrap_or("192.168.137.1").to_string();
                        return Some((ssid, password, gw));
                    }
                }
            }
            tokio::time::sleep(Duration::from_millis(600)).await;
        }
        None
    }

    pub async fn pair_handshake_target(&self, ip: &str, port: u16) -> bool {
        let client = match reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(5)).build() {
            Ok(c) => c,
            Err(_) => return false,
        };

        let initiator_ip = ip.parse().ok().and_then(route_source).unwrap_or(Ipv4Addr::LOCALHOST);

        let pin = format!("{:06}", rand::random::<u32>() % 1_000_000);
        let initiator_name = self.state.device_name();
        let body = serde_json::json!({
            "initiator_device_id": self.state.device_id,
            "initiator_name": initiator_name,
            "initiator_ip": initiator_ip,
            "initiator_port": self.state.server_port,
            "pin_code": pin,
            "app_version": env!("CARGO_PKG_VERSION"),
            "status": "PENDING"
        });

        let url = format!("http://{}:{}/api/v1/pair/request", ip, port);
        let Ok(response) = client.post(&url).json(&body).send().await else { return false };
        if !response.status().is_success() { return false; }
        let Ok(reply) = response.json::<serde_json::Value>().await else { return false };
        if reply["success"] != true { return false; }

        let base = format!("http://{}:{}", ip, port);
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if let Ok(response) = client.get(format!("{base}/api/v1/pair/status")).send().await {
                if let Ok(status) = response.json::<serde_json::Value>().await {
                    if status["is_paired"] == true && status["paired_device_name"] == initiator_name {
                        let info = self.peer_info_at(ip, port).await.unwrap_or_default();
                        let name = info["device_name"].as_str().unwrap_or(ip).to_owned();
                        *self.paired_endpoint.lock() = Some(PairedEndpoint {
                            name: name.clone(), id: info["device_id"].as_str().map(str::to_owned),
                            ip: ip.into(), port,
                        });
                        *self.state.active_paired_peer.lock() = Some(name);
                        return true;
                    }
                }
            }
            if Instant::now() >= deadline { return false; }
            tokio::time::sleep(Duration::from_millis(350)).await;
        }
    }

    pub(super) async fn peer_info_at(&self, ip: &str, port: u16) -> Option<serde_json::Value> {
        let client = reqwest::Client::builder().no_proxy()
            .timeout(Duration::from_millis(1200)).build().ok()?;
        client.get(format!("http://{ip}:{port}/api/v1/info")).send().await.ok()?
            .error_for_status().ok()?.json::<serde_json::Value>().await.ok()
    }

    pub async fn peer_id_at(&self, ip: &str, port: u16) -> Option<String> {
        self.peer_info_at(ip, port).await?["device_id"].as_str()
            .filter(|id| !id.is_empty()).map(str::to_owned)
    }

    pub async fn join_phone_wifi(&self, ssid: &str, password: &str, phone_id: &str,
        gateway: &str, usb_info: Option<&serde_json::Value>, status: impl FnMut(String)) -> anyhow::Result<String> {
        let ips = local_peer_ips(usb_info.filter(|info| info["device_id"].as_str() == Some(phone_id)));
        wait_for_wifi_join(ssid, wifi::prepare_phone_wifi_profile(ssid, password), || async {
            let networks = wifi::wifi_networks().await;
            let associated = networks.iter().any(|net| matches_wifi_profile(&net.name, ssid));
            let probe = self.probe_direct(&networks, Some(phone_id), Some(ssid), Some(gateway), &ips).await;
            (associated, probe)
        }, || wifi::request_wifi_join(ssid), status).await
    }

    pub async fn direct_peer(&self, networks: &[wifi::WifiNetwork],
        paired: Option<&PairedEndpoint>) -> Option<String> {
        let mut identity = paired.and_then(|p| p.id.clone());
        let mut ips = Vec::new();
        if let Some(peer) = paired {
            if let Ok(ip) = peer.ip.parse() { ips.push(ip); }
            if identity.is_none() {
                identity = self.peer_id_at(&peer.ip, peer.port).await;
                identity.as_ref()?;
            }
        }
        if let DirectProbe::Verified(ip) = self.probe_direct(networks, identity.as_deref(), None, None, &ips).await {
            return Some(ip);
        }
        // A phone paired over USB can still supply a Direct address on adapters
        // without a default gateway or a recognizable Windows network profile.
        let peer = paired?;
        let info = self.peer_info_at(&peer.ip, peer.port).await?;
        if info["device_id"].as_str() != identity.as_deref() { return None; }
        let ips = local_peer_ips(Some(&info));
        match self.probe_direct(networks, identity.as_deref(), None, info["direct_host_ip"].as_str(), &ips).await {
            DirectProbe::Verified(ip) => Some(ip),
            _ => None,
        }
    }

    /// All verification requests leave from a wireless address. The expected
    /// identity is captured before joining and is independent of any later USB loss.
    async fn probe_direct(&self, networks: &[wifi::WifiNetwork], expected: Option<&str>,
        ssid: Option<&str>, advertised: Option<&str>, known_ips: &[Ipv4Addr]) -> DirectProbe {
        let peers = self.state.discovery.get_active_peers();
        let mut result = DirectProbe::NoRoute;
        for net in networks {
            let named_direct = net.name.to_ascii_uppercase().starts_with("DIRECT-");
            let target_profile = ssid.map_or(named_direct, |s| matches_wifi_profile(&net.name, s));
            if named_direct && !target_profile { continue; }
            let owner = advertised.and_then(|s| s.parse::<Ipv4Addr>().ok()).filter(|ip| net.on_link(*ip));
            let mut candidates = Vec::new();
            let mut add = |ip: Ipv4Addr| {
                if net.on_link(ip) && !candidates.contains(&ip) { candidates.push(ip); }
            };
            if let Some(addr) = owner { add(addr); }
            if target_profile || owner.is_some() || net.name.is_empty() {
                if let Some(ip) = net.gateway() { add(ip); }
                if let Some(ip) = net.dhcp_server() { add(ip); }
            }
            for ip in known_ips { add(*ip); }
            for peer in &peers {
                if peer.os_name.starts_with("Android") {
                    if let std::net::IpAddr::V4(addr) = peer.remote_addr.ip() { add(addr); }
                }
            }
            let Ok(client) = reqwest::Client::builder().no_proxy().local_address(std::net::IpAddr::V4(net.local))
                .default_headers({
                    let mut headers = reqwest::header::HeaderMap::new();
                    if let Ok(id) = self.state.device_id.parse() {
                        headers.insert("x-sharedash-device-id", id);
                    }
                    headers.insert("x-sharedash-server-port", self.state.server_port.into());
                    headers
                })
                .timeout(Duration::from_secs(2)).build() else { continue };
            for address in candidates {
                let network_owner = net.gateway() == Some(address) || net.dhcp_server() == Some(address);
                let identified_on_requested_group = expected.is_some() && (ssid.is_some() || known_ips.contains(&address));
                let proved_route = (target_profile && (network_owner || identified_on_requested_group))
                    || (expected.is_some() && network_owner && (owner.is_some() || known_ips.contains(&address)));
                let attempt = probe_phone_at(&client, address, 54321, expected, proved_route).await;
                if matches!(attempt, DirectProbe::Verified(_)) {
                    *self.verified_wifi_route.lock() = Some((address, net.local));
                    return attempt;
                }
                result = result.max(attempt);
            }
        }
        result
    }

    // ═══════════════════════════════════════════════════════════
    //  NETWORK DISCOVERY
    // ═══════════════════════════════════════════════════════════

    pub async fn scan_devices(&self) -> Vec<DiscoveredDevice> {
        let mut list: Vec<DiscoveredDevice> = Vec::new();

        // 2. From UDP mDNS
        for p in self.state.discovery.get_active_peers() {
            if !list.iter().any(|d| d.name == p.friendly_name) {
                list.push(DiscoveredDevice {
                    name: p.friendly_name,
                    address: p.remote_addr.ip().to_string(),
                    port: p.server_port,
                    transport: "Wi-Fi (mDNS)".to_string(),
                });
            }
        }

        list
    }

    // ═══════════════════════════════════════════════════════════
    //  MULTIPATH FILE TRANSFER EXECUTION
    // ═══════════════════════════════════════════════════════════

    pub async fn execute_file_transfer<F>(
        &self,
        file_path: PathBuf,
        targets: Vec<(String, u16, String)>,
        on_progress: F,
    ) -> anyhow::Result<crate::gui::widgets::TransferResultData>
    where
        F: Fn(TransferProgressSnapshot) + Send + Sync + 'static,
    {
        anyhow::ensure!(!targets.is_empty(), "No connected transfer link");
        let is_dir = file_path.is_dir();
        let (target_file_path, file_name, file_size, is_temp_zip) = if is_dir {
            let (zip_path, size) = package_directory_to_zip(&file_path)?;
            let name = zip_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("folder.zip")
                .to_string();
            (zip_path, name, size, true)
        } else {
            let name = file_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("file")
                .to_string();
            let size = std::fs::metadata(&file_path).map(|m| m.len()).unwrap_or(0);
            (file_path.clone(), name, size, false)
        };

        let file_size_mb = file_size as f64 / (1024.0 * 1024.0);
        let start_time = Instant::now();

        // Mark transfer active to pause background hardware polling & ADB commands
        self.is_transfer_active.store(true, std::sync::atomic::Ordering::SeqCst);
        struct TransferGuard(Arc<std::sync::atomic::AtomicBool>);
        impl Drop for TransferGuard {
            fn drop(&mut self) {
                self.0.store(false, std::sync::atomic::Ordering::SeqCst);
            }
        }
        let _guard = TransferGuard(self.is_transfer_active.clone());

        let channel_states: Vec<(Arc<Mutex<ChannelStats>>, String, u16, String)> = targets
            .iter()
            .map(|(ip, port, name)| {
                let icon = if name.contains("USB") { "⚡" } else { "📶" };
                let state = Arc::new(Mutex::new(ChannelStats {
                    name: name.clone(),
                    icon: icon.to_string(),
                    bytes_sent: 0,
                    body_bytes_sent: 0,
                    speed_mb_s: 0.0,
                    speed_gbps: 0.0,
                    chunks_sent: 0,
                }));
                (state, ip.clone(), *port, name.clone())
            })
            .collect();

        let stop_ui = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop_ui_clone = stop_ui.clone();
        let channel_states_ui: Vec<Arc<Mutex<ChannelStats>>> =
            channel_states.iter().map(|c| c.0.clone()).collect();
        let total_size = file_size;
        let file_name_clone = file_name.clone();

        let progress_cb = Arc::new(on_progress);
        let progress_cb_clone = progress_cb.clone();

        let transfer_id = uuid::Uuid::new_v4().to_string();
        transfer_log::record("send_start", json!({"id": transfer_id, "file": file_name,
            "bytes": file_size, "targets": targets}));
        let contents = GuiFileSource::open(&target_file_path, file_size)
            .inspect_err(|e| transfer_log::record("send_failed", json!({"id":transfer_id, "reason":e.to_string()})))?;
        let sample_id = transfer_id.clone();
        let transfer_start = Instant::now();
        let ui_handle = self.tokio_handle.spawn(async move {
            let mut last_sample = 0.0;
            let mut last_bytes = 0;
            while !stop_ui_clone.load(std::sync::atomic::Ordering::SeqCst) {
                tokio::time::sleep(Duration::from_millis(100)).await;
                let elapsed = transfer_start.elapsed().as_secs_f64().max(0.01);

                let mut current_channels: Vec<ChannelStats> = Vec::with_capacity(channel_states_ui.len());
                for c in channel_states_ui.iter() {
                    let mut guard = c.lock();
                    let bytes_mb = guard.bytes_sent as f64 / (1024.0 * 1024.0);
                    guard.speed_mb_s = bytes_mb / elapsed;
                    guard.speed_gbps = (guard.speed_mb_s * 8.0) / 1000.0;
                    current_channels.push(guard.clone());
                }

                let total_sent: u64 = current_channels.iter().map(|c| c.bytes_sent).sum();
                if elapsed - last_sample >= 1.0 {
                    let rate = (total_sent - last_bytes) as f64 / (1048576.0 * (elapsed - last_sample));
                    transfer_log::record("send_sample", json!({"id":sample_id, "elapsed_s":elapsed,
                        "ack_bytes":total_sent, "interval_mib_s":rate}));
                    last_sample = elapsed;
                    last_bytes = total_sent;
                }
                let pct = if total_size > 0 {
                    (total_sent as f64 / total_size as f64).min(1.0)
                } else {
                    0.0
                };
                let total_speed: f64 = current_channels.iter().map(|c| c.speed_mb_s).sum();
                let remaining_bytes = total_size.saturating_sub(total_sent);
                let eta = if total_speed > 0.0 {
                    (remaining_bytes as f64 / (1024.0 * 1024.0)) / total_speed
                } else {
                    0.0
                };

                progress_cb_clone(TransferProgressSnapshot {
                    file_name: file_name_clone.clone(),
                    total_bytes: total_size,
                    bytes_transferred: total_sent,
                    progress_pct: pct,
                    speed_mb_s: total_speed,
                    speed_gbps: (total_speed * 8.0) / 1000.0,
                    eta_seconds: eta,
                    channels: current_channels,
                    status: "ACTIVE".to_string(),
                });
            }
        });

        let mut launch_order = channel_states.clone();
        let mut workers_per_link = 4;
        let mut supports_deflate = false;
        if let Some((progress, ip, port, _)) = channel_states.iter().find(|c| c.3 == "USB") {
            if ip != "127.0.0.1" && file_size >= 64 * 1024 {
                let bridge_probe = async {
                    if targets.len() != 1 || file_size < 64 * 1024 * 1024 { return None; }
                    if !adb::physical_phone_forward_is_ready().await { return None; }
                    self.peer_id_at("127.0.0.1", adb::BRIDGE_PORT).await
                };
                let budget = Duration::from_millis(500);
                let (info, bridge) = tokio::join!(tokio::time::timeout(budget, self.peer_info_at(ip, *port)),
                    tokio::time::timeout(budget, bridge_probe));
                let info = info.ok().flatten().unwrap_or_default();
                supports_deflate = info["chunk_encodings"].as_array()
                    .is_some_and(|encodings| encodings.iter().any(|v| v == "deflate"));
                if bridge.ok().flatten().is_some_and(|id| info["device_id"].as_str() == Some(id.as_str())) {
                    // Both endpoints reach the same phone over the cable. Keep one USB progress counter.
                    workers_per_link = 2;
                    launch_order.push((progress.clone(), "127.0.0.1".into(), adb::BRIDGE_PORT, "USB (ADB)".into()));
                }
            }
        }
        let dispatcher = Arc::new(Mutex::new(GuiWorkDispatcher::new(file_size, launch_order.len() > 1)));
        let stop_flag = self.state.active_sender_cancel_flag.clone();
        stop_flag.store(false, std::sync::atomic::Ordering::SeqCst);
        let mut handles = Vec::new();

        launch_order.sort_by_key(|c| !c.3.contains("USB"));
        for (state, ip, port, name) in &launch_order {
            let mut source = None;
            if !name.contains("USB") {
                if let Ok(dst) = ip.parse::<Ipv4Addr>() {
                    let cached = *self.verified_wifi_route.lock();
                    source = cached.filter(|(peer, local)| *peer == dst && route_source(dst) == Some(*local))
                        .map(|(_, local)| local);
                    if source.is_none() {
                        source = wifi::wifi_networks().await.iter().find(|net| net.on_link(dst)).map(|net| net.local);
                    }
                }
            }
            // The slower tether reaches line rate with two in-flight chunks while
            // the Direct workers continue drawing from the same file queue.
            let workers = if targets.len() > 1 && name == "USB" {
                2
            } else {
                workers_per_link
            };
            #[cfg(test)]
            let workers = std::env::var(if name.contains("USB") { "SHAREDASH_TEST_USB_WORKERS" } else { "SHAREDASH_TEST_WIFI_WORKERS" })
                .or_else(|_| std::env::var("SHAREDASH_TEST_WORKERS")).ok()
                .and_then(|v| v.parse::<usize>().ok()).filter(|v| (1..=8).contains(v)).unwrap_or(workers);
            transfer_log::record("send_link", json!({"id": transfer_id, "link": name, "peer": ip,
                "port": port, "source_ip": source, "setup_ms": start_time.elapsed().as_millis(), "workers": workers}));
            for _ in 0..workers {
                let h = self.tokio_handle.spawn(run_gui_chunk_worker(
                    ip.clone(),
                    *port,
                    source,
                    name.clone(),
                    (name == "USB" && ip != "127.0.0.1")
                        .then_some(TetherOptions { supports_deflate }),
                    contents.clone(),
                    file_name.clone(),
                    file_size,
                    transfer_id.clone(),
                    dispatcher.clone(),
                    state.clone(),
                    stop_flag.clone(),
                ));
                handles.push(h);
            }
        }

        let mut all_ok = true;
        for h in handles {
            if h.await.is_err() {
                all_ok = false;
            }
        }

        let was_cancelled = stop_flag.load(std::sync::atomic::Ordering::SeqCst) || dispatcher.lock().is_cancelled();
        stop_ui.store(true, std::sync::atomic::Ordering::SeqCst);
        let _ = ui_handle.await;

        if is_temp_zip {
            let _ = std::fs::remove_file(&target_file_path);
        }

        if was_cancelled {
            transfer_log::record("send_cancelled", json!({"id": transfer_id}));
            anyhow::bail!("Transfer was cancelled");
        }

        let acknowledged: u64 = channel_states.iter().map(|c| c.0.lock().bytes_sent).sum();
        let failure = dispatcher.lock().failure.clone();
        if !all_ok || failure.is_some() || acknowledged != file_size {
            let reason = failure.unwrap_or_else(|| format!("Acknowledged {acknowledged} of {file_size} bytes"));
            transfer_log::record("send_failed", json!({"id": transfer_id, "ack_bytes": acknowledged,
                "file_bytes": file_size, "reason": reason}));
            anyhow::bail!("{reason}");
        }

        let elapsed = start_time.elapsed().as_secs_f64().max(0.01);
        let speed_mb_s = file_size_mb / elapsed;
        let speed_gbps = (speed_mb_s * 8.0) / 1000.0;

        let final_channels: Vec<ChannelStats> =
            channel_states.iter().map(|c| c.0.lock().clone()).collect();

        let usb_ch = final_channels.iter().find(|c| c.name.contains("USB"));
        let wifi_ch = final_channels.iter().find(|c| !c.name.contains("USB"));

        let total_chunks = dispatcher.lock().chunks.len();
        let chunk_size_bytes = if total_chunks > 0 {
            (file_size as usize / total_chunks).max(1)
        } else {
            file_size as usize
        };

        let usb_speed_mb_s = usb_ch.map(|c| (c.bytes_sent as f64 / (1024.0 * 1024.0)) / elapsed);
        let wifi_speed_mb_s = wifi_ch.map(|c| (c.bytes_sent as f64 / (1024.0 * 1024.0)) / elapsed);
        transfer_log::record("send_complete", json!({"id": transfer_id, "bytes": acknowledged, "chunks": total_chunks,
            "elapsed_s": elapsed, "mib_s": speed_mb_s, "usb_bytes": usb_ch.map(|c| c.bytes_sent).unwrap_or(0),
            "wifi_bytes": wifi_ch.map(|c| c.bytes_sent).unwrap_or(0), "usb_mib_s": usb_speed_mb_s,
            "usb_body_bytes": usb_ch.map_or(0, |c| c.body_bytes_sent),
            "wifi_body_bytes": wifi_ch.map_or(0, |c| c.body_bytes_sent),
            "wifi_mib_s": wifi_speed_mb_s}));

        // Final completion notification
        progress_cb(TransferProgressSnapshot {
            file_name: file_name.clone(),
            total_bytes: total_size,
            bytes_transferred: total_size,
            progress_pct: 1.0,
            speed_mb_s,
            speed_gbps,
            eta_seconds: 0.0,
            channels: final_channels.clone(),
            status: "COMPLETED".to_string(),
        });

        Ok(crate::gui::widgets::TransferResultData {
            file_name,
            size_mb: file_size_mb,
            time_secs: elapsed,
            avg_speed_mb_s: speed_mb_s,
            avg_speed_gbps: speed_gbps,
            usb_speed_mb_s,
            usb_pct: usb_ch.map(|c| (c.bytes_sent as f64 / file_size.max(1) as f64) * 100.0),
            wifi_speed_mb_s,
            wifi_pct: wifi_ch.map(|c| (c.bytes_sent as f64 / file_size.max(1) as f64) * 100.0),
            chunk_size_bytes,
            total_chunks,
            integrity_ok: all_ok,
        })
    }
}

fn local_peer_ips(info: Option<&serde_json::Value>) -> Vec<Ipv4Addr> {
    info.and_then(|v| v["local_ips"].as_array()).into_iter().flatten()
        .filter_map(|v| v.as_str()?.parse().ok()).collect()
}

fn matches_wifi_profile(profile: &str, ssid: &str) -> bool {
    // Windows can append a numerical suffix to its network profile display name.
    profile == ssid || profile.strip_prefix(ssid).and_then(|s| s.strip_prefix(' '))
        .is_some_and(|suffix| !suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_digit()))
}

async fn wait_for_wifi_join<P, O, J>(
    ssid: &str, prepare: P, mut observe: impl FnMut() -> O, mut join: impl FnMut() -> J,
    mut status: impl FnMut(String),
) -> anyhow::Result<String>
where
    P: std::future::Future<Output = anyhow::Result<()>>,
    O: std::future::Future<Output = (bool, DirectProbe)>,
    J: std::future::Future<Output = anyhow::Result<()>>,
{
    use tokio::time::{sleep, timeout, Instant};
    let mut prepare = Some(prepare);
    let mut next_join = Instant::now();
    let mut associated = false;
    let mut last_error = None;
    let mut last_probe = DirectProbe::NoRoute;
    let result = timeout(Duration::from_secs(45), async {
        loop {
            let (joined, verified) = observe().await;
            if let DirectProbe::Verified(ip) = verified { return Ok(ip); }
            // Preserve the most informative response from this association.
            last_probe = if associated && joined { last_probe.clone().max(verified) } else { verified };
            if joined && !associated {
                status(format!("Joined {ssid}. Verifying the phone…"));
            }
            associated = joined;
            if !joined && Instant::now() >= next_join {
                if let Some(setup) = prepare.take() {
                    setup.await.map_err(|e| anyhow::anyhow!("Windows could not save the Wi-Fi profile. {e}"))?;
                    status(format!("Joining {ssid}…"));
                } else {
                    status(format!("Retrying the connection to {ssid}…"));
                }
                last_error = join().await.err();
                next_join = Instant::now() + Duration::from_secs(10);
            }
            sleep(Duration::from_secs(1)).await;
        }
    }).await;
    match result {
        Ok(result) => result,
        Err(_) if associated => anyhow::bail!("Joined {ssid}. {}", last_probe.explanation()),
        Err(_) => match last_error {
            Some(err) => anyhow::bail!("Windows could not join {ssid}. {err}"),
            None => anyhow::bail!("Windows could not join {ssid} within 45 seconds."),
        }
    }
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum DirectProbe {
    NoRoute,
    NoReply(String),
    UnrecognizedReply,
    UnconfirmedHost,
    DifferentPhone,
    Verified(String),
}

impl DirectProbe {
    fn explanation(&self) -> String {
        match self {
            Self::NoRoute => "Windows has no on-link address for the phone yet.".into(),
            Self::NoReply(ip) => format!("ShareDash did not respond at {ip} over Wi-Fi."),
            Self::UnrecognizedReply => "The Wi-Fi endpoint did not return ShareDash device information.".into(),
            Self::UnconfirmedHost => "The responding device could not be confirmed as the Wi-Fi Direct host.".into(),
            Self::DifferentPhone => "The responding phone differs from the one connected over USB.".into(),
            Self::Verified(_) => "Wi-Fi Direct is ready.".into(),
        }
    }
}

async fn probe_phone_at(client: &reqwest::Client, address: Ipv4Addr, port: u16,
    expected: Option<&str>, proved_route: bool) -> DirectProbe {
    let Ok(response) = client.get(format!("http://{address}:{port}/api/v1/info")).send().await else {
        return DirectProbe::NoReply(address.to_string());
    };
    if !response.status().is_success() { return DirectProbe::UnrecognizedReply; }
    let Ok(info) = response.json::<serde_json::Value>().await else { return DirectProbe::UnrecognizedReply };
    let Some(id) = info["device_id"].as_str().filter(|id| !id.is_empty()) else { return DirectProbe::UnrecognizedReply };
    if !info["os_name"].as_str().unwrap_or("").starts_with("Android") { return DirectProbe::UnrecognizedReply; }
    if expected.is_some_and(|wanted| wanted != id) { return DirectProbe::DifferentPhone; }
    if proved_route || info["direct_host_ip"].as_str().and_then(|ip| ip.parse().ok()) == Some(address) {
        DirectProbe::Verified(address.to_string())
    } else { DirectProbe::UnconfirmedHost }
}

#[cfg(test)]
mod direct_tests {
    use super::*;

    #[test]
    fn failing_link_leaves_its_chunk_for_the_other_link() {
        let mut queue = GuiWorkDispatcher::new(1024, true);
        let id = queue.pop_chunk("Wi-Fi").unwrap().chunk_id;
        queue.return_for_retry(id, "Wi-Fi", "disconnected".into());
        assert!(queue.pop_chunk("Wi-Fi").is_none());
        assert_eq!(queue.pop_chunk("USB").unwrap().chunk_id, id);
        queue.mark_completed(id);
        queue.return_for_retry(id, "Wi-Fi", "late response".into());
        assert!(queue.is_done());
        assert!(queue.failure.is_none());
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "requires a running Android receiver and an explicit test file"]
    async fn send_fixture_to_android() {
        let fixture = PathBuf::from(std::env::var("SHAREDASH_TEST_FILE").unwrap());
        let port = std::env::var("SHAREDASH_TEST_PHONE_PORT").unwrap().parse().unwrap();
        let ip = std::env::var("SHAREDASH_TEST_PHONE_IP").unwrap_or_else(|_| "127.0.0.1".into());
        let db = tempfile::tempdir().unwrap();
        let engine = GuiEngine::start_on(([127, 0, 0, 1], 0).into(), "ShareDash send test".into(), db.path().join("test.db"), false).await.unwrap();
        let mut targets = vec![(ip.clone(), port, "USB".into())];
        let wifi_only = std::env::var("SHAREDASH_TEST_WIFI_ONLY").as_deref() == Ok("1");
        let direct = wifi_only || std::env::var("SHAREDASH_TEST_JOIN_DIRECT").as_deref() == Ok("1");
        if direct {
            let info = engine.peer_info_at(&ip, port).await.expect("USB info");
            let id = info["device_id"].as_str().unwrap();
            let wifi::PhoneHotspot::Ready { ssid, password, gateway, .. } = wifi::request_phone_hotspot(&ip, port).await else {
                panic!("Phone did not supply a Direct network");
            };
            let address = engine.join_phone_wifi(&ssid, &password, id, &gateway, Some(&info), |s| println!("{s}")).await.unwrap();
            if wifi_only { targets.clear(); }
            targets.push((address, adb::PHONE_PORT, "Wi-Fi".into()));
        }
        let result = engine.execute_file_transfer(fixture, targets, |_| {}).await.unwrap();
        assert!(result.integrity_ok);
        println!("{} MiB, {:.2} s, USB {:.1}% / Wi-Fi {:.1}%", result.size_mb, result.time_secs,
            result.usb_pct.unwrap_or(0.0), result.wifi_pct.unwrap_or(0.0));
        if wifi_only {
            assert_eq!(result.usb_pct.unwrap_or(0.0), 0.0);
        } else {
            assert!(result.usb_pct.unwrap_or(0.0) > 0.0);
        }
        if direct { assert!(result.wifi_pct.unwrap_or(0.0) > 0.0); }
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "requires an Android sender and an explicit local interface"]
    async fn receive_fixture_from_android() {
        let addr = std::env::var("SHAREDASH_TEST_LISTEN").unwrap().parse().unwrap();
        let file = PathBuf::from(std::env::var("SHAREDASH_TEST_FILE").unwrap());
        let db = tempfile::tempdir().unwrap();
        let mut engine = GuiEngine::start_on(addr, "ShareDash receive test".into(), db.path().join("test.db"), false).await.unwrap();
        tokio::time::timeout(Duration::from_secs(150), async {
            loop {
                engine.receive_activity.changed().await.unwrap();
                let activity = engine.receive_activity.borrow();
                if let Some(done) = activity.files.iter().find(|f| file.file_name().is_some_and(|n| n == f.name.as_str())
                    && f.status == receive::ReceiveStatus::Completed) {
                    let wifi_only = std::env::var("SHAREDASH_TEST_WIFI_ONLY").as_deref() == Ok("1");
                    assert_eq!((done.usb, done.wifi), (!wifi_only, wifi_only));
                    assert_eq!(done.received_bytes, file.metadata().unwrap().len());
                    break;
                }
            }
        }).await.expect("Android sender did not complete");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn concurrent_chunks_and_lost_ack_write_one_complete_file() {
        let db = tempfile::tempdir().unwrap();
        let engine = GuiEngine::start_on(([127, 0, 0, 1], 0).into(), "receive test".into(), db.path().join("test.db"), false).await.unwrap();
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let url = format!("http://127.0.0.1:{}/api/v1/transfers/chunk", engine.state.server_port);
        let id = uuid::Uuid::new_v4().to_string();
        let name = format!("sharedash-retry-{id}.bin");
        let path = engine.state.receive_directory.lock().join(&name);
        let send = |index: u32, byte: u8| client.post(&url)
            .header("x-file-name", &name).header("x-transfer-id", &id)
            .header("x-file-size", 3).header("x-total-chunks", 3)
            .header("x-chunk-id", index).header("x-chunk-offset", index)
            .header("x-chunk-crc32", format!("{:08x}", crc32fast::hash(&[byte])))
            .body(vec![byte]).send();
        let (last, first, duplicate) = tokio::join!(send(2, 3), send(0, 1), send(2, 3));
        for result in [last, first, duplicate] { result.unwrap().error_for_status().unwrap(); }
        for index in [1, 0, 1, 2] {
            let ack = send(index, index as u8 + 1).await.unwrap().json::<serde_json::Value>().await.unwrap();
            assert_eq!(ack["completed_chunks"], 3);
        }
        let contents = std::fs::read(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        assert_eq!(contents, [1, 2, 3]);
    }

    #[tokio::test(start_paused = true)]
    async fn retries_an_accepted_join_until_the_phone_becomes_visible() {
        use std::cell::Cell;
        let joins = Cell::new(0);
        let start = tokio::time::Instant::now();
        let result = wait_for_wifi_join("DIRECT-SD-2070", async { Ok(()) }, || async {
            let joined = joins.get() >= 2;
            let verified = joined && start.elapsed() >= Duration::from_secs(25);
            (joined, if verified { DirectProbe::Verified("192.168.49.1".into()) } else { DirectProbe::NoRoute })
        }, || async { joins.set(joins.get() + 1); Ok(()) }, |_| {}).await;
        assert_eq!(result.unwrap(), "192.168.49.1");
        assert_eq!(joins.get(), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn a_joined_network_waits_for_phone_verification_without_reconnecting() {
        let result = wait_for_wifi_join("DIRECT-SD", async { panic!("already joined") },
            || async { (true, DirectProbe::NoReply("192.168.49.1".into())) }, || async { panic!("unexpected reconnect") }, |_| {}).await;
        assert!(result.unwrap_err().to_string().contains("did not respond at 192.168.49.1"));
    }

    #[tokio::test(start_paused = true)]
    async fn a_rejected_join_preserves_the_windows_error_at_timeout() {
        let result = wait_for_wifi_join("DIRECT-SD", async { Ok(()) }, || async { (false, DirectProbe::NoRoute) },
            || async { anyhow::bail!("network unavailable") }, |_| {}).await;
        assert!(result.unwrap_err().to_string().contains("network unavailable"));
    }

    #[test]
    fn matches_windows_numbered_profiles() {
        assert!(matches_wifi_profile("DIRECT-SD-2070 2", "DIRECT-SD-2070"));
        assert!(!matches_wifi_profile("DIRECT-SD-20701", "DIRECT-SD-2070"));
    }

    #[tokio::test]
    async fn verifies_legacy_phone_over_http_with_usb_offline_and_rejects_other_devices() {
        let addr = Ipv4Addr::LOCALHOST;
        let listener = tokio::net::TcpListener::bind((addr, 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let router = axum::Router::new().route("/api/v1/info", axum::routing::get(|| async {
            axum::Json(serde_json::json!({"os_name":"Android 15", "device_id":"usb-phone"}))
        }));
        let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let client = reqwest::Client::builder().no_proxy().local_address(std::net::IpAddr::V4(addr)).build().unwrap();
        assert_eq!(probe_phone_at(&client, addr, port, Some("usb-phone"), true).await, DirectProbe::Verified(addr.to_string()));
        assert_eq!(probe_phone_at(&client, addr, port, Some("other-phone"), true).await, DirectProbe::DifferentPhone);
        assert_eq!(probe_phone_at(&client, addr, port, Some("usb-phone"), false).await, DirectProbe::UnconfirmedHost);
        server.abort();
    }
}

async fn gui_pair_response(State(state): State<AppState>, Json(payload): Json<PairRespondRequest>) -> impl IntoResponse {
    if payload.step.as_deref() == Some("DISCONNECT") {
        let mut active = state.active_paired_peer.lock();
        if active.is_some() && active.as_deref() == payload.target_name.as_deref() {
            *active = None;
            drop(active);
            *state.pending_pair.lock() = None;
        }
        return Json(serde_json::json!({"success": true})).into_response();
    }
    respond_to_pair_request(State(state), Json(payload)).await.into_response()
}

async fn handle_wifi_connect(Json(payload): Json<WifiConnectPayload>) -> impl IntoResponse {
    let success = wifi::connect_to_phone_hotspot(&payload.ssid, &payload.password).await.unwrap_or(false);
    Json(serde_json::json!({ "success": success, "ssid": payload.ssid }))
}

async fn incoming_pair_request(
    State(state): State<AppState>,
    ConnectInfo(remote): ConnectInfo<SocketAddr>,
    Json(mut request): Json<IncomingPairRequest>,
) -> impl IntoResponse {
    if !remote.ip().is_loopback() {
        request.initiator_ip = remote.ip().to_string();
    } else if matches!(request.initiator_port, 0 | adb::PHONE_PORT)
        && state.server_port != adb::BRIDGE_PORT
    {
        // A request through ADB reverse arrives from localhost. Its reply uses ADB forward.
        request.initiator_ip = Ipv4Addr::LOCALHOST.to_string();
        request.initiator_port = adb::BRIDGE_PORT;
    }
    handle_incoming_pair_request(State(state), Json(request)).await
}

// ═══════════════════════════════════════════════════════════
//  CHUNK WORKER & DISPATCHER (replicated for GUI)
// ═══════════════════════════════════════════════════════════

#[derive(Clone, Debug)]
struct GuiChunkInfo {
    chunk_id: u32,
    offset: u64,
    length: u64,
}

struct GuiWorkDispatcher {
    unassigned: std::collections::VecDeque<u32>,
    in_flight: std::collections::HashMap<u32, (Instant, String)>,
    completed: std::collections::HashSet<u32>,
    retries: std::collections::HashMap<u32, u32>,
    chunks: Vec<GuiChunkInfo>,
    failure: Option<String>,
    multipath: bool,
    last_failed_link: HashMap<u32, String>,
    cancelled: bool,
}

impl GuiWorkDispatcher {
    fn new(total_bytes: u64, multipath: bool) -> Self {
        let mut chunks = Vec::new();
        let mut unassigned = std::collections::VecDeque::new();

        // Dynamic Chunk Sizing tuned for mobile buffer safety & line-rate USB/Wi-Fi:
        // Capped at 4 MB to prevent bufferbloat and socket stall on half-duplex USB 2.0 links.
        let base_chunk_size: u64 = if total_bytes < 10 * 1024 * 1024 {
            1024 * 1024 // 1 MB for < 10 MB
        } else if total_bytes < 50 * 1024 * 1024 {
            2 * 1024 * 1024 // 2 MB for 10 - 50 MB
        } else {
            4 * 1024 * 1024 // 4 MB for >= 50 MB
        };
        #[cfg(test)]
        let base_chunk_size = std::env::var("SHAREDASH_TEST_CHUNK_MIB").ok()
            .and_then(|s| s.parse::<u64>().ok()).filter(|v| matches!(v, 1 | 2 | 4 | 8))
            .map_or(base_chunk_size, |v| v * 1024 * 1024);

        let mut current_offset: u64 = 0;
        let mut chunk_id: u32 = 0;

        if total_bytes == 0 {
            chunks.push(GuiChunkInfo {
                chunk_id: 0,
                offset: 0,
                length: 0,
            });
            unassigned.push_back(0);
        } else {
            while current_offset < total_bytes {
                let remaining = total_bytes - current_offset;
                let chunk_size = if remaining <= 8 * 1024 * 1024 && base_chunk_size > 2 * 1024 * 1024 {
                    2 * 1024 * 1024
                } else if remaining <= 2 * 1024 * 1024 {
                    1024 * 1024
                } else {
                    base_chunk_size
                };

                let length = remaining.min(chunk_size);
                chunks.push(GuiChunkInfo {
                    chunk_id,
                    offset: current_offset,
                    length,
                });
                unassigned.push_back(chunk_id);
                current_offset += length;
                chunk_id += 1;
            }
        }

        Self {
            unassigned,
            in_flight: std::collections::HashMap::new(),
            completed: std::collections::HashSet::new(),
            retries: std::collections::HashMap::new(),
            chunks,
            failure: None,
            multipath,
            last_failed_link: HashMap::new(),
            cancelled: false,
        }
    }

    fn pop_chunk(&mut self, transport_name: &str) -> Option<GuiChunkInfo> {
        if self.cancelled || self.failure.is_some() {
            return None;
        }

        let next = self.unassigned.iter().position(|cid|
            self.last_failed_link.get(cid).is_none_or(|failed| failed != transport_name));
        if let Some(cid) = next.and_then(|index| self.unassigned.remove(index)) {
            self.in_flight
                .insert(cid, (Instant::now(), transport_name.to_string()));
            return self.chunks.get(cid as usize).cloned();
        }

        let now = Instant::now();
        let mut candidate_cid = None;
        for (cid, (dispatched_at, owner)) in &self.in_flight {
            if owner != transport_name && now.duration_since(*dispatched_at).as_secs_f64() > 2.5 {
                candidate_cid = Some(*cid);
                break;
            }
        }

        if let Some(cid) = candidate_cid {
            self.in_flight
                .insert(cid, (Instant::now(), transport_name.to_string()));
            return self.chunks.get(cid as usize).cloned();
        }

        None
    }

    fn mark_completed(&mut self, chunk_id: u32) -> bool {
        self.in_flight.remove(&chunk_id);
        self.last_failed_link.remove(&chunk_id);
        self.completed.insert(chunk_id)
    }

    fn mark_cancelled(&mut self) {
        self.cancelled = true;
        self.unassigned.clear();
        self.in_flight.clear();
    }

    fn is_cancelled(&self) -> bool {
        self.cancelled
    }

    fn return_for_retry(&mut self, chunk_id: u32, link: &str, reason: String) {
        if self.in_flight.get(&chunk_id).is_none_or(|(_, owner)| owner != link) {
            return;
        }
        self.in_flight.remove(&chunk_id);
        if self.cancelled || self.failure.is_some() {
            return;
        }
        if !self.completed.contains(&chunk_id) {
            let count = self.retries.entry(chunk_id).or_insert(0);
            *count += 1;
            if *count <= 5 {
                if self.multipath { self.last_failed_link.insert(chunk_id, link.to_owned()); }
                self.unassigned.push_back(chunk_id);
            } else {
                tracing::error!("Chunk #{} exceeded maximum retries (5)!", chunk_id);
                self.failure = Some(format!("{link} chunk {chunk_id}: {reason}"));
            }
        }
    }

    fn is_done(&self) -> bool {
        self.cancelled || self.failure.is_some() || self.completed.len() >= self.chunks.len()
    }
}

fn route_source(peer: Ipv4Addr) -> Option<Ipv4Addr> {
    let socket = std::net::UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect((peer, 54321)).ok()?;
    match socket.local_addr().ok()?.ip() {
        std::net::IpAddr::V4(local) => Some(local),
        _ => None,
    }
}

#[derive(Clone)]
enum GuiFileSource {
    Mapped(bytes::Bytes),
    Shared(Arc<std::fs::File>),
}

impl GuiFileSource {
    fn open(path: &Path, size: u64) -> std::io::Result<Self> {
        if size == 0 { return Ok(Self::Mapped(bytes::Bytes::new())); }
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            // Keep writers out for the lifetime of every HTTP body referencing the map.
            struct ReadOnlyMap {
                mapping: memmap2::Mmap,
                _file: std::fs::File,
            }
            impl AsRef<[u8]> for ReadOnlyMap {
                fn as_ref(&self) -> &[u8] { &self.mapping }
            }
            const SHARE_READ_AND_DELETE: u32 = 1 | 4;
            if let Ok(file) = std::fs::OpenOptions::new().read(true).share_mode(SHARE_READ_AND_DELETE).open(path) {
                if let Ok(mapping) = unsafe { memmap2::Mmap::map(&file) } {
                    return Ok(Self::Mapped(bytes::Bytes::from_owner(ReadOnlyMap { mapping, _file: file })));
                }
                return Ok(Self::Shared(Arc::new(file)));
            }
        }
        Ok(Self::Shared(Arc::new(std::fs::File::open(path)?)))
    }

    fn chunk(&self, offset: u64, length: usize) -> std::io::Result<bytes::Bytes> {
        use std::io::{Error, ErrorKind};
        let file = match self {
            Self::Mapped(data) => {
                let start = usize::try_from(offset).map_err(|_| Error::from(ErrorKind::InvalidInput))?;
                let end = start.checked_add(length).filter(|end| *end <= data.len())
                    .ok_or_else(|| Error::from(ErrorKind::UnexpectedEof))?;
                return Ok(data.slice(start..end));
            }
            Self::Shared(file) => file,
        };
        let mut data = vec![0; length];
        let mut read = 0;
        while read < length {
            #[cfg(windows)]
            let count = std::os::windows::fs::FileExt::seek_read(&**file, &mut data[read..], offset + read as u64)?;
            #[cfg(unix)]
            let count = std::os::unix::fs::FileExt::read_at(&**file, &mut data[read..], offset + read as u64)?;
            if count == 0 { return Err(Error::from(ErrorKind::UnexpectedEof)); }
            read += count;
        }
        Ok(bytes::Bytes::from(data))
    }
}

#[derive(Clone, Copy)]
struct TetherOptions {
    supports_deflate: bool,
}

async fn run_gui_chunk_worker(
    ip: String,
    port: u16,
    source: Option<Ipv4Addr>,
    transport_name: String,
    tether_options: Option<TetherOptions>,
    contents: GuiFileSource,
    file_name: String,
    file_size: u64,
    transfer_id: String,
    dispatcher: Arc<Mutex<GuiWorkDispatcher>>,
    progress: Arc<Mutex<ChannelStats>>,
    stop_flag: Arc<std::sync::atomic::AtomicBool>,
) {
    let client = reqwest::Client::builder()
        .no_proxy()
        .local_address(source.map(std::net::IpAddr::V4))
        .tcp_nodelay(true)
        .http1_only()
        .pool_idle_timeout(Some(Duration::from_secs(60)))
        .pool_max_idle_per_host(32)
        .timeout(Duration::from_secs(60))
        .build()
        .unwrap_or_default();

    let url_chunk = format!("http://{}:{}/api/v1/transfers/chunk", ip, port);
    let total_chunks = dispatcher.lock().chunks.len() as u32;
    // Learn each Wi-Fi connection's service time. Give a recovering connection
    // the full timeout again so a slow peer can still finish.
    let mut wifi_chunk_time: Option<Duration> = None;
    #[cfg(windows)]
    let tether = ip.parse::<Ipv4Addr>().ok()
        .filter(|_| tether_options.is_some())
        .map(|ip| super::tether::TetherClient::new(std::net::SocketAddrV4::new(ip, port)));

    while !stop_flag.load(std::sync::atomic::Ordering::SeqCst) {
        if dispatcher.lock().is_done() {
            break;
        }

        let chunk = {
            let mut guard = dispatcher.lock();
            guard.pop_chunk(&transport_name)
        };

        let chunk = match chunk {
            Some(c) => c,
            None => {
                tokio::time::sleep(Duration::from_millis(10)).await;
                continue;
            }
        };

        if stop_flag.load(std::sync::atomic::Ordering::SeqCst) || dispatcher.lock().is_cancelled() {
            break;
        }

        let chunk_body = match contents.chunk(chunk.offset, chunk.length as usize) {
            Ok(bytes) => bytes,
            Err(e) => {
                dispatcher.lock().return_for_retry(chunk.chunk_id, &transport_name, e.to_string());
                continue;
            }
        };

        let chunk_crc = {
            let mut hasher = crc32fast::Hasher::new();
            hasher.update(&chunk_body);
            format!("{:08x}", hasher.finalize())
        };

        let compressed = tether_options.filter(|s| s.supports_deflate)
            .and_then(|_| super::chunk_encoding::deflate_if_useful(&chunk_body));
        let wire_bytes = compressed.as_ref().map_or(chunk_body.len(), |body| body.len());
        let is_usb = transport_name.contains("USB");
        let req = client
            .post(&url_chunk)
            .header("x-transfer-id", &transfer_id)
            .header("x-file-name", &file_name)
            .header("x-file-size", file_size.to_string())
            .header("x-chunk-id", chunk.chunk_id.to_string())
            .header("x-chunk-offset", chunk.offset.to_string())
            .header("x-chunk-length", chunk.length.to_string())
            .header("x-chunk-crc32", &chunk_crc)
            .header("x-total-chunks", total_chunks.to_string())
            .header("x-transport", &transport_name)
            .header("x-transport-kind", if is_usb { "USB" } else { "WIFI" })
            .header("Content-Type", "application/octet-stream")
            .header("Connection", "keep-alive");
        let req = match compressed {
            Some(body) => req.header("Content-Encoding", "deflate").body(body),
            None => req.body(chunk_body),
        };
        let req = if let Some(typical) = wifi_chunk_time {
            req.timeout((typical * 8).clamp(Duration::from_secs(4), Duration::from_secs(60)))
        } else { req };

        let sent_at = Instant::now();
        let response = async {
            #[cfg(windows)]
            if let Some(tether) = &tether { return tether.send(req).await; }
            Ok::<_, anyhow::Error>(req.send().await?)
        }.await;
        match response {
            Ok(mut resp) if resp.status().is_success() => {
                // Consume the acknowledgement so the next chunk can reuse this connection.
                while let Ok(Some(_)) = resp.chunk().await {}
                if !is_usb && chunk.length >= 1024 * 1024 {
                    let elapsed = sent_at.elapsed().min(Duration::from_secs(60));
                    wifi_chunk_time = Some(wifi_chunk_time.map_or(elapsed, |prior| (3 * prior + elapsed) / 4));
                }
                let is_new = dispatcher.lock().mark_completed(chunk.chunk_id);
                if is_new {
                    let mut p = progress.lock();
                    p.bytes_sent += chunk.length;
                    p.body_bytes_sent += wire_bytes as u64;
                    p.chunks_sent += 1;
                    transfer_log::record("send_chunk", json!({"id": transfer_id, "link": transport_name,
                        "chunk": chunk.chunk_id, "bytes": chunk.length, "wire_body_bytes":wire_bytes,
                        "ack_ms": sent_at.elapsed().as_millis()}));
                }
            }
            Ok(resp)
                if resp.status() == reqwest::StatusCode::GONE
                    || resp.status() == reqwest::StatusCode::CONFLICT =>
            {
                tracing::info!("Remote peer cancelled transfer. Aborting.");
                stop_flag.store(true, std::sync::atomic::Ordering::SeqCst);
                dispatcher.lock().mark_cancelled();
                break;
            }
            Ok(resp) => {
                let status = resp.status();
                let code = resp.json::<serde_json::Value>().await.ok()
                    .and_then(|v| v["error"].as_str().map(|s| s.chars().take(140).collect::<String>()));
                let reason = format!("HTTP {status} {}", code.as_deref().unwrap_or("")).trim_end().to_owned();
                transfer_log::record("send_retry", json!({"id": transfer_id, "link": transport_name,
                    "chunk": chunk.chunk_id, "reason": reason, "elapsed_ms": sent_at.elapsed().as_millis()}));
                dispatcher.lock().return_for_retry(chunk.chunk_id, &transport_name, reason);
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            Err(error) => {
                wifi_chunk_time = None;
                let reason = format!("{error:#}");
                transfer_log::record("send_retry", json!({"id": transfer_id, "link": transport_name,
                    "chunk": chunk.chunk_id, "reason": reason, "elapsed_ms": sent_at.elapsed().as_millis()}));
                dispatcher.lock().return_for_retry(chunk.chunk_id, &transport_name, reason);
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
    }
}

pub fn get_directory_size(path: &Path) -> u64 {
    let mut total = 0;
    if let Ok(entries) = std::fs::read_dir(path) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                total += get_directory_size(&p);
            } else if let Ok(meta) = p.metadata() {
                total += meta.len();
            }
        }
    }
    total
}

fn package_directory_to_zip(dir_path: &Path) -> anyhow::Result<(PathBuf, u64)> {
    use std::io::{Read, Write};
    let dir_name = dir_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("folder");
    let temp_dir = std::env::temp_dir().join("sharedash_archives");
    let _ = std::fs::create_dir_all(&temp_dir);
    let zip_path = temp_dir.join(format!("{}.zip", dir_name));

    let file = std::fs::File::create(&zip_path)?;
    let mut zip = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Stored)
        .unix_permissions(0o755);

    fn walk_dir_entries(root: &Path, current: &Path, list: &mut Vec<(PathBuf, String)>) -> std::io::Result<()> {
        for entry in std::fs::read_dir(current)? {
            let entry = entry?;
            let path = entry.path();
            if path.is_dir() {
                walk_dir_entries(root, &path, list)?;
            } else if path.is_file() {
                let rel = path.strip_prefix(root).unwrap_or(&path).to_string_lossy().replace('\\', "/");
                list.push((path, rel));
            }
        }
        Ok(())
    }

    let mut files = Vec::new();
    walk_dir_entries(dir_path, dir_path, &mut files)?;

    let mut buffer = vec![0u8; 1024 * 1024];
    for (src_path, rel_name) in files {
        zip.start_file(rel_name, options)?;
        let mut f = std::fs::File::open(&src_path)?;
        loop {
            let n = f.read(&mut buffer)?;
            if n == 0 {
                break;
            }
            zip.write_all(&buffer[..n])?;
        }
    }
    zip.finish()?;
    let size = std::fs::metadata(&zip_path)?.len();
    Ok((zip_path, size))
}
