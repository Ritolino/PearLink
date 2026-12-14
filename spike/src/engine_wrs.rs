use anyhow::{bail, Context, Result};
use bytes::BytesMut;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, Mutex};
use webrtc::data_channel::{DataChannel, DataChannelEvent};
use webrtc::peer_connection::{
    PeerConnection, PeerConnectionBuilder, PeerConnectionEventHandler, RTCConfigurationBuilder,
    RTCIceCandidateType, RTCIceConnectionState, RTCIceGatheringState, RTCIceServer,
    RTCPeerConnectionState, RTCSessionDescription, RTCStatsReportEntry, SettingEngine,
    SettingEngineBuilder, StatsSelector,
};
use webrtc::runtime::default_runtime;

use crate::code::{compute_sas, encode_code, CodeKind};
use crate::report::CandidateCounts;

pub const ENGINE_ID: &str = "wrs";
pub const SEND_BUFFER_LIMIT: usize = 4 * 1024 * 1024;
pub const LOW_WATER_MARK: u32 = 512 * 1024;
pub const RECV_CHANNEL_CAP: usize = 64;
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
pub const GATHER_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Debug)]
pub enum LinkMessage {
    Text(String),
    Binary(Vec<u8>),
}

pub struct LinkDiagnostics {
    pub ice_gather_secs: f64,
    pub local_sdp: String,
    pub remote_sdp: String,
    pub local_candidates: CandidateCounts,
    pub remote_candidates: CandidateCounts,
    pub sas_code: String,
    pub selected_pair_type: String,
    pub ice_final_state: String,
}

pub struct WrsSession {
    pc: Arc<dyn PeerConnection>,
    dc: Arc<dyn DataChannel>,
    rx: Mutex<mpsc::Receiver<LinkMessage>>,
    state_rx: Mutex<tokio::sync::watch::Receiver<RTCPeerConnectionState>>,
    ice_state_rx: tokio::sync::watch::Receiver<RTCIceConnectionState>,
    pub local_sdp: String,
    pub remote_sdp: String,
    pub ice_gather_secs: f64,
    pub sas_code: String,
}

struct SessionHandler {
    gather_tx: tokio::sync::Notify,
    state_tx: tokio::sync::watch::Sender<RTCPeerConnectionState>,
    ice_state_tx: tokio::sync::watch::Sender<RTCIceConnectionState>,
    dc_tx: std::sync::Mutex<Option<tokio::sync::oneshot::Sender<Arc<dyn DataChannel>>>>,
}

#[async_trait::async_trait]
impl PeerConnectionEventHandler for SessionHandler {
    async fn on_ice_gathering_state_change(&self, state: RTCIceGatheringState) {
        if state == RTCIceGatheringState::Complete {
            self.gather_tx.notify_one();
        }
    }

    async fn on_ice_connection_state_change(&self, state: RTCIceConnectionState) {
        let _ = self.ice_state_tx.send(state);
    }

    async fn on_connection_state_change(&self, state: RTCPeerConnectionState) {
        let _ = self.state_tx.send(state);
    }

    async fn on_data_channel(&self, data_channel: Arc<dyn DataChannel>) {
        if let Ok(mut guard) = self.dc_tx.lock() {
            if let Some(tx) = guard.take() {
                let _ = tx.send(data_channel);
            }
        }
    }
}

fn build_config(use_stun: bool) -> webrtc::peer_connection::RTCConfiguration {
    if use_stun {
        RTCConfigurationBuilder::new()
            .with_ice_servers(vec![
                RTCIceServer {
                    urls: vec!["stun:stun.l.google.com:19302".to_string()],
                    ..Default::default()
                },
                RTCIceServer {
                    urls: vec!["stun:stun.cloudflare.com:3478".to_string()],
                    ..Default::default()
                },
            ])
            .build()
    } else {
        RTCConfigurationBuilder::new().build()
    }
}

fn udp_addrs(use_stun: bool) -> Vec<String> {
    if use_stun {
        vec!["0.0.0.0:0".to_string()]
    } else {
        vec!["0.0.0.0:0".to_string(), "127.0.0.1:0".to_string()]
    }
}

