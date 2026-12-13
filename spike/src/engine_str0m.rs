use anyhow::{bail, Context, Result};
use std::net::{IpAddr, SocketAddr, ToSocketAddrs, UdpSocket as StdUdpSocket};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use str0m::change::{SdpAnswer, SdpOffer, SdpPendingOffer};
use str0m::channel::ChannelId;
use str0m::net::{Protocol, Receive};
use str0m::{Candidate, Event, IceConnectionState, Input, Output, Rtc};
use tokio::net::UdpSocket;
use tokio::sync::{mpsc, Mutex};

use crate::code::{compute_sas, encode_code, CodeKind};
use crate::engine_wrs::{LinkDiagnostics, LinkMessage, CONNECT_TIMEOUT, RECV_CHANNEL_CAP};
use crate::report::CandidateCounts;

pub const ENGINE_STR0M: &str = "str0m";
const STUN_SERVERS: &[&str] = &["stun.l.google.com:19302", "stun.cloudflare.com:3478"];
const SEND_BUFFER_HIGH: usize = 4 * 1024 * 1024;
const SEND_BUFFER_LOW: usize = 512 * 1024;

pub fn init_crypto() {
    str0m::crypto::from_feature_flags().install_process_default();
}

enum Cmd {
    SendText(String),
    SendBinary(Vec<u8>),
    Close,
}

#[derive(Clone)]
pub struct Str0mSession {
    cmd_tx: mpsc::Sender<Cmd>,
    rx: Arc<Mutex<mpsc::Receiver<LinkMessage>>>,
    pub local_sdp: String,
    pub remote_sdp: String,
    pub ice_gather_secs: f64,
    pub sas_code: String,
    pub selected_pair_type: String,
    pub ice_final_state: Arc<Mutex<String>>,
    pub udp_tx_count: Arc<AtomicU64>,
    pub udp_rx_count: Arc<AtomicU64>,
}

pub struct Str0mOfferWaiter {
    rtc: Rtc,
    pending: SdpPendingOffer,
    cid: ChannelId,
    socket: StdUdpSocket,
    stun_addrs: Vec<SocketAddr>,
    pub offer_code: String,
    pub local_sdp: String,
    pub ice_gather_secs: f64,
}

pub struct Str0mAnswerWaiter {
    rtc: Rtc,
    socket: StdUdpSocket,
    stun_addrs: Vec<SocketAddr>,
    pub answer_code: String,
    pub local_sdp: String,
    pub remote_sdp: String,
    pub ice_gather_secs: f64,
}

pub(crate) fn find_outbound_local_ip() -> Result<IpAddr> {
    let probe = StdUdpSocket::bind("0.0.0.0:0")?;
    probe.connect("1.1.1.1:80")?;
    Ok(probe.local_addr()?.ip())
}

pub(crate) fn build_stun_binding_request(tx_id: [u8; 12]) -> [u8; 20] {
    let mut pkt = [0u8; 20];
    pkt[0..2].copy_from_slice(&0x0001u16.to_be_bytes()); // Binding Request
    pkt[2..4].copy_from_slice(&0x0000u16.to_be_bytes()); // Length 0
    pkt[4..8].copy_from_slice(&0x2112_A442u32.to_be_bytes()); // Magic Cookie
    pkt[8..20].copy_from_slice(&tx_id);
    pkt
}

