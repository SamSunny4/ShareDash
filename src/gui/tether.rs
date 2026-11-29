use std::io;
use std::net::SocketAddrV4;
use std::os::windows::io::AsRawSocket;
use std::time::Duration;

use axum::http::Uri;
use http_body_util::{BodyExt, Limited};
use hyper_util::client::legacy::Client;
use hyper_util::rt::{TokioExecutor, TokioIo};
use tokio::net::{TcpSocket, TcpStream};
use tower::util::BoxCloneSyncService;
use windows_sys::Win32::Networking::WinSock::{
    getsockopt, setsockopt, IPPROTO_IP, IP_MTU, IP_USER_MTU,
};

type Connector = BoxCloneSyncService<Uri, TokioIo<TcpStream>, io::Error>;

pub(super) struct TetherClient(Client<Connector, reqwest::Body>);

impl TetherClient {
    pub fn new(peer: SocketAddrV4) -> Self {
        let connector = tower::service_fn(move |_: Uri| async move {
            let socket = TcpSocket::new_v4()?;
            let stream = socket.connect(peer.into()).await?;
            stream.set_nodelay(true)?;
            tune_standard_tether(&stream);
            Ok::<_, io::Error>(TokioIo::new(stream))
        });
        let client =
            Client::builder(TokioExecutor::new()).build(BoxCloneSyncService::new(connector));
        Self(client)
    }

    pub async fn send(
        &self,
        request: reqwest::RequestBuilder,
    ) -> anyhow::Result<reqwest::Response> {
        tokio::time::timeout(Duration::from_secs(60), async {
            let response = self.0.request(request.build()?.try_into()?).await?;
            let (parts, body) = response.into_parts();
            let ack = Limited::new(body, 64 * 1024)
                .collect()
                .await
                .map_err(|e| anyhow::anyhow!("Could not read USB chunk acknowledgement: {e}"))?;
            Ok(axum::http::Response::from_parts(parts, ack.to_bytes()).into())
        })
        .await?
    }
}

fn tune_standard_tether(stream: &TcpStream) {
    let socket = stream.as_raw_socket() as _;
    let mut path_mtu = 0_u32;
    let mut len = size_of::<u32>() as i32;
    // SAFETY: the stream owns the connected socket and both output values live through the call.
    let status = unsafe {
        getsockopt(
            socket,
            IPPROTO_IP,
            IP_MTU,
            (&mut path_mtu as *mut u32).cast(),
            &mut len,
        )
    };
    if status != 0 || path_mtu != 1500 {
        return;
    }
    // Measured on conventional 1500-byte USB tethering. Leave jumbo and smaller paths alone.
    let mtu = 1468_u32;
    // SAFETY: mtu remains valid for the duration of the call.
    let result = unsafe {
        setsockopt(
            socket,
            IPPROTO_IP,
            IP_USER_MTU,
            (&mtu as *const u32).cast(),
            len,
        )
    };
    if result != 0 {
        tracing::debug!(
            "Tether socket MTU unavailable: {}",
            io::Error::last_os_error()
        );
    }
}
