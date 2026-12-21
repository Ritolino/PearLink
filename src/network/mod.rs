pub mod rendezvous;

use crate::diagnostics::DiagnosticLog;
use crate::signaling::{
    compute_sas, decode_code, encode_code, now_unix_secs, CodeKind, SignalingCode, SignalingError,
};
use crate::transfer::{TransferControl, TransferError, TransportLink, MAX_FRAME_LEN};
use quinn::crypto::rustls::QuicClientConfig;
use quinn::{
    ClientConfig, Endpoint, EndpointConfig, RecvStream, SendStream, ServerConfig, TokioRuntime,
    TransportConfig, VarInt,
};
use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer, ServerName, UnixTime};
use sha2::{Digest, Sha256};
use std::future::Future;
use std::net::{IpAddr, SocketAddr, ToSocketAddrs, UdpSocket as StdUdpSocket};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use thiserror::Error;

const PUNCH_PING: &[u8] = b"PEARLINK_QPUNCH";
const PUNCH_PONG: &[u8] = b"PEARLINK_QPONG";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionKind {
    LocalNetwork,
    DirectInternet,
}

impl ConnectionKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::LocalNetwork => "LAN (same network)",
            Self::DirectInternet => "Direct Internet",
        }
    }
}

#[derive(Debug, Error)]
pub enum NetworkError {
    #[error("Network error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Invalid code: {0}")]
    Signaling(#[from] SignalingError),
    #[error("Unable to establish a direct connection on this network. Try another network or check your firewall settings.")]
    DirectConnectFailed,
    #[error("Encrypted QUIC handshake failed.")]
    HandshakeFailed,
    #[error("Internal TLS setup error.")]
    TlsSetup,
    #[error("{0}")]
    Rendezvous(String),
}

pub fn init_crypto() {
    let _ = rustls::crypto::ring::default_provider().install_default();
}

pub struct QuinnLink {
    endpoint: Endpoint,
    conn: quinn::Connection,
    send: SendStream,
    recv: RecvStream,
    pub sas_code: String,
    pub peer_nickname: String,
    pub connection_kind: ConnectionKind,
    pub rendezvous_receipt: Option<String>,
}

impl QuinnLink {
    pub fn conn_handle(&self) -> quinn::Connection {
        self.conn.clone()
    }

    pub async fn close(mut self) {
        let _ = self.send.finish();
        self.conn.close(0u32.into(), b"closed");
        tokio::time::sleep(Duration::from_millis(80)).await;
        self.endpoint.close(0u32.into(), b"done");
        self.endpoint.wait_idle().await;
    }
}

/// Spawns lightweight uni-stream tasks on an active `quinn::Connection` to
/// mirror local Pause/Resume state to the peer and report remote Pause/Resume.
pub fn spawn_pause_sync<F>(conn: quinn::Connection, ctrl: Arc<TransferControl>, on_remote_paused: F)
where
    F: Fn(bool) + Send + Sync + 'static,
{
    let conn_tx = conn.clone();
    let ctrl_tx = ctrl.clone();
    tokio::spawn(async move {
        let mut last_sent = ctrl_tx.is_paused();
        loop {
            tokio::select! {
                _ = ctrl_tx.wait_cancelled() => break,
                _ = conn_tx.closed() => break,
                _ = ctrl_tx.wait_local_pause_change() => {
                    let now = ctrl_tx.is_paused();
                    if now != last_sent && !ctrl_tx.is_cancelled() {
                        last_sent = now;
                        if let Ok(mut uni) = conn_tx.open_uni().await {
                            let flag: u8 = if now { 1 } else { 0 };
                            let _ = uni.write_all(&[flag]).await;
                            let _ = uni.finish();
                        }
                    }
                }
            }
        }
    });

    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = ctrl.wait_cancelled() => break,
                _ = conn.closed() => break,
                incoming = conn.accept_uni() => {
                    let Ok(mut recv) = incoming else { break; };
                    let mut buf = [0u8; 1];
                    if recv.read_exact(&mut buf).await.is_ok() {
                        let paused = buf[0] == 1;
                        ctrl.set_remote_paused(paused);
                        on_remote_paused(paused);
                    }
                }
            }
        }
    });
}