fn build_setting_engine() -> SettingEngine {
    // Manual 2-code signaling can take 30-60s over chat: keep ICE probing alive
    // long enough for the sender to paste the answer and start responding.
    SettingEngineBuilder::new()
        .with_ice_timeouts(
            Some(Duration::from_secs(15)),
            Some(Duration::from_secs(90)),
            Some(Duration::from_secs(2)),
        )
        .with_ice_connection_attempts(
            Some(Duration::from_millis(500)),
            Some(240),
        )
        .build()
}

pub struct OfferWaiter {
    pc: Arc<dyn PeerConnection>,
    dc: Arc<dyn DataChannel>,
    state_rx: tokio::sync::watch::Receiver<RTCPeerConnectionState>,
    ice_state_rx: tokio::sync::watch::Receiver<RTCIceConnectionState>,
    pub offer_code: String,
    pub local_sdp: String,
    pub ice_gather_secs: f64,
}

pub async fn create_offer_session(use_stun: bool) -> Result<OfferWaiter> {
    let runtime = default_runtime().context("Impossibile inizializzare il runtime async")?;
    let (state_tx, state_rx) = tokio::sync::watch::channel(RTCPeerConnectionState::New);
    let (ice_state_tx, ice_state_rx) = tokio::sync::watch::channel(RTCIceConnectionState::New);
    let handler = Arc::new(SessionHandler {
        gather_tx: tokio::sync::Notify::new(),
        state_tx,
        ice_state_tx,
        dc_tx: std::sync::Mutex::new(None),
    });

    let pc_impl = PeerConnectionBuilder::new()
        .with_configuration(build_config(use_stun))
        .with_setting_engine(build_setting_engine())
        .with_handler(handler.clone())
        .with_runtime(runtime)
        .with_udp_addrs(udp_addrs(use_stun))
        .with_data_channel_send_buffer_limit(SEND_BUFFER_LIMIT)
        .build()
        .await
        .context("Errore nella creazione della connessione P2P")?;
    let pc: Arc<dyn PeerConnection> = Arc::new(pc_impl);

    let dc = pc
        .create_data_channel("peralink", None)
        .await
        .context("Errore nella creazione del canale dati")?;
    let _ = dc.set_buffered_amount_low_threshold(LOW_WATER_MARK).await;
    let _ = dc
        .set_buffered_amount_high_threshold(SEND_BUFFER_LIMIT as u32)
        .await;

    let gather_start = Instant::now();
    let offer = pc
        .create_offer(None)
        .await
        .context("Impossibile creare l'offerta di connessione")?;
    let notified = handler.gather_tx.notified();
    pc.set_local_description(offer).await?;

    let _ = tokio::time::timeout(GATHER_TIMEOUT, notified).await;
    let ice_gather_secs = gather_start.elapsed().as_secs_f64();

    let local_desc = pc
        .local_description()
        .await
        .context("Descrizione locale mancante dopo la raccolta ICE")?;
    let offer_code = encode_code(ENGINE_ID, CodeKind::Offer, &local_desc.sdp)?;

    Ok(OfferWaiter {
        pc,
        dc,
        state_rx,
        ice_state_rx,
        offer_code,
        local_sdp: local_desc.sdp,
        ice_gather_secs,
    })
}

impl OfferWaiter {
    pub async fn connect_with_answer(mut self, answer_sdp_str: &str) -> Result<WrsSession> {
        let answer_desc = RTCSessionDescription::answer(answer_sdp_str.to_string())
            .context("Codice di risposta non valido per WebRTC")?;
        self.pc
            .set_remote_description(answer_desc)
            .await
            .context("Impossibile applicare il codice di risposta")?;

        let (msg_tx, msg_rx) = mpsc::channel(RECV_CHANNEL_CAP);
        let (open_tx, open_rx) = tokio::sync::oneshot::channel::<()>();
        spawn_dc_pump(self.dc.clone(), msg_tx, Some(open_tx));

        wait_connected_or_timeout(open_rx, &mut self.state_rx, &mut self.ice_state_rx).await?;

        let sas_code = compute_sas(&self.local_sdp, answer_sdp_str)
            .unwrap_or_else(|| "??-??-??".to_string());

        Ok(WrsSession {
            pc: self.pc,
            dc: self.dc,
            rx: Mutex::new(msg_rx),
            state_rx: Mutex::new(self.state_rx),
            ice_state_rx: self.ice_state_rx,
            local_sdp: self.local_sdp,
            remote_sdp: answer_sdp_str.to_string(),
            ice_gather_secs: self.ice_gather_secs,
            sas_code,
        })
    }