pub(crate) fn parse_stun_binding_response(buf: &[u8], expected_tx: &[u8; 12]) -> Option<SocketAddr> {
    if buf.len() < 20 {
        return None;
    }
    let msg_type = u16::from_be_bytes([buf[0], buf[1]]);
    if msg_type != 0x0101 {
        return None;
    }
    let msg_len = u16::from_be_bytes([buf[2], buf[3]]) as usize;
    let magic = &buf[4..8];
    if magic != 0x2112_A442u32.to_be_bytes() || &buf[8..20] != expected_tx {
        return None;
    }
    let end = (20 + msg_len).min(buf.len());
    let mut pos = 20usize;
    let mut fallback_mapped: Option<SocketAddr> = None;

    while pos + 4 <= end {
        let attr_type = u16::from_be_bytes([buf[pos], buf[pos + 1]]);
        let attr_len = u16::from_be_bytes([buf[pos + 2], buf[pos + 3]]) as usize;
        pos += 4;
        if pos + attr_len > end {
            break;
        }
        let val = &buf[pos..pos + attr_len];
        if attr_type == 0x0020 && val.len() >= 8 && val[1] == 0x01 {
            // XOR-MAPPED-ADDRESS IPv4
            let port = u16::from_be_bytes([val[2], val[3]]) ^ 0x2112;
            let ip_bytes = [
                val[4] ^ magic[0],
                val[5] ^ magic[1],
                val[6] ^ magic[2],
                val[7] ^ magic[3],
            ];
            return Some(SocketAddr::new(IpAddr::V4(ip_bytes.into()), port));
        } else if attr_type == 0x0001 && val.len() >= 8 && val[1] == 0x01 {
            let port = u16::from_be_bytes([val[2], val[3]]);
            let ip_bytes = [val[4], val[5], val[6], val[7]];
            fallback_mapped = Some(SocketAddr::new(IpAddr::V4(ip_bytes.into()), port));
        }
        let padded = (attr_len + 3) & !3;
        pos += padded;
    }
    fallback_mapped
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
    let tx_id: [u8; 12] = *b"DropLinkSTUN";
    let req = build_stun_binding_request(tx_id);

    for addr in &stun_addrs {
        let _ = socket.send_to(&req, addr);
    }

    let deadline = Instant::now() + Duration::from_millis(1800);
    let mut buf = [0u8; 512];
    while Instant::now() < deadline {
        match socket.recv_from(&mut buf) {
            Ok((n, _from)) => {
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

fn setup_socket_and_candidates(rtc: &mut Rtc, use_stun: bool) -> Result<(StdUdpSocket, Vec<SocketAddr>, f64)> {
    let start = Instant::now();
    let local_ip = find_outbound_local_ip().unwrap_or(IpAddr::V4([127, 0, 0, 1].into()));
    let socket = StdUdpSocket::bind(SocketAddr::new(local_ip, 0))
        .context("Impossibile aprire il socket UDP locale")?;
    let local_addr = socket.local_addr()?;

    let host_cand = Candidate::host(local_addr, "udp")
        .map_err(|e| anyhow::anyhow!("Errore candidato host: {e}"))?;
    let _ = rtc.add_local_candidate(host_cand);

    let mut stun_addrs = Vec::new();
    if use_stun {
        let (addrs, srflx_opt) = gather_srflx(&socket);
        stun_addrs = addrs;
        if let Some(srflx) = srflx_opt {
            if let Ok(c) = Candidate::server_reflexive(srflx, local_addr, "udp") {
                let _ = rtc.add_local_candidate(c);
            }
        }
    }

    let elapsed = start.elapsed().as_secs_f64();
    Ok((socket, stun_addrs, elapsed))
}

pub async fn create_str0m_offer(use_stun: bool) -> Result<Str0mOfferWaiter> {
    let mut builder = Rtc::builder();
    builder.set_initial_stun_rto(Duration::from_millis(300));
    builder.set_max_stun_rto(Duration::from_millis(1000));
    builder.set_max_stun_retransmits(95);
    let mut rtc = builder.build(Instant::now());
    let (socket, stun_addrs, ice_gather_secs) = setup_socket_and_candidates(&mut rtc, use_stun)?;

    let mut change = rtc.sdp_api();
    let cid = change.add_channel("droplink".to_string());
    let (offer, pending) = change
        .apply()
        .context("Impossibile generare l'offerta SDP")?;
    let local_sdp = offer.to_sdp_string();
    let offer_code = encode_code(ENGINE_STR0M, CodeKind::Offer, &local_sdp)?;

    Ok(Str0mOfferWaiter {
        rtc,
        pending,
        cid,
        socket,
        stun_addrs,
        offer_code,
        local_sdp,
        ice_gather_secs,
    })
}

impl Str0mOfferWaiter {
    pub fn start_keepalive(&self) -> Arc<std::sync::atomic::AtomicBool> {
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        if let (Some(addr), Ok(sock)) = (self.stun_addrs.first().copied(), self.socket.try_clone()) {
            let stop_flag = stop.clone();
            tokio::spawn(async move {
                while !stop_flag.load(Ordering::Relaxed) {
                    tokio::time::sleep(Duration::from_secs(10)).await;
                    if stop_flag.load(Ordering::Relaxed) {
                        break;
                    }
                    let req = build_stun_binding_request(*b"DropLinkKeep");
                    let _ = sock.send_to(&req, addr);
                }
            });
        }
        stop
    }

    pub async fn connect_with_answer(mut self, answer_sdp_str: &str) -> Result<Str0mSession> {
        let answer = SdpAnswer::from_sdp_string(answer_sdp_str)
            .map_err(|e| anyhow::anyhow!("Codice di risposta non valido: {e}"))?;
        self.rtc
            .sdp_api()
            .accept_answer(self.pending, answer)
            .map_err(|e| anyhow::anyhow!("Impossibile applicare il codice di risposta: {e}"))?;

        let sas_code = compute_sas(&self.local_sdp, answer_sdp_str)
            .unwrap_or_else(|| "??-??-??".to_string());

        run_str0m_until_open(
            self.rtc,
            Some(self.cid),
            self.socket,
            self.stun_addrs,
            self.local_sdp,
            answer_sdp_str.to_string(),
            self.ice_gather_secs,
            sas_code,
        )
        .await
    }
}

pub async fn create_str0m_answer(offer_sdp_str: &str, use_stun: bool) -> Result<Str0mAnswerWaiter> {
    let mut builder = Rtc::builder();
    builder.set_initial_stun_rto(Duration::from_millis(300));
    builder.set_max_stun_rto(Duration::from_millis(1000));
    builder.set_max_stun_retransmits(95);
    let mut rtc = builder.build(Instant::now());
    let (socket, stun_addrs, ice_gather_secs) = setup_socket_and_candidates(&mut rtc, use_stun)?;

    let offer = SdpOffer::from_sdp_string(offer_sdp_str)
        .map_err(|e| anyhow::anyhow!("Codice di connessione non valido: {e}"))?;
    let answer = rtc
        .sdp_api()
        .accept_offer(offer)
        .map_err(|e| anyhow::anyhow!("Impossibile accettare il codice di connessione: {e}"))?;
    let local_sdp = answer.to_sdp_string();
    let answer_code = encode_code(ENGINE_STR0M, CodeKind::Answer, &local_sdp)?;

    Ok(Str0mAnswerWaiter {
        rtc,
        socket,
        stun_addrs,
        answer_code,
        local_sdp,
        remote_sdp: offer_sdp_str.to_string(),
        ice_gather_secs,
    })
}

impl Str0mAnswerWaiter {
    pub async fn wait_connected(self) -> Result<Str0mSession> {
        let sas_code = compute_sas(&self.local_sdp, &self.remote_sdp)
            .unwrap_or_else(|| "??-??-??".to_string());

        run_str0m_until_open(
            self.rtc,
            None,
            self.socket,
            self.stun_addrs,
            self.local_sdp,
            self.remote_sdp,
            self.ice_gather_secs,
            sas_code,
        )
        .await
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_str0m_until_open(
    mut rtc: Rtc,
    initial_cid: Option<ChannelId>,
    std_socket: StdUdpSocket,
    stun_addrs: Vec<SocketAddr>,
    local_sdp: String,
    remote_sdp: String,
    ice_gather_secs: f64,
    sas_code: String,
) -> Result<Str0mSession> {
    std_socket.set_nonblocking(true)?;
    let local_addr = std_socket.local_addr()?;
    let socket = UdpSocket::from_std(std_socket)?;

    let (cmd_tx, mut cmd_rx) = mpsc::channel::<Cmd>(128);
    let (msg_tx, msg_rx) = mpsc::channel::<LinkMessage>(RECV_CHANNEL_CAP);
    let (open_tx, open_rx) = tokio::sync::oneshot::channel::<Result<String>>();
    let ice_final_state = Arc::new(Mutex::new("New".to_string()));
    let ice_state_ref = ice_final_state.clone();
    let udp_tx_count = Arc::new(AtomicU64::new(0));
    let udp_rx_count = Arc::new(AtomicU64::new(0));
    let tx_ctr = udp_tx_count.clone();
    let rx_ctr = udp_rx_count.clone();

    tokio::spawn(async move {
        let mut open_tx = Some(open_tx);
        let mut active_cid = initial_cid;
        let mut channel_open = false;
        let mut pending_writes: std::collections::VecDeque<(bool, Vec<u8>)> =
            std::collections::VecDeque::new();
        let mut recv_buf = vec![0u8; 65536];
        let mut last_peer_addr: Option<SocketAddr> = None;
        let mut closing = false;
        let mut last_stun_keepalive = Instant::now();

        loop {
            if !rtc.is_alive() {
                if let Some(tx) = open_tx.take() {
                    let _ = tx.send(Err(anyhow::anyhow!(
                        "Connessione chiusa (UDP inviati={}, ricevuti={}).",
                        tx_ctr.load(Ordering::Relaxed),
                        rx_ctr.load(Ordering::Relaxed)
                    )));
                }
                break;
            }

            // Flush queued writes if channel is open and buffer allows.
            if channel_open {
                if let Some(cid) = active_cid {
                    while let Some((is_bin, data)) = pending_writes.front() {
                        let Some(mut ch) = rtc.channel(cid) else {
                            break;
                        };
                        if ch.buffered_amount() >= SEND_BUFFER_HIGH {
                            break;
                        }
                        match ch.write(*is_bin, data) {
                            Ok(true) => {
                                pending_writes.pop_front();
                            }
                            Ok(false) => break,
                            Err(_) => {
                                closing = true;
                                break;
                            }
                        }
                    }
                    if let Some(mut ch) = rtc.channel(cid) {
                        ch.set_buffered_amount_low_threshold(SEND_BUFFER_LOW);
                    }
                }
            }

            // Poll str0m outputs until Timeout.
            let next_timeout = loop {
                match rtc.poll_output() {
                    Ok(Output::Transmit(t)) => {
                        tx_ctr.fetch_add(1, Ordering::Relaxed);
                        let _ = socket.send_to(&t.contents, t.destination).await;
                    }
                    Ok(Output::Timeout(t)) => break t,
                    Ok(Output::Event(evt)) => match evt {
                        Event::IceConnectionStateChange(st) => {
                            *ice_state_ref.lock().await = format!("{st:?}");
                            if st == IceConnectionState::Disconnected {
                                if let Some(tx) = open_tx.take() {
                                    let _ = tx.send(Err(anyhow::anyhow!(
                                        "Connessione ICE persa (UDP inviati={}, ricevuti={}).",
                                        tx_ctr.load(Ordering::Relaxed),
                                        rx_ctr.load(Ordering::Relaxed)
                                    )));
                                }
                                rtc.disconnect();
                                break Instant::now();
                            }
                        }
                        Event::ChannelOpen(cid, _label) => {
                            active_cid = Some(cid);
                            channel_open = true;
                            if let Some(tx) = open_tx.take() {
                                let pair_label = classify_peer_addr(last_peer_addr);
                                let _ = tx.send(Ok(pair_label));
                            }
                        }
                        Event::ChannelData(d) => {
                            let item = if d.binary {
                                LinkMessage::Binary(d.data)
                            } else {
                                LinkMessage::Text(String::from_utf8_lossy(&d.data).to_string())
                            };
                            if msg_tx.send(item).await.is_err() {
                                closing = true;
                            }
                        }
                        Event::ChannelClose(_) => {
                            closing = true;
                        }
                        _ => {}
                    },
                    Err(e) => {
                        if let Some(tx) = open_tx.take() {
                            let _ = tx.send(Err(anyhow::anyhow!("Errore motore str0m: {e}")));
                        }
                        rtc.disconnect();
                        break Instant::now();
                    }
                }
            };

            if closing && pending_writes.is_empty() {
                rtc.disconnect();
                break;
            }

            // Keep NAT mapping alive while waiting for handshake.
            if !channel_open && last_stun_keepalive.elapsed() >= Duration::from_secs(10) {
                if let Some(addr) = stun_addrs.first() {
                    let req = build_stun_binding_request(*b"DropLinkKeep");
                    let _ = socket.send_to(&req, addr).await;
                }
                last_stun_keepalive = Instant::now();
            }

            let now = Instant::now();
            let wait_dur = next_timeout
                .saturating_duration_since(now)
                .min(Duration::from_millis(20));

            let backpressure_full = pending_writes.len() >= 64;

            tokio::select! {
                _ = tokio::time::sleep(wait_dur) => {
                    let _ = rtc.handle_input(Input::Timeout(Instant::now()));
                }
                res = socket.recv_from(&mut recv_buf) => {
                    if let Ok((n, source)) = res {
                        if stun_addrs.contains(&source) {
                            continue;
                        }
                        rx_ctr.fetch_add(1, Ordering::Relaxed);
                        last_peer_addr = Some(source);
                        if let Ok(contents) = recv_buf[..n].try_into() {
                            let input = Input::Receive(
                                Instant::now(),
                                Receive {
                                    proto: Protocol::Udp,
                                    source,
                                    destination: local_addr,
                                    contents,
                                },
                            );
                            if rtc.accepts(&input) {
                                let _ = rtc.handle_input(input);
                            }
                        }
                    }
                }
                cmd = cmd_rx.recv(), if !backpressure_full => {
                    match cmd {
                        Some(Cmd::SendText(txt)) => {
                            pending_writes.push_back((false, txt.into_bytes()));
                        }
                        Some(Cmd::SendBinary(bin)) => {
                            pending_writes.push_back((true, bin));
                        }
                        Some(Cmd::Close) | None => {
                            closing = true;
                        }
                    }
                }
            }
        }
    });

    let wait_start = Instant::now();
    let mut open_rx = open_rx;
    let mut ticker = tokio::time::interval(Duration::from_secs(2));
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let selected_pair_type = loop {
        tokio::select! {
            res = &mut open_rx => {
                println!();
                break res.map_err(|_| anyhow::anyhow!("Sessione interrotta prima della connessione"))??;
            }
            _ = ticker.tick() => {
                let secs = wait_start.elapsed().as_secs();
                if secs >= CONNECT_TIMEOUT.as_secs() {
                    println!();
                    bail!(
                        "Impossibile stabilire una connessione diretta con questa rete (UDP inviati={}, ricevuti={}). Prova un'altra rete o verifica il firewall.",
                        udp_tx_count.load(Ordering::Relaxed),
                        udp_rx_count.load(Ordering::Relaxed)
                    );
                }
                use std::io::Write;
                print!(
                    "\r[attesa {secs:2}s/{}s] UDP inviati: {}, ricevuti: {}   ",
                    CONNECT_TIMEOUT.as_secs(),
                    udp_tx_count.load(Ordering::Relaxed),
                    udp_rx_count.load(Ordering::Relaxed)
                );
                let _ = std::io::stdout().flush();
            }
        }
    };

    Ok(Str0mSession {
        cmd_tx,
        rx: Arc::new(Mutex::new(msg_rx)),
        local_sdp,
        remote_sdp,
        ice_gather_secs,
        sas_code,
        selected_pair_type,
        ice_final_state,
        udp_tx_count,
        udp_rx_count,
    })
}

fn classify_peer_addr(addr: Option<SocketAddr>) -> String {
    match addr.map(|a| a.ip()) {
        Some(IpAddr::V4(v4)) if v4.is_private() || v4.is_loopback() || v4.is_link_local() => {
            "Diretta (stessa rete)".to_string()
        }
        Some(IpAddr::V6(v6)) if v6.is_loopback() || v6.is_unicast_link_local() => {
            "Diretta (stessa rete)".to_string()
        }
        Some(_) => "Diretta via Internet".to_string(),
        None => "Diretta".to_string(),
    }
}

impl Str0mSession {
    pub async fn send_text(&self, text: &str) -> Result<()> {
        self.cmd_tx
            .send(Cmd::SendText(text.to_string()))
            .await
            .map_err(|_| anyhow::anyhow!("Canale di invio chiuso"))
    }

    pub async fn send_chunk(&self, data: &[u8]) -> Result<()> {
        self.cmd_tx
            .send(Cmd::SendBinary(data.to_vec()))
            .await
            .map_err(|_| anyhow::anyhow!("Canale di invio chiuso"))
    }

    pub async fn recv(&self) -> Option<LinkMessage> {
        let mut rx = self.rx.lock().await;
        rx.recv().await
    }

    pub async fn diagnostics(&self) -> LinkDiagnostics {
        let state = self.ice_final_state.lock().await.clone();
        LinkDiagnostics {
            ice_gather_secs: self.ice_gather_secs,
            local_sdp: self.local_sdp.clone(),
            remote_sdp: self.remote_sdp.clone(),
            local_candidates: CandidateCounts::from_sdp(&self.local_sdp),
            remote_candidates: CandidateCounts::from_sdp(&self.remote_sdp),
            sas_code: self.sas_code.clone(),
            selected_pair_type: self.selected_pair_type.clone(),
            ice_final_state: format!(
                "{state} (UDP tx={}, rx={})",
                self.udp_tx_count.load(Ordering::Relaxed),
                self.udp_rx_count.load(Ordering::Relaxed)
            ),
        }
    }

    pub async fn close(&self) {
        let _ = self.cmd_tx.send(Cmd::Close).await;
    }
}