impl TransportLink for QuinnLink {
    fn send_frame<'a>(
        &'a mut self,
        kind: u8,
        payload: &'a [u8],
    ) -> Pin<Box<dyn Future<Output = Result<(), TransferError>> + Send + 'a>> {
        Box::pin(async move {
            let mut hdr = [0u8; 5];
            hdr[0] = kind;
            hdr[1..5].copy_from_slice(&(payload.len() as u32).to_be_bytes());
            self.send
                .write_all(&hdr)
                .await
                .map_err(|e| TransferError::Transport(e.to_string()))?;
            self.send
                .write_all(payload)
                .await
                .map_err(|e| TransferError::Transport(e.to_string()))?;
            Ok(())
        })
    }

    fn recv_frame<'a>(
        &'a mut self,
    ) -> Pin<Box<dyn Future<Output = Result<Option<(u8, Vec<u8>)>, TransferError>> + Send + 'a>> {
        Box::pin(async move {
            let mut hdr = [0u8; 5];
            match self.recv.read_exact(&mut hdr).await {
                Ok(()) => {}
                Err(quinn::ReadExactError::FinishedEarly(0)) => return Ok(None),
                Err(e) => return Err(TransferError::Transport(e.to_string())),
            }
            let len = u32::from_be_bytes([hdr[1], hdr[2], hdr[3], hdr[4]]) as usize;
            if len > MAX_FRAME_LEN {
                return Err(TransferError::InvalidProtocol);
            }
            let mut buf = vec![0u8; len];
            self.recv
                .read_exact(&mut buf)
                .await
                .map_err(|e| TransferError::Transport(e.to_string()))?;
            Ok(Some((hdr[0], buf)))
        })
    }
}

pub struct OfferSession {
    socket: StdUdpSocket,
    stun_addrs: Vec<SocketAddr>,
    local_fp: String,
    diag: Option<DiagnosticLog>,
    pub offer_code: String,
}

pub struct AnswerSession {
    socket: StdUdpSocket,
    stun_addrs: Vec<SocketAddr>,
    local_fp: String,
    remote_code: SignalingCode,
    server_config: ServerConfig,
    diag: Option<DiagnosticLog>,
    pub answer_code: String,
}

fn log_diag(diag: Option<&DiagnosticLog>, msg: &str) {
    if let Some(d) = diag {
        d.push(msg);
    }
}

pub async fn create_offer(
    stun_enabled: bool,
    stun_servers: &[String],
    nickname: &str,
) -> Result<OfferSession, NetworkError> {
    create_offer_with_diag(stun_enabled, stun_servers, nickname, None).await
}

pub async fn create_offer_with_diag(
    stun_enabled: bool,
    stun_servers: &[String],
    nickname: &str,
    diag: Option<DiagnosticLog>,
) -> Result<OfferSession, NetworkError> {
    let (socket, stun_addrs, priv_ep, pub_ep) =
        bind_and_stun(stun_enabled, stun_servers, diag.as_ref())?;
    let (_cert, _key, fp) = generate_ephemeral_cert()?;
    let code = SignalingCode {
        v: 1,
        kind: CodeKind::Offer,
        created: now_unix_secs(),
        pub_ep,
        priv_ep,
        fp: fp.clone(),
        nick: nickname.to_string(),
    };
    let offer_code = encode_code(&code)?;
    Ok(OfferSession {
        socket,
        stun_addrs,
        local_fp: fp,
        diag,
        offer_code,
    })
}