    pub async fn close(self) {
        let _ = self.pc.close().await;
    }
}

pub struct AnswerWaiter {
    pc: Arc<dyn PeerConnection>,
    dc_rx: tokio::sync::oneshot::Receiver<Arc<dyn DataChannel>>,
    state_rx: tokio::sync::watch::Receiver<RTCPeerConnectionState>,
    ice_state_rx: tokio::sync::watch::Receiver<RTCIceConnectionState>,
    pub answer_code: String,
    pub local_sdp: String,
    pub remote_sdp: String,
    pub ice_gather_secs: f64,
}

pub async fn create_answer_session(offer_sdp_str: &str, use_stun: bool) -> Result<AnswerWaiter> {
    let runtime = default_runtime().context("Impossibile inizializzare il runtime async")?;
    let (state_tx, state_rx) = tokio::sync::watch::channel(RTCPeerConnectionState::New);
    let (ice_state_tx, ice_state_rx) = tokio::sync::watch::channel(RTCIceConnectionState::New);
    let (dc_tx, dc_rx) = tokio::sync::oneshot::channel();

    let handler = Arc::new(SessionHandler {
        gather_tx: tokio::sync::Notify::new(),
        state_tx,
        ice_state_tx,
        dc_tx: std::sync::Mutex::new(Some(dc_tx)),
    });

    let pc_impl = PeerConnectionBuilder::new()
        .with_configuration(build_config(use_stun))
        .with_setting_engine(build_setting_engine())
        .with_handler(handler.clone())
        .with_runtime(runtime)
        .with_udp_addrs(udp_addrs(use_stun))
        .with_data_channel_send_buffer_limit(SEND_BUFFER_LIMIT)
        .build()
        .await
        .context("Errore nella creazione della connessione P2P")?;
    let pc: Arc<dyn PeerConnection> = Arc::new(pc_impl);

    let offer_desc = RTCSessionDescription::offer(offer_sdp_str.to_string())
        .context("Codice di connessione non valido per WebRTC")?;
    pc.set_remote_description(offer_desc)
        .await
        .context("Impossibile applicare il codice di connessione")?;

    let gather_start = Instant::now();
    let answer = pc
        .create_answer(None)
        .await
        .context("Impossibile creare la risposta di connessione")?;
    let notified = handler.gather_tx.notified();
    pc.set_local_description(answer).await?;

    let _ = tokio::time::timeout(GATHER_TIMEOUT, notified).await;
    let ice_gather_secs = gather_start.elapsed().as_secs_f64();

    let local_desc = pc
        .local_description()
        .await
        .context("Descrizione locale mancante dopo la raccolta ICE")?;
    let answer_code = encode_code(ENGINE_ID, CodeKind::Answer, &local_desc.sdp)?;

    Ok(AnswerWaiter {
        pc,
        dc_rx,
        state_rx,
        ice_state_rx,
        answer_code,
        local_sdp: local_desc.sdp,
        remote_sdp: offer_sdp_str.to_string(),
        ice_gather_secs,
    })
}

