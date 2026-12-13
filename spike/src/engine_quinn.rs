use anyhow::{bail, Context, Result};
use quinn::crypto::rustls::QuicClientConfig;
use quinn::{ClientConfig, Endpoint, EndpointConfig, RecvStream, SendStream, ServerConfig, TokioRuntime};
use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer, ServerName, UnixTime};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::Write;
use std::net::{IpAddr, SocketAddr, ToSocketAddrs, UdpSocket as StdUdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

use crate::code::{encode_code, CodeKind};
use crate::engine_str0m::{
    build_stun_binding_request, find_outbound_local_ip, parse_stun_binding_response,
};
use crate::engine_wrs::{LinkDiagnostics, LinkMessage};
use crate::report::CandidateCounts;

pub const ENGINE_QUINN: &str = "quinn";
const STUN_SERVERS: &[&str] = &["stun.l.google.com:19302", "stun.cloudflare.com:3478"];
const PUNCH_PING: &[u8] = b"DROPLINK_QPUNCH";
const PUNCH_PONG: &[u8] = b"DROPLINK_QPONG";

#[derive(Debug, Serialize, Deserialize)]
pub struct QuinnDescriptor {
    pub pub_ep: Option<SocketAddr>,
    pub priv_ep: SocketAddr,
    pub fp: String, // 64-char hex SHA-256 of DER cert
}

pub fn init_quinn_crypto() {
    let _ = rustls::crypto::ring::default_provider().install_default();
}

#[derive(Clone)]
pub struct QuinnSession {
    endpoint: Endpoint,
    send: Arc<Mutex<SendStream>>,
    recv: Arc<Mutex<RecvStream>>,
    pub ice_gather_secs: f64,
    pub sas_code: String,
    pub selected_pair_type: String,
    pub local_candidates: CandidateCounts,
    pub remote_candidates: CandidateCounts,
    pub punch_stats: String,
}

pub struct QuinnOfferWaiter {
    socket: StdUdpSocket,
    stun_addrs: Vec<SocketAddr>,
    local_desc: QuinnDescriptor,
    pub offer_code: String,
    pub ice_gather_secs: f64,
}

pub struct QuinnAnswerWaiter {
    socket: StdUdpSocket,
    stun_addrs: Vec<SocketAddr>,
    local_desc: QuinnDescriptor,
    remote_desc: QuinnDescriptor,
    server_config: ServerConfig,
    pub answer_code: String,
    pub ice_gather_secs: f64,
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

fn compute_quinn_sas(fp_a: &str, fp_b: &str) -> String {
    let mut list = [fp_a.to_ascii_lowercase(), fp_b.to_ascii_lowercase()];
    list.sort();
    let mut hasher = Sha256::new();
    hasher.update(list[0].as_bytes());
    hasher.update(b"\n");
    hasher.update(list[1].as_bytes());
    let digest = hasher.finalize();
    format!("{:02X}-{:02X}-{:02X}", digest[0], digest[1], digest[2])
}

fn generate_ephemeral_cert() -> Result<(CertificateDer<'static>, PrivatePkcs8KeyDer<'static>, String)> {
    let cert = rcgen::generate_simple_self_signed(vec!["droplink.local".to_string()])
        .context("Errore generazione certificato TLS")?;
    let cert_der = CertificateDer::from(cert.cert);
    let key_der = PrivatePkcs8KeyDer::from(cert.signing_key.serialize_der());
    let fp = sha256_hex(cert_der.as_ref());
    Ok((cert_der, key_der, fp))
}

fn gather_srflx(socket: &StdUdpSocket) -> (Vec<SocketAddr>, Option<SocketAddr>) {
    let mut stun_addrs = Vec::new();
    for s in STUN_SERVERS {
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
    let tx_id: [u8; 12] = *b"DropQuinnSTN";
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

fn bind_and_discover(use_stun: bool) -> Result<(StdUdpSocket, Vec<SocketAddr>, SocketAddr, Option<SocketAddr>, f64)> {
    let start = Instant::now();
    let local_ip = find_outbound_local_ip().unwrap_or(IpAddr::V4([127, 0, 0, 1].into()));
    let socket = StdUdpSocket::bind(SocketAddr::new(local_ip, 0))
        .context("Impossibile aprire il socket UDP locale")?;
    let priv_ep = socket.local_addr()?;
    let (stun_addrs, pub_ep) = if use_stun {
        gather_srflx(&socket)
    } else {
        (Vec::new(), None)
    };
    Ok((socket, stun_addrs, priv_ep, pub_ep, start.elapsed().as_secs_f64()))
}

pub async fn create_quinn_offer(use_stun: bool) -> Result<QuinnOfferWaiter> {
    let (socket, stun_addrs, priv_ep, pub_ep, ice_gather_secs) = bind_and_discover(use_stun)?;
    let (_cert, _key, fp) = generate_ephemeral_cert()?;
    let local_desc = QuinnDescriptor { pub_ep, priv_ep, fp };
    let desc_json = serde_json::to_string(&local_desc)?;
    let offer_code = encode_code(ENGINE_QUINN, CodeKind::Offer, &desc_json)?;
    Ok(QuinnOfferWaiter {
        socket,
        stun_addrs,
        local_desc,
        offer_code,
        ice_gather_secs,
    })
}

impl QuinnOfferWaiter {
    pub fn start_keepalive(&self) -> Arc<AtomicBool> {
        let stop = Arc::new(AtomicBool::new(false));
        if let (Some(addr), Ok(sock)) = (self.stun_addrs.first().copied(), self.socket.try_clone()) {
            let flag = stop.clone();
            std::thread::spawn(move || {
                while !flag.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_secs(8));
                    if flag.load(Ordering::Relaxed) {
                        break;
                    }
                    let req = build_stun_binding_request(*b"DropKeepQuin");
                    let _ = sock.send_to(&req, addr);
                }
            });
        }
        stop
    }

    pub async fn connect_with_answer(self, answer_json: &str) -> Result<QuinnSession> {
        let remote_desc: QuinnDescriptor =
            serde_json::from_str(answer_json).context("Codice di risposta QUIC non valido")?;

        let (peer_addr, punch_stats, socket) =
            hole_punch_udp(self.socket, self.stun_addrs, &remote_desc, false).await?;

        // Give server a brief moment to bind Endpoint::new on its confirmed socket.
        tokio::time::sleep(Duration::from_millis(250)).await;

        let client_cfg = build_pinned_client_config(&remote_desc.fp)?;
        socket.set_nonblocking(true)?;
        let mut endpoint = Endpoint::new(
            EndpointConfig::default(),
            None,
            socket,
            Arc::new(TokioRuntime),
        )?;
        endpoint.set_default_client_config(client_cfg);

        let conn = tokio::time::timeout(
            Duration::from_secs(15),
            endpoint.connect(peer_addr, "droplink.local")?,
        )
        .await
        .map_err(|_| anyhow::anyhow!("Timeout handshake QUIC TLS 1.3 ({punch_stats})"))??;

        let (send, recv) = conn
            .open_bi()
            .await
            .context("Impossibile aprire stream QUIC")?;

        let sas_code = compute_quinn_sas(&self.local_desc.fp, &remote_desc.fp);
        Ok(QuinnSession {
            endpoint,
            send: Arc::new(Mutex::new(send)),
            recv: Arc::new(Mutex::new(recv)),
            ice_gather_secs: self.ice_gather_secs,
            sas_code,
            selected_pair_type: classify_peer_addr(peer_addr),
            local_candidates: count_desc(&self.local_desc),
            remote_candidates: count_desc(&remote_desc),
            punch_stats,
        })
    }
}

pub async fn create_quinn_answer(offer_json: &str, use_stun: bool) -> Result<QuinnAnswerWaiter> {
    let remote_desc: QuinnDescriptor =
        serde_json::from_str(offer_json).context("Codice di connessione QUIC non valido")?;
    let (socket, stun_addrs, priv_ep, pub_ep, ice_gather_secs) = bind_and_discover(use_stun)?;
    let (cert_der, key_der, fp) = generate_ephemeral_cert()?;

    let mut server_config = ServerConfig::with_single_cert(vec![cert_der], key_der.into())
        .context("Errore configurazione server TLS")?;
    if let Some(tc) = Arc::get_mut(&mut server_config.transport) {
        tc.max_concurrent_uni_streams(0_u8.into());
        tc.keep_alive_interval(Some(Duration::from_secs(5)));
    }

    let local_desc = QuinnDescriptor { pub_ep, priv_ep, fp };
    let desc_json = serde_json::to_string(&local_desc)?;
    let answer_code = encode_code(ENGINE_QUINN, CodeKind::Answer, &desc_json)?;

    Ok(QuinnAnswerWaiter {
        socket,
        stun_addrs,
        local_desc,
        remote_desc,
        server_config,
        answer_code,
        ice_gather_secs,
    })
}

impl QuinnAnswerWaiter {
    pub async fn wait_connected(self) -> Result<QuinnSession> {
        let (peer_addr, punch_stats, socket) =
            hole_punch_udp(self.socket, self.stun_addrs, &self.remote_desc, true).await?;

        socket.set_nonblocking(true)?;
        let endpoint = Endpoint::new(
            EndpointConfig::default(),
            Some(self.server_config),
            socket,
            Arc::new(TokioRuntime),
        )?;

        let incoming = tokio::time::timeout(Duration::from_secs(15), endpoint.accept())
            .await
            .map_err(|_| anyhow::anyhow!("Timeout in attesa connessione QUIC ({punch_stats})"))?
            .context("Endpoint QUIC chiuso")?;

        let conn = incoming
            .await
            .context("Handshake QUIC lato ricevente fallito")?;

        let (send, recv) = conn
            .accept_bi()
            .await
            .context("Impossibile accettare stream QUIC")?;

        let sas_code = compute_quinn_sas(&self.local_desc.fp, &self.remote_desc.fp);
        Ok(QuinnSession {
            endpoint,
            send: Arc::new(Mutex::new(send)),
            recv: Arc::new(Mutex::new(recv)),
            ice_gather_secs: self.ice_gather_secs,
            sas_code,
            selected_pair_type: classify_peer_addr(peer_addr),
            local_candidates: count_desc(&self.local_desc),
            remote_candidates: count_desc(&self.remote_desc),
            punch_stats,
        })
    }
}

async fn hole_punch_udp(
    socket: StdUdpSocket,
    stun_addrs: Vec<SocketAddr>,
    remote: &QuinnDescriptor,
    passive_first: bool,
) -> Result<(SocketAddr, String, StdUdpSocket)> {
    let remote_pub = remote.pub_ep;
    let remote_priv = remote.priv_ep;

    tokio::task::spawn_blocking(move || {
        let _ = socket.set_read_timeout(Some(Duration::from_millis(100)));
        let start = Instant::now();
        let mut active = !passive_first;
        let mut last_ping = Instant::now() - Duration::from_secs(1);
        let mut last_keepalive = Instant::now();
        let mut last_print = Instant::now() - Duration::from_secs(1);
        let mut tx_ok: u64 = 0;
        let mut tx_err: u64 = 0;
        let mut rx_ping: u64 = 0;
        let mut rx_pong: u64 = 0;
        let mut confirmed: Option<SocketAddr> = None;
        let mut both_ok_since: Option<Instant> = None;
        let mut buf = [0u8; 512];
        let total_timeout = Duration::from_secs(45);

        loop {
            let elapsed = start.elapsed();
            if !active && elapsed >= Duration::from_secs(15) {
                active = true;
            }
            if let Some(ok_t) = both_ok_since {
                if ok_t.elapsed() >= Duration::from_millis(350) {
                    println!();
                    let stats = format!(
                        "punch ok in {:.2}s (tx:{tx_ok} err:{tx_err} ping:{rx_ping} pong:{rx_pong})",
                        elapsed.as_secs_f64()
                    );
                    return Ok((confirmed.unwrap(), stats, socket));
                }
            }
            if elapsed >= total_timeout {
                println!();
                bail!(
                    "Impossibile stabilire una connessione diretta con questa rete (punch tx:{tx_ok} err:{tx_err} ping:{rx_ping} pong:{rx_pong}). Prova un'altra rete o verifica il firewall."
                );
            }

            if active && last_ping.elapsed() >= Duration::from_millis(200) {
                match socket.send_to(PUNCH_PING, remote_priv) {
                    Ok(_) => tx_ok += 1,
                    Err(_) => tx_err += 1,
                }
                if let Some(pub_ep) = remote_pub {
                    match socket.send_to(PUNCH_PING, pub_ep) {
                        Ok(_) => tx_ok += 1,
                        Err(_) => tx_err += 1,
                    }
                }
                last_ping = Instant::now();
            } else if !active && last_keepalive.elapsed() >= Duration::from_secs(8) {
                if let Some(addr) = stun_addrs.first() {
                    let req = build_stun_binding_request(*b"DropKeepQuin");
                    let _ = socket.send_to(&req, addr);
                }
                last_keepalive = Instant::now();
            }

            match socket.recv_from(&mut buf) {
                Ok((n, src)) => {
                    if stun_addrs.contains(&src) {
                        continue;
                    }
                    let data = &buf[..n];
                    if data == PUNCH_PING {
                        rx_ping += 1;
                        active = true;
                        let _ = socket.send_to(PUNCH_PONG, src);
                        confirmed.get_or_insert(src);
                    } else if data == PUNCH_PONG {
                        rx_pong += 1;
                        active = true;
                        confirmed = Some(src);
                    }
                    if confirmed.is_some() && rx_pong > 0 && both_ok_since.is_none() {
                        both_ok_since = Some(Instant::now());
                    }
                }
                Err(e)
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) => {}
                Err(_) => {}
            }

            if last_print.elapsed() >= Duration::from_secs(2) {
                let s = elapsed.as_secs();
                let mode = if active { "attivo" } else { "ascolto" };
                print!(
                    "\r[punch {s:2}s/{}s {mode}] tx:{tx_ok} (err:{tx_err}) | rx(ping:{rx_ping} pong:{rx_pong})   ",
                    total_timeout.as_secs()
                );
                let _ = std::io::stdout().flush();
                last_print = Instant::now();
            }
        }
    })
    .await?
}

fn count_desc(desc: &QuinnDescriptor) -> CandidateCounts {
    CandidateCounts {
        host: 1,
        srflx: usize::from(desc.pub_ep.is_some()),
        prflx: 0,
        relay: 0,
    }
}

fn classify_peer_addr(addr: SocketAddr) -> String {
    match addr.ip() {
        IpAddr::V4(v4) if v4.is_private() || v4.is_loopback() || v4.is_link_local() => {
            "Diretta (stessa rete)".to_string()
        }
        IpAddr::V6(v6) if v6.is_loopback() || v6.is_unicast_link_local() => {
            "Diretta (stessa rete)".to_string()
        }
        _ => "Diretta via Internet".to_string(),
    }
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
        let actual_fp = sha256_hex(end_entity.as_ref());
        if actual_fp.eq_ignore_ascii_case(&self.expected_fp) {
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

fn build_pinned_client_config(expected_fp: &str) -> Result<ClientConfig> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let verifier = Arc::new(PinnedFingerprintVerifier {
        expected_fp: expected_fp.to_string(),
        provider,
    });
    let rustls_cfg = rustls::ClientConfig::builder()
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_no_client_auth();
    let quic_cfg = QuicClientConfig::try_from(rustls_cfg)?;
    let mut cfg = ClientConfig::new(Arc::new(quic_cfg));
    let mut transport = quinn::TransportConfig::default();
    transport.keep_alive_interval(Some(Duration::from_secs(5)));
    cfg.transport_config(Arc::new(transport));
    Ok(cfg)
}

impl QuinnSession {
    async fn send_frame(&self, kind: u8, payload: &[u8]) -> Result<()> {
        let mut s = self.send.lock().await;
        let len_bytes = (payload.len() as u32).to_be_bytes();
        let mut hdr = [0u8; 5];
        hdr[0] = kind;
        hdr[1..5].copy_from_slice(&len_bytes);
        s.write_all(&hdr).await?;
        s.write_all(payload).await?;
        Ok(())
    }

    pub async fn send_text(&self, text: &str) -> Result<()> {
        self.send_frame(1, text.as_bytes()).await
    }

    pub async fn send_chunk(&self, data: &[u8]) -> Result<()> {
        self.send_frame(2, data).await
    }

    pub async fn recv(&self) -> Option<LinkMessage> {
        let mut r = self.recv.lock().await;
        let mut hdr = [0u8; 5];
        if r.read_exact(&mut hdr).await.is_err() {
            return None;
        }
        let kind = hdr[0];
        let len = u32::from_be_bytes([hdr[1], hdr[2], hdr[3], hdr[4]]) as usize;
        if len > 16 * 1024 * 1024 {
            return None;
        }
        let mut buf = vec![0u8; len];
        if r.read_exact(&mut buf).await.is_err() {
            return None;
        }
        match kind {
            1 => Some(LinkMessage::Text(String::from_utf8_lossy(&buf).to_string())),
            2 => Some(LinkMessage::Binary(buf)),
            _ => None,
        }
    }

    pub async fn diagnostics(&self) -> LinkDiagnostics {
        LinkDiagnostics {
            ice_gather_secs: self.ice_gather_secs,
            local_sdp: String::new(),
            remote_sdp: String::new(),
            local_candidates: self.local_candidates.clone(),
            remote_candidates: self.remote_candidates.clone(),
            sas_code: self.sas_code.clone(),
            selected_pair_type: self.selected_pair_type.clone(),
            ice_final_state: format!("QUIC Connected ({})", self.punch_stats),
        }
    }

    pub async fn close(&self) {
        if let Ok(mut s) = self.send.try_lock() {
            let _ = s.finish();
        }
        tokio::time::sleep(Duration::from_millis(150)).await;
        self.endpoint.close(0u32.into(), b"done");
        self.endpoint.wait_idle().await;
    }
}