impl OfferSession {
    pub fn start_nat_keepalive(&self) -> Arc<AtomicBool> {
        let stop = Arc::new(AtomicBool::new(false));
        if let (Some(addr), Ok(sock)) = (self.stun_addrs.first().copied(), self.socket.try_clone()) {
            let flag = stop.clone();
            std::thread::spawn(move || {
                while !flag.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_secs(8));
                    if flag.load(Ordering::Relaxed) {
                        break;
                    }
                    let req = build_stun_binding_request(*b"PearKeepQuic");
                    let _ = sock.send_to(&req, addr);
                }
            });
        }
        stop
    }

    pub async fn connect_with_answer(self, raw_answer: &str) -> Result<QuinnLink, NetworkError> {
        let remote = decode_code(raw_answer, CodeKind::Answer)?;
        let remote_pub_tag = if remote.pub_ep.is_some() { "present" } else { "none" };
        log_diag(
            self.diag.as_ref(),
            &format!("Sender connecting: remote pub_ep={remote_pub_tag}, priv_ep=present"),
        );

        let (peer_addr, socket) = hole_punch_udp(
            self.socket,
            self.stun_addrs,
            remote.pub_ep,
            remote.priv_ep,
            false,
            self.diag.clone(),
        )
        .await?;

        log_diag(
            self.diag.as_ref(),
            "UDP hole-punch complete, starting QUIC client handshake...",
        );
        tokio::time::sleep(Duration::from_millis(250)).await;

        let client_cfg = build_pinned_client_config(&remote.fp)?;
        socket.set_nonblocking(true)?;
        let mut endpoint = Endpoint::new(
            EndpointConfig::default(),
            None,
            socket,
            Arc::new(TokioRuntime),
        )?;
        endpoint.set_default_client_config(client_cfg);

        let connecting = match endpoint.connect(peer_addr, "pearlink.local") {
            Ok(c) => c,
            Err(e) => {
                log_diag(self.diag.as_ref(), &format!("QUIC client connect error: {e}"));
                return Err(NetworkError::HandshakeFailed);
            }
        };
        let conn = match tokio::time::timeout(Duration::from_secs(15), connecting).await {
            Ok(Ok(c)) => c,
            Ok(Err(e)) => {
                log_diag(
                    self.diag.as_ref(),
                    &format!("QUIC client handshake error: {e}"),
                );
                return Err(NetworkError::HandshakeFailed);
            }
            Err(_) => {
                log_diag(
                    self.diag.as_ref(),
                    "QUIC client handshake timed out after 15s",
                );
                return Err(NetworkError::HandshakeFailed);
            }
        };

        let (send, recv) = match conn.open_bi().await {
            Ok(s) => s,
            Err(e) => {
                log_diag(self.diag.as_ref(), &format!("QUIC open_bi error: {e}"));
                return Err(NetworkError::HandshakeFailed);
            }
        };

        Ok(QuinnLink {
            endpoint,
            conn,
            send,
            recv,
            sas_code: compute_sas(&self.local_fp, &remote.fp),
            peer_nickname: remote.nick,
            connection_kind: classify_addr(peer_addr),
            rendezvous_receipt: None,
        })
    }
}

pub async fn create_answer(
    raw_offer: &str,
    stun_enabled: bool,
    stun_servers: &[String],
    nickname: &str,
) -> Result<AnswerSession, NetworkError> {
    create_answer_with_diag(raw_offer, stun_enabled, stun_servers, nickname, None).await
}