impl AnswerWaiter {
    pub async fn wait_connected(mut self) -> Result<WrsSession> {
        let dc = tokio::time::timeout(CONNECT_TIMEOUT, async {
            loop {
                tokio::select! {
                    res = &mut self.dc_rx => {
                        return res.map_err(|_| anyhow::anyhow!("Canale dati chiuso prima dell'apertura"));
                    }
                    changed = self.state_rx.changed() => {
                        if changed.is_ok() && *self.state_rx.borrow() == RTCPeerConnectionState::Failed {
                            bail!("Connessione ICE/DTLS fallita.");
                        }
                    }
                    changed = self.ice_state_rx.changed() => {
                        if changed.is_ok() && *self.ice_state_rx.borrow() == RTCIceConnectionState::Failed {
                            bail!("Connessione ICE fallita.");
                        }
                    }
                }
            }
        })
        .await
        .map_err(|_| anyhow::anyhow!(timeout_error_msg()))??;

        let (msg_tx, msg_rx) = mpsc::channel(RECV_CHANNEL_CAP);
        let (open_tx, open_rx) = tokio::sync::oneshot::channel::<()>();
        spawn_dc_pump(dc.clone(), msg_tx, Some(open_tx));

        wait_connected_or_timeout(open_rx, &mut self.state_rx, &mut self.ice_state_rx).await?;

        let sas_code = compute_sas(&self.local_sdp, &self.remote_sdp)
            .unwrap_or_else(|| "??-??-??".to_string());

        Ok(WrsSession {
            pc: self.pc,
            dc,
            rx: Mutex::new(msg_rx),
            state_rx: Mutex::new(self.state_rx),
            ice_state_rx: self.ice_state_rx,
            local_sdp: self.local_sdp,
            remote_sdp: self.remote_sdp,
            ice_gather_secs: self.ice_gather_secs,
            sas_code,
        })
    }

    pub async fn close(self) {
        let _ = self.pc.close().await;
    }
}

pub fn timeout_error_msg() -> &'static str {
    "Impossibile stabilire una connessione diretta con questa rete. Prova un'altra rete (es. hotspot del telefono) o verifica il firewall."
}

async fn wait_connected_or_timeout(
    mut open_rx: tokio::sync::oneshot::Receiver<()>,
    state_rx: &mut tokio::sync::watch::Receiver<RTCPeerConnectionState>,
    ice_state_rx: &mut tokio::sync::watch::Receiver<RTCIceConnectionState>,
) -> Result<()> {
    tokio::time::timeout(CONNECT_TIMEOUT, async {
        loop {
            tokio::select! {
                res = &mut open_rx => {
                    return res.map_err(|_| anyhow::anyhow!(timeout_error_msg()));
                }
                changed = state_rx.changed() => {
                    if changed.is_ok() && *state_rx.borrow() == RTCPeerConnectionState::Failed {
                        bail!("{}", timeout_error_msg());
                    }
                }
                changed = ice_state_rx.changed() => {
                    if changed.is_ok() && *ice_state_rx.borrow() == RTCIceConnectionState::Failed {
                        bail!("{}", timeout_error_msg());
                    }
                }
            }
        }
    })
    .await
    .map_err(|_| anyhow::anyhow!(timeout_error_msg()))?
}

fn spawn_dc_pump(
    dc: Arc<dyn DataChannel>,
    tx: mpsc::Sender<LinkMessage>,
    mut open_tx: Option<tokio::sync::oneshot::Sender<()>>,
) {
    tokio::spawn(async move {
        // Handle case where channel is already open before poll() sees OnOpen.
        if let Ok(state) = dc.ready_state().await {
            if state == webrtc::data_channel::RTCDataChannelState::Open {
                if let Some(otx) = open_tx.take() {
                    let _ = otx.send(());
                }
            }
        }
        while let Some(evt) = dc.poll().await {
            match evt {
                DataChannelEvent::OnOpen => {
                    if let Some(otx) = open_tx.take() {
                        let _ = otx.send(());
                    }
                }
                DataChannelEvent::OnMessage(msg) => {
                    let item = if msg.is_string {
                        LinkMessage::Text(String::from_utf8_lossy(&msg.data).to_string())
                    } else {
                        LinkMessage::Binary(msg.data.to_vec())
                    };
                    if tx.send(item).await.is_err() {
                        break;
                    }
                }
                DataChannelEvent::OnClose | DataChannelEvent::OnError => {
                    break;
                }
                _ => {}
            }
        }
    });
}

