//! Phone Wi-Fi setup and verification for the Windows GUI.
use anyhow::Result;

/// Check physical WLAN adapters, including enabled adapters awaiting association.
pub(super) async fn check_pc_wifi_adapter_enabled() -> bool {
    #[cfg(windows)]
    {
        let script = r#"
            $ErrorActionPreference = 'Stop'
            $wifi = @(Get-NetAdapter -Physical | Where-Object { [int]$_.NdisPhysicalMedium -in 1, 9 })
            if ($wifi.Count) { [bool]($wifi | Where-Object AdminStatus -eq 'Up') }
        "#;
        if let Ok(out) = tokio::process::Command::new("powershell")
            .args(["-NoProfile", "-Command", script])
            .output()
            .await
        {
            match String::from_utf8_lossy(&out.stdout).trim() {
                "True" => return true,
                "False" => return false,
                _ => {}
            }
        }
    }
    crate::hotspot::check_pc_wifi_adapter_enabled().await
}

#[cfg(target_os = "windows")]
fn phone_profile_xml(ssid: &str, password: &str, auth_type: &str) -> String {
    let hex_ssid = hex::encode_upper(ssid.as_bytes());
    let escape = |s: &str| {
        s.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    };
    let ssid = escape(ssid);
    let password = escape(password);
    let is_wpa3 = auth_type.contains("WPA3");

    let security_section = if password.is_empty() {
        r#"<security>
            <authEncryption>
                <authentication>open</authentication>
                <encryption>none</encryption>
                <useOneX>false</useOneX>
            </authEncryption>
        </security>"#
            .to_string()
    } else if is_wpa3 {
        format!(
            r#"<security>
            <authEncryption>
                <authentication>WPA3SAE</authentication>
                <encryption>AES</encryption>
                <useOneX>false</useOneX>
                <transitionMode xmlns="http://www.microsoft.com/networking/WLAN/profile/v4">true</transitionMode>
            </authEncryption>
            <sharedKey>
                <keyType>passPhrase</keyType>
                <protected>false</protected>
                <keyMaterial>{password}</keyMaterial>
            </sharedKey>
        </security>"#,
            password = password
        )
    } else {
        format!(
            r#"<security>
            <authEncryption>
                <authentication>WPA2PSK</authentication>
                <encryption>AES</encryption>
                <useOneX>false</useOneX>
            </authEncryption>
            <sharedKey>
                <keyType>passPhrase</keyType>
                <protected>false</protected>
                <keyMaterial>{password}</keyMaterial>
            </sharedKey>
        </security>"#,
            password = password
        )
    };

    format!(
        r#"<?xml version="1.0"?>
<WLANProfile xmlns="http://www.microsoft.com/networking/WLAN/profile/v1">
    <name>{ssid}</name>
    <SSIDConfig>
        <SSID>
            <hex>{hex_ssid}</hex>
            <name>{ssid}</name>
        </SSID>
        <nonBroadcast>false</nonBroadcast>
    </SSIDConfig>
    <connectionType>ESS</connectionType>
    <connectionMode>manual</connectionMode>
    <MSM>
        {security}
    </MSM>
</WLANProfile>"#,
        ssid = ssid,
        hex_ssid = hex_ssid,
        security = security_section
    )
}

#[cfg(windows)]
async fn run_wlan_command(args: &[&str]) -> Result<()> {
    let output = tokio::process::Command::new("netsh")
        .arg("wlan")
        .args(args)
        .kill_on_drop(true)
        .output()
        .await?;
    if !output.status.success() {
        let message = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        anyhow::bail!(
            "{}",
            message
                .lines()
                .chain(stderr.lines())
                .map(str::trim)
                .find(|line| !line.is_empty())
                .unwrap_or("Windows rejected the Wi-Fi request.")
        );
    }
    Ok(())
}

#[cfg(windows)]
async fn install_wifi_profile(ssid: &str, password: &str, auth: &str) -> Result<()> {
    use std::io::Write;
    let mut file = tempfile::Builder::new().suffix(".xml").tempfile()?;
    file.write_all(phone_profile_xml(ssid, password, auth).as_bytes())?;
    let path = file.into_temp_path();
    run_wlan_command(&[
        "add",
        "profile",
        &format!("filename={}", path.display()),
        "user=current",
    ])
    .await
}

pub(super) async fn request_wifi_join(ssid: &str) -> Result<()> {
    #[cfg(windows)]
    {
        run_wlan_command(&["connect", &format!("name={ssid}"), &format!("ssid={ssid}")]).await
    }
    #[cfg(not(windows))]
    {
        let _ = ssid;
        anyhow::bail!("Automatic Wi-Fi setup requires Windows.")
    }
}