pub async fn create_answer_with_diag(
    raw_offer: &str,
    stun_enabled: bool,
    stun_servers: &[String],
    nickname: &str,
    diag: Option<DiagnosticLog>,
) -> Result<AnswerSession, NetworkError> {
    let remote = decode_code(raw_offer, CodeKind::Offer)?;
    let (socket, stun_addrs, priv_ep, pub_ep) =
        bind_and_stun(stun_enabled, stun_servers, diag.as_ref())?;
    let (cert_der, key_der, fp) = generate_ephemeral_cert()?;

    let mut server_config = ServerConfig::with_single_cert(vec![cert_der], key_der.into())
        .map_err(|_| NetworkError::TlsSetup)?;
    server_config.transport_config(Arc::new(tuned_transport_config()));

    let code = SignalingCode {
        v: 1,
        kind: CodeKind::Answer,
        created: now_unix_secs(),
        pub_ep,
        priv_ep,
        fp: fp.clone(),
        nick: nickname.to_string(),
    };
    let answer_code = encode_code(&code)?;

    Ok(AnswerSession {
        socket,
        stun_addrs,
        local_fp: fp,
        remote_code: remote,
        server_config,
        diag,
        answer_code,
    })
}

impl AnswerSession {
    pub async fn wait_connected(self) -> Result<QuinnLink, NetworkError> {
        let remote_pub_tag = if self.remote_code.pub_ep.is_some() {
            "present"
        } else {
            "none"
        };
        log_diag(
            self.diag.as_ref(),
            &format!("Receiver waiting: remote pub_ep={remote_pub_tag}, priv_ep=present"),
        );

        let (peer_addr, socket) = hole_punch_udp(
            self.socket,
            self.stun_addrs,
            self.remote_code.pub_ep,
            self.remote_code.priv_ep,
            true,
            self.diag.clone(),
        )
        .await?;

        log_diag(
            self.diag.as_ref(),
            "UDP hole-punch complete, waiting for QUIC client handshake...",
        );
        socket.set_nonblocking(true)?;
        let endpoint = Endpoint::new(
            EndpointConfig::default(),
            Some(self.server_config),
            socket,
            Arc::new(TokioRuntime),
        )?;

        let incoming = match tokio::time::timeout(Duration::from_secs(15), endpoint.accept()).await
        {
            Ok(Some(inc)) => inc,
            Ok(None) => {
                log_diag(
                    self.diag.as_ref(),
                    "QUIC server accept closed before handshake",
                );
                return Err(NetworkError::HandshakeFailed);
            }
            Err(_) => {
                log_diag(
                    self.diag.as_ref(),
                    "QUIC server accept timed out after 15s",
                );
                return Err(NetworkError::HandshakeFailed);
            }
        };

        let conn = match incoming.await {
            Ok(c) => c,
            Err(e) => {
                log_diag(
                    self.diag.as_ref(),
                    &format!("QUIC server handshake error: {e}"),
                );
                return Err(NetworkError::HandshakeFailed);
            }
        };
        let (send, recv) = match conn.accept_bi().await {
            Ok(s) => s,
            Err(e) => {
                log_diag(self.diag.as_ref(), &format!("QUIC accept_bi error: {e}"));
                return Err(NetworkError::HandshakeFailed);
            }
        };

        Ok(QuinnLink {
            endpoint,
            conn,
            send,
            recv,
            sas_code: compute_sas(&self.local_fp, &self.remote_code.fp),
            peer_nickname: self.remote_code.nick,
            connection_kind: classify_addr(peer_addr),
            rendezvous_receipt: None,
        })
    }
}

fn tuned_transport_config() -> TransportConfig {
    let mut tc = TransportConfig::default();
    tc.max_concurrent_uni_streams(4_u8.into());
    tc.keep_alive_interval(Some(Duration::from_secs(2)));
    tc.max_idle_timeout(Some(
        Duration::from_secs(5)
            .try_into()
            .expect("valid idle timeout"),
    ));
    tc.congestion_controller_factory(Arc::new(quinn::congestion::BbrConfig::default()));
    // Wider flow-control windows so Gigabit LAN and high-bandwidth fiber aren't capped.
    tc.receive_window(VarInt::from_u32(32 * 1024 * 1024));
    tc.stream_receive_window(VarInt::from_u32(16 * 1024 * 1024));
    tc.send_window(32 * 1024 * 1024);
    tc
}