impl WrsSession {
    pub async fn send_text(&self, text: &str) -> Result<()> {
        self.dc.send_text(text).await.map_err(Into::into)
    }

    pub async fn send_chunk(&self, data: &[u8]) -> Result<()> {
        self.dc
            .send(BytesMut::from(data))
            .await
            .map_err(Into::into)
    }

    pub async fn recv(&self) -> Option<LinkMessage> {
        let mut rx = self.rx.lock().await;
        rx.recv().await
    }

    pub async fn inspect_connection(&self) -> (String, String) {
        let stats = self.pc.get_stats(Instant::now(), StatsSelector::None).await;
        let mut local_types: HashMap<String, RTCIceCandidateType> = HashMap::new();
        let mut remote_types: HashMap<String, RTCIceCandidateType> = HashMap::new();

        for entry in stats.iter() {
            match entry {
                RTCStatsReportEntry::LocalCandidate(c) => {
                    local_types.insert(c.stats.id.clone(), c.candidate_type);
                }
                RTCStatsReportEntry::RemoteCandidate(c) => {
                    remote_types.insert(c.stats.id.clone(), c.candidate_type);
                }
                _ => {}
            }
        }

        let selected_id = stats
            .transport()
            .map(|t| t.selected_candidate_pair_id.clone())
            .filter(|id| !id.is_empty());

        let selected_pair = selected_id
            .as_deref()
            .and_then(|id| stats.candidate_pairs().find(|p| p.stats.id == id))
            .or_else(|| stats.candidate_pairs().find(|p| p.nominated))
            .or_else(|| {
                stats
                    .candidate_pairs()
                    .find(|p| p.bytes_sent > 0 || p.bytes_received > 0)
            })
            .or_else(|| {
                stats
                    .candidate_pairs()
                    .find(|p| p.responses_received > 0 || p.responses_sent > 0)
            });

        let pair_label = match selected_pair {
            Some(pair) => {
                let lt = local_types.get(&pair.local_candidate_id).copied();
                let rt = remote_types.get(&pair.remote_candidate_id).copied();
                classify_pair(lt, rt)
            }
            None => "Sconosciuta (statistiche non disponibili)".to_string(),
        };

        let conn_state = format!(
            "PC={:?}, ICE={:?}",
            *self.state_rx.lock().await.borrow(),
            *self.ice_state_rx.borrow()
        );
        (pair_label, conn_state)
    }

    pub async fn diagnostics(&self) -> LinkDiagnostics {
        let (selected_pair_type, ice_final_state) = self.inspect_connection().await;
        LinkDiagnostics {
            ice_gather_secs: self.ice_gather_secs,
            local_sdp: self.local_sdp.clone(),
            remote_sdp: self.remote_sdp.clone(),
            local_candidates: CandidateCounts::from_sdp(&self.local_sdp),
            remote_candidates: CandidateCounts::from_sdp(&self.remote_sdp),
            sas_code: self.sas_code.clone(),
            selected_pair_type,
            ice_final_state,
        }
    }

    pub async fn close(&self) {
        let _ = self.dc.close().await;
        let _ = self.pc.close().await;
    }
}

fn classify_pair(
    local: Option<RTCIceCandidateType>,
    remote: Option<RTCIceCandidateType>,
) -> String {
    match (local, remote) {
        (Some(RTCIceCandidateType::Relay), _) | (_, Some(RTCIceCandidateType::Relay)) => {
            "RELAY (non previsto)".to_string()
        }
        (Some(RTCIceCandidateType::Host), Some(RTCIceCandidateType::Host)) => {
            "Diretta (stessa rete)".to_string()
        }
        (Some(l), Some(r))
            if matches!(
                l,
                RTCIceCandidateType::Srflx | RTCIceCandidateType::Prflx | RTCIceCandidateType::Host
            ) && matches!(
                r,
                RTCIceCandidateType::Srflx | RTCIceCandidateType::Prflx | RTCIceCandidateType::Host
            ) =>
        {
            "Diretta via Internet".to_string()
        }
        _ => "Sconosciuta".to_string(),
    }
}
