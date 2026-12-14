use anyhow::{bail, Context, Result};
use std::net::{IpAddr, SocketAddr, ToSocketAddrs, UdpSocket as StdUdpSocket};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use str0m::change::{SdpAnswer, SdpOffer, SdpPendingOffer};
use str0m::channel::ChannelId;
use str0m::net::{Protocol, Receive};
use str0m::{Candidate, Event, IceConnectionState, Input, Output, Rtc};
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

#[derive(Default)]
struct UdpCounters {
    tx_pub: AtomicU64,
    tx_priv: AtomicU64,
    tx_err: AtomicU64,
    rx_ok: AtomicU64,
    rx_acc: AtomicU64,
    rx_err: AtomicU64,
}

impl UdpCounters {
    fn summary(&self) -> String {
        format!(
            "tx(pub:{} priv:{} err:{}) rx(ok:{} acc:{} err:{})",
            self.tx_pub.load(Ordering::Relaxed),
            self.tx_priv.load(Ordering::Relaxed),
            self.tx_err.load(Ordering::Relaxed),
            self.rx_ok.load(Ordering::Relaxed),
            self.rx_acc.load(Ordering::Relaxed),
            self.rx_err.load(Ordering::Relaxed),
        )
    }
}

#[derive(Clone)]
pub struct Str0mSession {
    cmd_tx: mpsc::Sender<Cmd>,
    rx: Arc<Mutex<mpsc::Receiver<LinkMessage>>>,
    closed_rx: Arc<Mutex<Option<tokio::sync::oneshot::Receiver<()>>>>,
    pub local_sdp: String,
    pub remote_sdp: String,
    pub ice_gather_secs: f64,
    pub sas_code: String,
    pub selected_pair_type: String,
    pub ice_final_state: Arc<Mutex<String>>,
    counters: Arc<UdpCounters>,
}