fn tune_udp_buffers(socket: &StdUdpSocket) {
    let sock_ref = socket2::SockRef::from(socket);
    const SIZES: [usize; 4] = [
        8 * 1024 * 1024,
        4 * 1024 * 1024,
        2 * 1024 * 1024,
        1024 * 1024,
    ];
    for sz in SIZES {
        if sock_ref.set_recv_buffer_size(sz).is_ok() {
            break;
        }
    }
    for sz in SIZES {
        if sock_ref.set_send_buffer_size(sz).is_ok() {
            break;
        }
    }
}

fn bind_and_stun(
    stun_enabled: bool,
    stun_servers: &[String],
    diag: Option<&DiagnosticLog>,
) -> Result<(StdUdpSocket, Vec<SocketAddr>, SocketAddr, Option<SocketAddr>), NetworkError> {
    let local_ip = find_outbound_local_ip().unwrap_or(IpAddr::V4([127, 0, 0, 1].into()));
    let socket = StdUdpSocket::bind(SocketAddr::new(local_ip, 0))?;
    tune_udp_buffers(&socket);
    let priv_ep = socket.local_addr()?;
    let (stun_addrs, pub_ep) = if stun_enabled {
        gather_srflx(&socket, stun_servers)
    } else {
        (Vec::new(), None)
    };
    let pub_tag = if pub_ep.is_some() { "present" } else { "none" };
    log_diag(
        diag,
        &format!(
            "STUN: enabled={stun_enabled}, resolved_servers={}, pub_ep={pub_tag}",
            stun_addrs.len()
        ),
    );
    Ok((socket, stun_addrs, priv_ep, pub_ep))
}

fn find_outbound_local_ip() -> std::io::Result<IpAddr> {
    #[cfg(target_os = "macos")]
    if let Some(eth_ip) = find_preferred_ethernet_ipv4() {
        return Ok(eth_ip);
    }

    let probe = StdUdpSocket::bind("0.0.0.0:0")?;
    probe.connect("1.1.1.1:80")?;
    Ok(probe.local_addr()?.ip())
}

#[cfg(target_os = "macos")]
fn find_preferred_ethernet_ipv4() -> Option<IpAddr> {
    use std::collections::HashMap;
    use std::ffi::CStr;
    use std::net::Ipv4Addr;

    let mut active_v4: HashMap<String, Ipv4Addr> = HashMap::new();
    let mut ifap: *mut libc::ifaddrs = std::ptr::null_mut();
    if unsafe { libc::getifaddrs(&mut ifap) } != 0 || ifap.is_null() {
        return None;
    }

    let mut cur = ifap;
    while !cur.is_null() {
        let ifa = unsafe { &*cur };
        cur = ifa.ifa_next;

        let flags = ifa.ifa_flags as i32;
        if (flags & libc::IFF_UP) == 0 || (flags & libc::IFF_RUNNING) == 0 {
            continue;
        }
        if ifa.ifa_name.is_null() || ifa.ifa_addr.is_null() {
            continue;
        }
        let sa_family = unsafe { (*ifa.ifa_addr).sa_family as i32 };
        if sa_family != libc::AF_INET {
            continue;
        }
        let sin = unsafe { &*(ifa.ifa_addr as *const libc::sockaddr_in) };
        let ip = Ipv4Addr::from(u32::from_be(sin.sin_addr.s_addr));
        if ip.is_loopback() || ip.is_link_local() || ip.is_unspecified() {
            continue;
        }
        if let Ok(name) = unsafe { CStr::from_ptr(ifa.ifa_name) }.to_str() {
            active_v4.entry(name.to_string()).or_insert(ip);
        }
    }
    unsafe { libc::freeifaddrs(ifap) };

    if active_v4.is_empty() {
        return None;
    }

    let output = std::process::Command::new("/usr/sbin/networksetup")
        .arg("-listallhardwareports")
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut current_port_is_wired = false;
    for line in stdout.lines() {
        let trimmed = line.trim();
        if let Some(port_name) = trimmed.strip_prefix("Hardware Port:") {
            let lower = port_name.trim().to_ascii_lowercase();
            current_port_is_wired = (lower.contains("ethernet") || lower.contains("lan"))
                && !lower.contains("wi-fi")
                && !lower.contains("wifi")
                && !lower.contains("airport")
                && !lower.contains("bridge")
                && !lower.contains("bluetooth");
        } else if let Some(dev) = trimmed.strip_prefix("Device:") {
            if current_port_is_wired {
                let dev_name = dev.trim();
                if let Some(&ip) = active_v4.get(dev_name) {
                    if let Ok(probe) = StdUdpSocket::bind(SocketAddr::new(IpAddr::V4(ip), 0)) {
                        if probe.connect("1.1.1.1:80").is_ok() {
                            return Some(IpAddr::V4(ip));
                        }
                    }
                }
            }
            current_port_is_wired = false;
        }
    }
    None
}