#[derive(Clone, Debug, serde::Deserialize)]
pub struct WifiNetwork {
    pub name: String,
    pub local: std::net::Ipv4Addr,
    mask: std::net::Ipv4Addr,
    gateway: Option<std::net::Ipv4Addr>,
    dhcp_server: Option<std::net::Ipv4Addr>,
}

impl WifiNetwork {
    pub fn on_link(&self, address: std::net::Ipv4Addr) -> bool {
        let mask = u32::from(self.mask);
        mask != 0
            && address != self.local
            && !address.is_loopback()
            && (u32::from(address) & mask) == (u32::from(self.local) & mask)
    }

    pub fn gateway(&self) -> Option<std::net::Ipv4Addr> {
        self.gateway.filter(|ip| self.on_link(*ip))
    }

    pub fn dhcp_server(&self) -> Option<std::net::Ipv4Addr> {
        self.dhcp_server.filter(|ip| self.on_link(*ip))
    }
}

/// Network profiles and adapter IP configuration are available even when Windows
/// location privacy blocks WlanQueryInterface (including netsh wlan show interfaces).
pub(super) async fn wifi_networks() -> Vec<WifiNetwork> {
    #[cfg(windows)]
    {
        let script = r#"
            [Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
            $profiles = @(Get-NetConnectionProfile -ErrorAction SilentlyContinue)
            $rows = foreach ($nic in [Net.NetworkInformation.NetworkInterface]::GetAllNetworkInterfaces()) {
                if ($nic.NetworkInterfaceType -ne 'Wireless80211' -or $nic.OperationalStatus -ne 'Up') { continue }
                $cfg = $nic.GetIPProperties()
                $idx = $cfg.GetIPv4Properties().Index
                $profile = $profiles | Where-Object InterfaceIndex -eq $idx | Select-Object -First 1
                $gw = $cfg.GatewayAddresses | Where-Object { $_.Address.AddressFamily -eq 'InterNetwork' } | Select-Object -First 1
                $dhcp = $cfg.DhcpServerAddresses | Where-Object AddressFamily -eq 'InterNetwork' | Select-Object -First 1
                foreach ($addr in $cfg.UnicastAddresses) {
                    if ($addr.Address.AddressFamily -eq 'InterNetwork') {
                        [pscustomobject]@{ name = [string]$profile.Name; local = $addr.Address.ToString(); mask = $addr.IPv4Mask.ToString(); gateway = if ($gw) { $gw.Address.ToString() } else { $null }; dhcp_server = if ($dhcp) { $dhcp.ToString() } else { $null } }
                    }
                }
            }
            ConvertTo-Json -Compress -InputObject @($rows)
        "#;
        if let Ok(out) = tokio::process::Command::new("powershell")
            .args(["-NoProfile", "-Command", script])
            .output()
            .await
        {
            return serde_json::from_slice(&out.stdout).unwrap_or_default();
        }
    }
    Vec::new()
}

pub(super) async fn connected_wifi_ssids() -> Vec<String> {
    wifi_networks()
        .await
        .into_iter()
        .map(|net| net.name)
        .collect()
}

/// Install the profile once. A successful join request still needs association and verification.
pub(super) async fn prepare_phone_wifi_profile(ssid: &str, password: &str) -> Result<()> {
    #[cfg(windows)]
    {
        let auth = if ssid.starts_with("DIRECT-") {
            "WPA2PSK"
        } else {
            "WPA3SAE"
        };
        match install_wifi_profile(ssid, password, auth).await {
            Err(_) if auth == "WPA3SAE" && !password.is_empty() => {
                install_wifi_profile(ssid, password, "WPA2PSK").await
            }
            result => result,
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (ssid, password);
        anyhow::bail!("Automatic Wi-Fi setup requires Windows.")
    }
}

pub(super) async fn connect_to_phone_hotspot(ssid: &str, password: &str) -> Result<bool> {
    if !check_pc_wifi_adapter_enabled().await {
        crate::hotspot::ensure_pc_wifi_adapter_enabled().await;
    }
    prepare_phone_wifi_profile(ssid, password).await?;
    match request_wifi_join(ssid).await {
        #[cfg(windows)]
        Err(_) if !ssid.starts_with("DIRECT-") && !password.is_empty() => {
            install_wifi_profile(ssid, password, "WPA2PSK").await?;
            request_wifi_join(ssid).await?;
        }
        result => result?,
    }
    Ok(true)
}

pub(super) enum PhoneHotspot {
    Ready {
        ssid: String,
        password: String,
        gateway: String,
        device_id: Option<String>,
    },
    UsbOnly,
    Unknown,
    Unavailable,
}

pub(super) async fn request_phone_hotspot(ip: &str, port: u16) -> PhoneHotspot {
    let request = async {
        let client = reqwest::Client::builder()
            .no_proxy()
            .connect_timeout(std::time::Duration::from_secs(4))
            .timeout(std::time::Duration::from_secs(96))
            .build()?;
        let url = format!("http://{}:{}/api/v1/hotspot/start", ip, port);
        client
            .post(url)
            .send()
            .await?
            .error_for_status()?
            .json::<serde_json::Value>()
            .await
    }
    .await;
    let Ok(reply) = request else {
        return PhoneHotspot::Unknown;
    };
    classify_phone_hotspot(&reply)
}

fn classify_phone_hotspot(reply: &serde_json::Value) -> PhoneHotspot {
    if reply["timed_out"] == true {
        return PhoneHotspot::Unknown;
    }
    if reply["status"] == "usb_only" {
        return PhoneHotspot::UsbOnly;
    }
    match (reply["ssid"].as_str(), reply["password"].as_str()) {
        (Some(ssid), Some(pass)) if !ssid.is_empty() && reply["success"] != false => {
            PhoneHotspot::Ready {
                ssid: ssid.into(),
                password: pass.into(),
                gateway: reply["gateway"].as_str().unwrap_or("192.168.49.1").into(),
                device_id: reply["device_id"]
                    .as_str()
                    .filter(|id| !id.is_empty())
                    .map(str::to_owned),
            }
        }
        _ if reply["status"] == "failed" => PhoneHotspot::Unavailable,
        _ => PhoneHotspot::Unknown,
    }
}

#[cfg(test)]
mod phone_hotspot_tests {
    use super::*;
    use serde_json::json;

    #[tokio::test]
    async fn android_timeout_keeps_legacy_usb_behavior_and_offers_gui_retry() {
        let api = axum::Router::new().route("/api/v1/hotspot/start", axum::routing::post(|| async {
            axum::Json(json!({"success":false, "status":"usb_only", "timed_out":true, "ssid":"", "password":""}))
        }));
        let socket = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let port = socket.local_addr().unwrap().port();
        let server = tokio::spawn(async move { axum::serve(socket, api).await.unwrap() });
        let (cli, gui) = tokio::join!(
            crate::hotspot::request_phone_hotspot("127.0.0.1", port),
            request_phone_hotspot("127.0.0.1", port)
        );
        server.abort();
        assert!(matches!(cli, crate::hotspot::PhoneHotspot::UsbOnly));
        assert!(matches!(gui, PhoneHotspot::Unknown));
    }

    #[test]
    fn only_explicit_host_failure_allows_pc_fallback() {
        assert!(matches!(
            classify_phone_hotspot(&json!({"status":"failed"})),
            PhoneHotspot::Unavailable
        ));
        assert!(matches!(
            classify_phone_hotspot(&json!({"success":false})),
            PhoneHotspot::Unknown
        ));
        assert!(matches!(
            classify_phone_hotspot(&json!({"status":"usb_only"})),
            PhoneHotspot::UsbOnly
        ));
        assert!(matches!(
            classify_phone_hotspot(&json!({"status":"usb_only","timed_out":true})),
            PhoneHotspot::Unknown
        ));
        assert!(matches!(
            classify_phone_hotspot(
                &json!({"ssid":"DIRECT-SD","password":"example","success":true})
            ),
            PhoneHotspot::Ready {
                device_id: None,
                ..
            }
        ));
        assert!(
            matches!(classify_phone_hotspot(&json!({"ssid":"DIRECT-SD","password":"example","device_id":"phone-A"})),
            PhoneHotspot::Ready { device_id: Some(id), .. } if id == "phone-A")
        );
    }

    #[test]
    fn direct_network_without_default_route_keeps_its_on_link_dhcp_server() {
        let net: WifiNetwork = serde_json::from_value(json!({
            "name":"DIRECT-SD-5956 2","local":"192.168.49.17","mask":"255.255.255.0",
            "gateway":null,"dhcp_server":"192.168.49.1"
        }))
        .unwrap();
        assert_eq!(net.gateway(), None);
        assert_eq!(
            net.dhcp_server(),
            Some(std::net::Ipv4Addr::new(192, 168, 49, 1))
        );
        assert!(!net.on_link(std::net::Ipv4Addr::new(10, 167, 85, 62)));
    }
}