pub struct Str0mOfferWaiter {
    rtc: Rtc,
    rtc_t0: Instant,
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
    rtc_t0: Instant,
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
    pkt[0..2].copy_from_slice(&0x0001u16.to_be_bytes());
    pkt[2..4].copy_from_slice(&0x0000u16.to_be_bytes());
    pkt[4..8].copy_from_slice(&0x2112_A442u32.to_be_bytes());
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
    let tx_id: [u8; 12] = *b"PearLinkSTUN";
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

fn drain_stale_udp(socket: &StdUdpSocket) {
    let _ = socket.set_nonblocking(true);
    let mut buf = [0u8; 2048];
    for _ in 0..32 {
        match socket.recv_from(&mut buf) {
            Ok(_) => {}
            Err(_) => break,
        }
    }
}

fn setup_socket_and_candidates(
    rtc: &mut Rtc,
    use_stun: bool,
) -> Result<(StdUdpSocket, Vec<SocketAddr>, f64)> {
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

fn build_rtc(now: Instant) -> Rtc {
    let mut builder = Rtc::builder();
    builder.set_initial_stun_rto(Duration::from_millis(300));
    builder.set_max_stun_rto(Duration::from_millis(1000));
    builder.set_max_stun_retransmits(95);
    builder.build(now)
}

pub async fn create_str0m_offer(use_stun: bool) -> Result<Str0mOfferWaiter> {
    let rtc_t0 = Instant::now();
    let mut rtc = build_rtc(rtc_t0);
    let (socket, stun_addrs, ice_gather_secs) = setup_socket_and_candidates(&mut rtc, use_stun)?;

    let mut change = rtc.sdp_api();
    let cid = change.add_channel("pearlink".to_string());
    let (offer, pending) = change
        .apply()
        .context("Impossibile generare l'offerta SDP")?;
    let local_sdp = offer.to_sdp_string();
    let offer_code = encode_code(ENGINE_STR0M, CodeKind::Offer, &local_sdp)?;

    Ok(Str0mOfferWaiter {
        rtc,
        rtc_t0,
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
                    tokio::time::sleep(Duration::from_secs(8)).await;
                    if stop_flag.load(Ordering::Relaxed) {
                        break;
                    }
                    let req = build_stun_binding_request(*b"PearLinkKeep");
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
            self.rtc_t0,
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
    let rtc_t0 = Instant::now();
    let mut rtc = build_rtc(rtc_t0);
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
        rtc_t0,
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
            self.rtc_t0,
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

fn is_private_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_private() || v4.is_loopback() || v4.is_link_local(),
        IpAddr::V6(v6) => v6.is_loopback() || v6.is_unicast_link_local(),
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_str0m_until_open(
    mut rtc: Rtc,
    rtc_t0: Instant,
    initial_cid: Option<ChannelId>,
    std_socket: StdUdpSocket,
    stun_addrs: Vec<SocketAddr>,
    local_sdp: String,
    remote_sdp: String,
    ice_gather_secs: f64,
    sas_code: String,
) -> Result<Str0mSession> {
    drain_stale_udp(&std_socket);
    std_socket.set_nonblocking(false)?;
    let local_addr = std_socket.local_addr()?;

    let (cmd_tx, mut cmd_rx) = mpsc::channel::<Cmd>(128);
    let (msg_tx, msg_rx) = mpsc::channel::<LinkMessage>(RECV_CHANNEL_CAP);
    let (open_tx, mut open_rx) = tokio::sync::oneshot::channel::<Result<String>>();
    let (closed_tx, closed_rx) = tokio::sync::oneshot::channel::<()>();
    let ice_final_state = Arc::new(Mutex::new("New".to_string()));
    let ice_state_ref = ice_final_state.clone();
    let counters = Arc::new(UdpCounters::default());
    let ctr = counters.clone();

    std::thread::spawn(move || {
        let loop_start = Instant::now();
        let mut open_tx = Some(open_tx);
        let mut active_cid = initial_cid;
        let mut channel_open = false;
        let mut pending_writes: std::collections::VecDeque<(bool, Vec<u8>)> =
            std::collections::VecDeque::new();
        let mut recv_buf = vec![0u8; 65536];
        let mut last_peer_addr: Option<SocketAddr> = None;
        let mut closing = false;
        let mut close_deadline: Option<Instant> = None;
        let mut last_stun_keepalive = Instant::now();

        loop {
            if !rtc.is_alive() {
                if let Some(tx) = open_tx.take() {
                    let _ = tx.send(Err(anyhow::anyhow!(
                        "Connessione chiusa ({}).",
                        ctr.summary()
                    )));
                }
                break;
            }

            while pending_writes.len() < 64 {
                let Ok(cmd) = cmd_rx.try_recv() else { break };
                match cmd {
                    Cmd::SendText(txt) => pending_writes.push_back((false, txt.into_bytes())),
                    Cmd::SendBinary(bin) => pending_writes.push_back((true, bin)),
                    Cmd::Close => {
                        closing = true;
                        break;
                    }
                }
            }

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

            let next_timeout = loop {
                match rtc.poll_output() {
                    Ok(Output::Transmit(t)) => {
                        match std_socket.send_to(&t.contents, t.destination) {
                            Ok(_) => {
                                if is_private_ip(t.destination.ip()) {
                                    ctr.tx_priv.fetch_add(1, Ordering::Relaxed);
                                } else {
                                    ctr.tx_pub.fetch_add(1, Ordering::Relaxed);
                                }
                            }
                            Err(_) => {
                                ctr.tx_err.fetch_add(1, Ordering::Relaxed);
                            }
                        }
                    }
                    Ok(Output::Timeout(t)) => break t,
                    Ok(Output::Event(evt)) => match evt {
                        Event::IceConnectionStateChange(st) => {
                            if let Ok(mut g) = ice_state_ref.try_lock() {
                                *g = format!("{st:?}");
                            }
                            if st == IceConnectionState::Disconnected {
                                if let Some(tx) = open_tx.take() {
                                    let _ = tx.send(Err(anyhow::anyhow!(
                                        "Connessione ICE persa ({}).",
                                        ctr.summary()
                                    )));
                                }
                                rtc.disconnect();
                                break rtc_t0 + loop_start.elapsed();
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
                            if msg_tx.blocking_send(item).is_err() {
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
                            let _ = tx.send(Err(anyhow::anyhow!(
                                "Errore motore str0m: {e} ({})",
                                ctr.summary()
                            )));
                        }
                        rtc.disconnect();
                        break rtc_t0 + loop_start.elapsed();
                    }
                }
            };

            if closing && pending_writes.is_empty() {
                let deadline = close_deadline.get_or_insert_with(|| Instant::now() + Duration::from_millis(500));
                if Instant::now() >= *deadline {
                    rtc.disconnect();
                    break;
                }
            }

            if !channel_open && last_stun_keepalive.elapsed() >= Duration::from_secs(8) {
                if let Some(addr) = stun_addrs.first() {
                    let req = build_stun_binding_request(*b"PearLinkKeep");
                    let _ = std_socket.send_to(&req, addr);
                }
                last_stun_keepalive = Instant::now();
            }

            let rtc_now = rtc_t0 + loop_start.elapsed();
            let wait_dur = next_timeout
                .saturating_duration_since(rtc_now)
                .clamp(Duration::from_millis(2), Duration::from_millis(15));
            let _ = std_socket.set_read_timeout(Some(wait_dur));

            match std_socket.recv_from(&mut recv_buf) {
                Ok((n, source)) => {
                    if !stun_addrs.contains(&source) {
                        ctr.rx_ok.fetch_add(1, Ordering::Relaxed);
                        let recv_now = rtc_t0 + loop_start.elapsed();
                        if let Ok(contents) = recv_buf[..n].try_into() {
                            let input = Input::Receive(
                                recv_now,
                                Receive {
                                    proto: Protocol::Udp,
                                    source,
                                    destination: local_addr,
                                    contents,
                                },
                            );
                            if rtc.accepts(&input) {
                                ctr.rx_acc.fetch_add(1, Ordering::Relaxed);
                                last_peer_addr = Some(source);
                                let _ = rtc.handle_input(input);
                            }
                        }
                    }
                }
                Err(e)
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) => {}
                Err(_) => {
                    ctr.rx_err.fetch_add(1, Ordering::Relaxed);
                }
            }

            let _ = rtc.handle_input(Input::Timeout(rtc_t0 + loop_start.elapsed()));
        }
        let _ = closed_tx.send(());
    });

    let wait_start = Instant::now();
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
                        "Impossibile stabilire una connessione diretta con questa rete ({}). Prova un'altra rete o verifica il firewall.",
                        counters.summary()
                    );
                }
                use std::io::Write;
                print!(
                    "\r[attesa {secs:2}s/{}s] {}   ",
                    CONNECT_TIMEOUT.as_secs(),
                    counters.summary()
                );
                let _ = std::io::stdout().flush();
            }
        }
    };

    Ok(Str0mSession {
        cmd_tx,
        rx: Arc::new(Mutex::new(msg_rx)),
        closed_rx: Arc::new(Mutex::new(Some(closed_rx))),
        local_sdp,
        remote_sdp,
        ice_gather_secs,
        sas_code,
        selected_pair_type,
        ice_final_state,
        counters,
    })
}

fn classify_peer_addr(addr: Option<SocketAddr>) -> String {
    match addr.map(|a| a.ip()) {
        Some(ip) if is_private_ip(ip) => "Diretta (stessa rete)".to_string(),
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
            ice_final_state: format!("{state} ({})", self.counters.summary()),
        }
    }

    pub async fn close(&self) {
        let _ = self.cmd_tx.send(Cmd::Close).await;
        if let Some(rx) = self.closed_rx.lock().await.take() {
            let _ = tokio::time::timeout(Duration::from_secs(2), rx).await;
        }
    }
}