fn build_stun_binding_request(tx_id: [u8; 12]) -> [u8; 20] {
    let mut pkt = [0u8; 20];
    pkt[0..2].copy_from_slice(&0x0001u16.to_be_bytes());
    pkt[4..8].copy_from_slice(&0x2112_A442u32.to_be_bytes());
    pkt[8..20].copy_from_slice(&tx_id);
    pkt
}

fn parse_stun_binding_response(buf: &[u8], expected_tx: &[u8; 12]) -> Option<SocketAddr> {
    if buf.len() < 20 || u16::from_be_bytes([buf[0], buf[1]]) != 0x0101 {
        return None;
    }
    let msg_len = u16::from_be_bytes([buf[2], buf[3]]) as usize;
    let magic = &buf[4..8];
    if magic != 0x2112_A442u32.to_be_bytes() || &buf[8..20] != expected_tx {
        return None;
    }
    let end = (20 + msg_len).min(buf.len());
    let mut pos = 20usize;
    let mut fallback: Option<SocketAddr> = None;

    while pos + 4 <= end {
        let attr_type = u16::from_be_bytes([buf[pos], buf[pos + 1]]);
        let attr_len = u16::from_be_bytes([buf[pos + 2], buf[pos + 3]]) as usize;
        pos += 4;
        if pos + attr_len > end {
            break;
        }
        let val = &buf[pos..pos + attr_len];
        if attr_type == 0x0020 && val.len() >= 8 && val[1] == 0x01 {
            let port = u16::from_be_bytes([val[2], val[3]]) ^ 0x2112;
            let ip = [
                val[4] ^ magic[0],
                val[5] ^ magic[1],
                val[6] ^ magic[2],
                val[7] ^ magic[3],
            ];
            return Some(SocketAddr::new(IpAddr::V4(ip.into()), port));
        } else if attr_type == 0x0001 && val.len() >= 8 && val[1] == 0x01 {
            let port = u16::from_be_bytes([val[2], val[3]]);
            fallback = Some(SocketAddr::new(
                IpAddr::V4([val[4], val[5], val[6], val[7]].into()),
                port,
            ));
        }
        pos += (attr_len + 3) & !3;
    }
    fallback
}

fn gather_srflx(socket: &StdUdpSocket, servers: &[String]) -> (Vec<SocketAddr>, Option<SocketAddr>) {
    let mut stun_addrs = Vec::new();
    for s in servers {
        if let Ok(iter) = s.to_socket_addrs() {
            for addr in iter {
                if addr.is_ipv4() {
                    stun_addrs.push(addr);
                    break;
                }
            }
        }
    }
    if stun_addrs.is_empty() {
        return (stun_addrs, None);
    }

    let _ = socket.set_read_timeout(Some(Duration::from_millis(900)));
    let tx_id: [u8; 12] = *b"PearLinkSTUN";
    let req = build_stun_binding_request(tx_id);
    for addr in &stun_addrs {
        let _ = socket.send_to(&req, addr);
    }

    let deadline = Instant::now() + Duration::from_millis(1800);
    let mut buf = [0u8; 512];
    while Instant::now() < deadline {
        match socket.recv_from(&mut buf) {
            Ok((n, _)) => {
                if let Some(mapped) = parse_stun_binding_response(&buf[..n], &tx_id) {
                    let _ = socket.set_read_timeout(None);
                    return (stun_addrs, Some(mapped));
                }
            }
            Err(_) => break,
        }
    }
    let _ = socket.set_read_timeout(None);
    (stun_addrs, None)
}

async fn hole_punch_udp(
    socket: StdUdpSocket,
    stun_addrs: Vec<SocketAddr>,
    remote_pub: Option<SocketAddr>,
    remote_priv: SocketAddr,
    passive_first: bool,
    diag: Option<DiagnosticLog>,
) -> Result<(SocketAddr, StdUdpSocket), NetworkError> {
    tokio::task::spawn_blocking(move || {
        let _ = socket.set_read_timeout(Some(Duration::from_millis(100)));
        let start = Instant::now();
        let mut active = !passive_first;
        let mut logged_switch = false;
        let mut last_ping = Instant::now() - Duration::from_secs(1);
        let mut last_keepalive = Instant::now();
        let mut confirmed: Option<SocketAddr> = None;
        let mut pings_sent = 0u64;
        let mut pings_rx = 0u64;
        let mut rx_pong = 0u64;
        let mut both_ok_since: Option<Instant> = None;
        let mut buf = [0u8; 512];
        let total_timeout = Duration::from_secs(120);

        let role = if passive_first { "passive-first" } else { "active" };
        let remote_pub_tag = if remote_pub.is_some() { "present" } else { "none" };
        log_diag(
            diag.as_ref(),
            &format!("UDP hole-punch started (role={role}, remote_pub={remote_pub_tag})"),
        );

        loop {
            let elapsed = start.elapsed();
            if !active && elapsed >= Duration::from_secs(15) {
                active = true;
                if !logged_switch {
                    logged_switch = true;
                    log_diag(
                        diag.as_ref(),
                        "UDP hole-punch switching passive->active after 15s",
                    );
                }
            }
            if let Some(ok_t) = both_ok_since {
                if ok_t.elapsed() >= Duration::from_millis(350) {
                    let peer = confirmed.unwrap();
                    let path = match classify_addr(peer) {
                        ConnectionKind::LocalNetwork => "LAN",
                        ConnectionKind::DirectInternet => "Direct Internet",
                    };
                    log_diag(
                        diag.as_ref(),
                        &format!(
                            "UDP hole-punch succeeded in {:.1}s (path={path}, pings_sent={pings_sent}, pings_rx={pings_rx}, pongs_rx={rx_pong})",
                            elapsed.as_secs_f64()
                        ),
                    );
                    return Ok((peer, socket));
                }
            }
            if elapsed >= total_timeout {
                log_diag(
                    diag.as_ref(),
                    &format!(
                        "UDP hole-punch timed out after {:.1}s (pings_sent={pings_sent}, pings_rx={pings_rx}, pongs_rx={rx_pong})",
                        elapsed.as_secs_f64()
                    ),
                );
                return Err(NetworkError::DirectConnectFailed);
            }

            if active && last_ping.elapsed() >= Duration::from_millis(200) {
                let _ = socket.send_to(PUNCH_PING, remote_priv);
                pings_sent += 1;
                if let Some(pub_ep) = remote_pub {
                    let _ = socket.send_to(PUNCH_PING, pub_ep);
                    pings_sent += 1;
                }
                last_ping = Instant::now();
            } else if !active && last_keepalive.elapsed() >= Duration::from_secs(8) {
                if let Some(addr) = stun_addrs.first() {
                    let req = build_stun_binding_request(*b"PearKeepQuic");
                    let _ = socket.send_to(&req, addr);
                }
                last_keepalive = Instant::now();
            }

            if let Ok((n, src)) = socket.recv_from(&mut buf) {
                if stun_addrs.contains(&src) {
                    continue;
                }
                let data = &buf[..n];
                if data == PUNCH_PING {
                    pings_rx += 1;
                    active = true;
                    let _ = socket.send_to(PUNCH_PONG, src);
                    confirmed.get_or_insert(src);
                } else if data == PUNCH_PONG {
                    rx_pong += 1;
                    active = true;
                    let keep_lan = matches!(
                        confirmed,
                        Some(prev) if classify_addr(prev) == ConnectionKind::LocalNetwork
                    ) && classify_addr(src) != ConnectionKind::LocalNetwork;
                    if !keep_lan {
                        confirmed = Some(src);
                    }
                }
                if confirmed.is_some() && rx_pong > 0 && both_ok_since.is_none() {
                    both_ok_since = Some(Instant::now());
                }
            }
        }
    })
    .await
    .map_err(|_| NetworkError::DirectConnectFailed)?
}

fn classify_addr(addr: SocketAddr) -> ConnectionKind {
    match addr.ip() {
        IpAddr::V4(v4) if v4.is_private() || v4.is_loopback() || v4.is_link_local() => {
            ConnectionKind::LocalNetwork
        }
        IpAddr::V6(v6) if v6.is_loopback() || v6.is_unicast_link_local() => {
            ConnectionKind::LocalNetwork
        }
        _ => ConnectionKind::DirectInternet,
    }
}

fn sha256_hex(data: &[u8]) -> String {
    let digest = Sha256::digest(data);
    let mut s = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(s, "{b:02x}");
    }
    s
}

fn generate_ephemeral_cert() -> Result<(CertificateDer<'static>, PrivatePkcs8KeyDer<'static>, String), NetworkError> {
    let cert = rcgen::generate_simple_self_signed(vec!["pearlink.local".to_string()])
        .map_err(|_| NetworkError::TlsSetup)?;
    let cert_der = CertificateDer::from(cert.cert);
    let key_der = PrivatePkcs8KeyDer::from(cert.signing_key.serialize_der());
    let fp = sha256_hex(cert_der.as_ref());
    Ok((cert_der, key_der, fp))
}

#[derive(Debug)]
struct PinnedFingerprintVerifier {
    expected_fp: String,
    provider: Arc<rustls::crypto::CryptoProvider>,
}

impl rustls::client::danger::ServerCertVerifier for PinnedFingerprintVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp: &[u8],
        _now: UnixTime,
    ) -> std::result::Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        if sha256_hex(end_entity.as_ref()).eq_ignore_ascii_case(&self.expected_fp) {
            Ok(rustls::client::danger::ServerCertVerified::assertion())
        } else {
            Err(rustls::Error::InvalidCertificate(
                rustls::CertificateError::ApplicationVerificationFailure,
            ))
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> std::result::Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> std::result::Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

fn build_pinned_client_config(expected_fp: &str) -> Result<ClientConfig, NetworkError> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let verifier = Arc::new(PinnedFingerprintVerifier {
        expected_fp: expected_fp.to_string(),
        provider: provider.clone(),
    });
    let rustls_cfg = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|_| NetworkError::TlsSetup)?
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_no_client_auth();
    let quic_cfg = QuicClientConfig::try_from(rustls_cfg).map_err(|_| NetworkError::TlsSetup)?;
    let mut cfg = ClientConfig::new(Arc::new(quic_cfg));
    cfg.transport_config(Arc::new(tuned_transport_config()));
    Ok(cfg)
}

#[cfg(test)]
mod tests {
    #[cfg(target_os = "macos")]
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn outbound_local_ip_succeeds_and_is_not_loopback() {
        let ip = find_outbound_local_ip().expect("find_outbound_local_ip");
        assert!(!ip.is_loopback());
    }
}
