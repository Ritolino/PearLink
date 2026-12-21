use crate::config::{MAX_CHUNK_SIZE, MIN_CHUNK_SIZE};
use crate::storage::manifest::{
    compute_quick_sig, find_resumable_dest, manifest_path, save_manifest_async, TransferManifest,
    MANIFEST_VERSION,
};
use crate::storage::{available_disk_bytes, part_path, sanitize_filename, unique_dest_path};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use thiserror::Error;
use tokio::fs::{File, OpenOptions};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt, BufReader, BufWriter};
use tokio::sync::Notify;

#[derive(Debug, Default)]
pub struct TransferControl {
    paused: AtomicBool,
    remote_paused: AtomicBool,
    cancelled: AtomicBool,
    notify: Notify,
    local_pause_notify: Notify,
}

impl TransferControl {
    pub fn pause(&self) {
        self.paused.store(true, Ordering::SeqCst);
        self.local_pause_notify.notify_waiters();
    }

    pub fn resume(&self) {
        self.paused.store(false, Ordering::SeqCst);
        self.notify.notify_waiters();
        self.local_pause_notify.notify_waiters();
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        self.paused.store(false, Ordering::SeqCst);
        self.notify.notify_waiters();
        self.local_pause_notify.notify_waiters();
    }

    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::SeqCst)
    }

    pub fn set_remote_paused(&self, paused: bool) {
        self.remote_paused.store(paused, Ordering::SeqCst);
    }

    pub fn is_remote_paused(&self) -> bool {
        self.remote_paused.load(Ordering::SeqCst)
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    pub async fn wait_if_paused(&self) {
        while self.is_paused() && !self.is_cancelled() {
            self.notify.notified().await;
        }
    }

    pub async fn wait_local_pause_change(&self) {
        self.local_pause_notify.notified().await;
    }

    pub async fn wait_cancelled(&self) {
        while !self.is_cancelled() {
            self.notify.notified().await;
        }
    }
}

pub const PROTOCOL_VERSION: u8 = 1;
pub const FRAME_CONTROL: u8 = 0x01;
pub const FRAME_CHUNK: u8 = 0x02;
pub const CHUNK_HEADER_LEN: usize = 16 + 8 + 8 + 4;
pub const MAX_FRAME_LEN: usize = CHUNK_HEADER_LEN + MAX_CHUNK_SIZE;
const MANIFEST_SYNC_INTERVAL: Duration = Duration::from_secs(5);

#[derive(Debug, Error)]
pub enum TransferError {
    #[error("File I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Transport error: {0}")]
    Transport(String),
    #[error("Invalid protocol message.")]
    InvalidProtocol,
    #[error("Transfer declined by receiver.")]
    Rejected,
    #[error("Insufficient disk space (required {required} bytes, available {available} bytes).")]
    InsufficientSpace { required: u64, available: u64 },
    #[error("SHA-256 integrity check failed; partial file kept at {0}")]
    IntegrityMismatch(PathBuf),
    #[error("Invalid chunk sequence or size received.")]
    InvalidChunkSequence,
    #[error("Transfer cancelled.")]
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "lowercase")]
pub enum ControlMsg {
    OfferMeta {
        v: u8,
        transfer_id: [u8; 16],
        name: String,
        size: u64,
        chunk_size: usize,
        #[serde(default)]
        quick_sig: String,
        #[serde(default)]
        nickname: String,
    },
    Accept,
    ResumeVerifying {
        resume_offset: u64,
    },
    AcceptResume {
        resume_offset: u64,
        prefix_sha256: String,
    },
    ResumeConfirmed {
        ok: bool,
    },
    Reject,
    Done {
        sha256: String,
    },
    Verified {
        ok: bool,
    },
}

pub trait TransportLink: Send {
    fn send_frame<'a>(
        &'a mut self,
        kind: u8,
        payload: &'a [u8],
    ) -> Pin<Box<dyn Future<Output = Result<(), TransferError>> + Send + 'a>>;

    fn recv_frame<'a>(
        &'a mut self,
    ) -> Pin<Box<dyn Future<Output = Result<Option<(u8, Vec<u8>)>, TransferError>> + Send + 'a>>;
}

#[derive(Debug, Clone)]
pub struct TransferSummary {
    pub transfer_id: [u8; 16],
    pub bytes_transferred: u64,
    pub bytes_sent_this_session: u64,
    pub resumed_from: u64,
    pub duration_secs: f64,
    pub avg_mb_per_sec: f64,
    pub sha256_hex: String,
    pub saved_path: Option<PathBuf>,
}

#[derive(Debug, Clone)]
pub struct IncomingOffer {
    pub transfer_id: [u8; 16],
    pub sanitized_name: String,
    pub size: u64,
    pub chunk_size: usize,
    pub peer_nickname: String,
    pub resumable_offset: Option<u64>,
}

pub fn generate_transfer_id(file_name: &str, size: u64) -> [u8; 16] {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let mut h = Sha256::new();
    h.update(nanos.to_le_bytes());
    h.update(std::process::id().to_le_bytes());
    h.update(file_name.as_bytes());
    h.update(size.to_le_bytes());
    let digest = h.finalize();
    let mut id = [0u8; 16];
    id.copy_from_slice(&digest[..16]);
    id
}

pub fn encode_chunk_frame(
    transfer_id: &[u8; 16],
    chunk_index: u64,
    offset: u64,
    data: &[u8],
    out: &mut Vec<u8>,
) {
    out.clear();
    out.reserve(CHUNK_HEADER_LEN + data.len());
    out.extend_from_slice(transfer_id);
    out.extend_from_slice(&chunk_index.to_be_bytes());
    out.extend_from_slice(&offset.to_be_bytes());
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(data);
}

pub fn decode_chunk_frame(frame: &[u8]) -> Result<([u8; 16], u64, u64, &[u8]), TransferError> {
    if frame.len() < CHUNK_HEADER_LEN {
        return Err(TransferError::InvalidProtocol);
    }
    let mut tid = [0u8; 16];
    tid.copy_from_slice(&frame[0..16]);
    let chunk_index = u64::from_be_bytes(frame[16..24].try_into().unwrap());
    let offset = u64::from_be_bytes(frame[24..32].try_into().unwrap());
    let len = u32::from_be_bytes(frame[32..36].try_into().unwrap()) as usize;
    let payload = &frame[36..];
    if payload.len() != len {
        return Err(TransferError::InvalidProtocol);
    }
    Ok((tid, chunk_index, offset, payload))
}

fn bytes_to_hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(s, "{b:02x}");
    }
    s
}

async fn hash_prefix_blocking<V>(
    path: PathBuf,
    len: u64,
    ctrl: &TransferControl,
    mut on_verify: V,
) -> Result<Sha256, TransferError>
where
    V: FnMut(u64, u64),
{
    let cancel_flag = Arc::new(AtomicBool::new(false));
    let cancel_worker = cancel_flag.clone();
    let progress_bytes = Arc::new(AtomicU64::new(0));
    let progress_worker = progress_bytes.clone();

    on_verify(0, len);

    let mut handle = tokio::task::spawn_blocking(move || -> Result<Sha256, TransferError> {
        use std::io::Read;
        let mut f = std::fs::File::open(&path)?;
        let mut hasher = Sha256::new();
        let mut buf = vec![0u8; 4 * 1024 * 1024];
        let mut rem = len;
        let mut done: u64 = 0;

        while rem > 0 {
            if cancel_worker.load(Ordering::Relaxed) {
                return Err(TransferError::Cancelled);
            }
            let to_read = (rem as usize).min(buf.len());
            let n = f.read(&mut buf[..to_read])?;
            if n == 0 {
                return Err(TransferError::InvalidChunkSequence);
            }
            hasher.update(&buf[..n]);
            rem -= n as u64;
            done += n as u64;
            progress_worker.store(done, Ordering::Relaxed);
        }
        Ok(hasher)
    });

    let mut ticker = tokio::time::interval(Duration::from_millis(120));
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    loop {
        tokio::select! {
            res = &mut handle => {
                let hasher = res.map_err(|e| TransferError::Transport(e.to_string()))??;
                on_verify(len, len);
                return Ok(hasher);
            }
            _ = ctrl.wait_cancelled() => {
                cancel_flag.store(true, Ordering::Relaxed);
                return Err(TransferError::Cancelled);
            }
            _ = ticker.tick() => {
                on_verify(progress_bytes.load(Ordering::Relaxed), len);
            }
        }
    }
}

async fn send_control<L: TransportLink>(link: &mut L, msg: &ControlMsg) -> Result<(), TransferError> {
    let json = serde_json::to_vec(msg).map_err(|_| TransferError::InvalidProtocol)?;
    link.send_frame(FRAME_CONTROL, &json).await
}

async fn recv_control<L: TransportLink>(link: &mut L) -> Result<ControlMsg, TransferError> {
    match link.recv_frame().await? {
        Some((FRAME_CONTROL, data)) => {
            serde_json::from_slice(&data).map_err(|_| TransferError::InvalidProtocol)
        }
        _ => Err(TransferError::InvalidProtocol),
    }
}

pub async fn send_file<L, P>(
    link: &mut L,
    path: &Path,
    chunk_size: usize,
    nickname: &str,
    on_progress: P,
) -> Result<TransferSummary, TransferError>
where
    L: TransportLink,
    P: FnMut(u64, u64),
{
    let ctrl = TransferControl::default();
    send_file_with_control(link, path, chunk_size, nickname, &ctrl, on_progress).await
}

pub async fn send_file_with_control<L, P>(
    link: &mut L,
    path: &Path,
    chunk_size: usize,
    nickname: &str,
    ctrl: &TransferControl,
    on_progress: P,
) -> Result<TransferSummary, TransferError>
where
    L: TransportLink,
    P: FnMut(u64, u64),
{
    send_file_with_verify(link, path, chunk_size, nickname, ctrl, |_, _| {}, on_progress).await
}

pub async fn send_file_with_verify<L, V, P>(
    link: &mut L,
    path: &Path,
    chunk_size: usize,
    nickname: &str,
    ctrl: &TransferControl,
    mut on_verify: V,
    mut on_progress: P,
) -> Result<TransferSummary, TransferError>
where
    L: TransportLink,
    V: FnMut(u64, u64),
    P: FnMut(u64, u64),
{
    let meta = tokio::fs::metadata(path).await?;
    if !meta.is_file() {
        return Err(TransferError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "Il percorso selezionato non è un file",
        )));
    }
    let total_size = meta.len();
    let file_name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("file.bin")
        .to_string();
    let chunk_size = chunk_size.clamp(MIN_CHUNK_SIZE, MAX_CHUNK_SIZE);
    let transfer_id = generate_transfer_id(&file_name, total_size);
    let quick_sig = compute_quick_sig(path, &file_name, total_size)?;

    send_control(
        link,
        &ControlMsg::OfferMeta {
            v: PROTOCOL_VERSION,
            transfer_id,
            name: file_name,
            size: total_size,
            chunk_size,
            quick_sig,
            nickname: nickname.to_string(),
        },
    )
    .await?;

    let mut file = File::open(path).await?;
    let mut read_buf = vec![0u8; chunk_size];
    let mut hasher = Sha256::new();
    let mut offset: u64 = 0;
    let mut chunk_index: u64 = 0;
    let mut resumed_from: u64 = 0;

    let mut initial_ctrl = tokio::select! {
        _ = ctrl.wait_cancelled() => return Err(TransferError::Cancelled),
        res = recv_control(link) => res?,
    };
    let mut precomputed_hash: Option<(u64, Sha256, String)> = None;
    if let ControlMsg::ResumeVerifying { resume_offset } = initial_ctrl {
        let valid_alignment = resume_offset > 0
            && resume_offset < total_size
            && resume_offset % (chunk_size as u64) == 0;
        if valid_alignment {
            let prefix_hasher =
                hash_prefix_blocking(path.to_path_buf(), resume_offset, ctrl, &mut on_verify)
                    .await?;
            let hex = bytes_to_hex(&prefix_hasher.clone().finalize());
            precomputed_hash = Some((resume_offset, prefix_hasher, hex));
        }
        initial_ctrl = tokio::select! {
            _ = ctrl.wait_cancelled() => return Err(TransferError::Cancelled),
            res = recv_control(link) => res?,
        };
    }

    match initial_ctrl {
        ControlMsg::Accept => {}
        ControlMsg::AcceptResume {
            resume_offset,
            prefix_sha256,
        } => {
            let valid_alignment = resume_offset > 0
                && resume_offset < total_size
                && resume_offset % (chunk_size as u64) == 0;
            if valid_alignment {
                let (prefix_hasher, actual_prefix_hex) = match precomputed_hash {
                    Some((off, h, hex)) if off == resume_offset => (h, hex),
                    _ => {
                        let h = hash_prefix_blocking(
                            path.to_path_buf(),
                            resume_offset,
                            ctrl,
                            &mut on_verify,
                        )
                        .await?;
                        let hex = bytes_to_hex(&h.clone().finalize());
                        (h, hex)
                    }
                };
                if actual_prefix_hex.eq_ignore_ascii_case(&prefix_sha256) {
                    send_control(link, &ControlMsg::ResumeConfirmed { ok: true }).await?;
                    hasher = prefix_hasher;
                    offset = resume_offset;
                    chunk_index = resume_offset / (chunk_size as u64);
                    resumed_from = resume_offset;
                    file.seek(std::io::SeekFrom::Start(offset)).await?;
                    on_progress(offset, total_size);
                } else {
                    send_control(link, &ControlMsg::ResumeConfirmed { ok: false }).await?;
                    file.seek(std::io::SeekFrom::Start(0)).await?;
                }
            } else {
                send_control(link, &ControlMsg::ResumeConfirmed { ok: false }).await?;
                file.seek(std::io::SeekFrom::Start(0)).await?;
            }
        }
        ControlMsg::Reject => return Err(TransferError::Rejected),
        _ => return Err(TransferError::InvalidProtocol),
    }

    let mut reader = BufReader::with_capacity(2 * 1024 * 1024, file);
    let mut frame_buf = Vec::with_capacity(CHUNK_HEADER_LEN + chunk_size);
    let mut session_sent: u64 = 0;
    let start = Instant::now();

    loop {
        if ctrl.is_cancelled() {
            return Err(TransferError::Cancelled);
        }
        ctrl.wait_if_paused().await;
        if ctrl.is_cancelled() {
            return Err(TransferError::Cancelled);
        }
        let n = reader.read(&mut read_buf).await?;
        if n == 0 {
            break;
        }
        hasher.update(&read_buf[..n]);
        encode_chunk_frame(&transfer_id, chunk_index, offset, &read_buf[..n], &mut frame_buf);
        tokio::select! {
            _ = ctrl.wait_cancelled() => return Err(TransferError::Cancelled),
            res = link.send_frame(FRAME_CHUNK, &frame_buf) => res?,
        }
        offset += n as u64;
        session_sent += n as u64;
        chunk_index += 1;
        on_progress(offset, total_size);
    }

    let sha256_hex = bytes_to_hex(&hasher.finalize());
    send_control(
        link,
        &ControlMsg::Done {
            sha256: sha256_hex.clone(),
        },
    )
    .await?;

    let verify_ctrl = tokio::select! {
        _ = ctrl.wait_cancelled() => return Err(TransferError::Cancelled),
        res = recv_control(link) => res?,
    };
    match verify_ctrl {
        ControlMsg::Verified { ok: true } => {}
        ControlMsg::Verified { ok: false } => {
            return Err(TransferError::Transport(
                "Verifica SHA-256 fallita lato destinatario".to_string(),
            ));
        }
        _ => return Err(TransferError::InvalidProtocol),
    }

    let duration_secs = start.elapsed().as_secs_f64().max(0.001);
    let avg_mb_per_sec = (session_sent as f64 / (1024.0 * 1024.0)) / duration_secs;

    Ok(TransferSummary {
        transfer_id,
        bytes_transferred: offset,
        bytes_sent_this_session: session_sent,
        resumed_from,
        duration_secs,
        avg_mb_per_sec,
        sha256_hex,
        saved_path: None,
    })
}

pub async fn receive_file<L, A, P>(
    link: &mut L,
    out_dir: &Path,
    accept_cb: A,
    on_progress: P,
) -> Result<TransferSummary, TransferError>
where
    L: TransportLink,
    A: FnOnce(&IncomingOffer) -> bool,
    P: FnMut(u64, u64),
{
    let ctrl = TransferControl::default();
    receive_file_with_control(link, out_dir, &ctrl, accept_cb, on_progress).await
}

pub async fn receive_file_with_control<L, A, P>(
    link: &mut L,
    out_dir: &Path,
    ctrl: &TransferControl,
    accept_cb: A,
    on_progress: P,
) -> Result<TransferSummary, TransferError>
where
    L: TransportLink,
    A: FnOnce(&IncomingOffer) -> bool,
    P: FnMut(u64, u64),
{
    receive_file_with_verify(link, out_dir, ctrl, accept_cb, |_, _| {}, on_progress).await
}

pub async fn receive_file_with_verify<L, A, V, P>(
    link: &mut L,
    out_dir: &Path,
    ctrl: &TransferControl,
    accept_cb: A,
    mut on_verify: V,
    mut on_progress: P,
) -> Result<TransferSummary, TransferError>
where
    L: TransportLink,
    A: FnOnce(&IncomingOffer) -> bool,
    V: FnMut(u64, u64),
    P: FnMut(u64, u64),
{
    let (transfer_id, raw_name, total_size, chunk_size, quick_sig, nickname) =
        match recv_control(link).await? {
            ControlMsg::OfferMeta {
                v,
                transfer_id,
                name,
                size,
                chunk_size,
                quick_sig,
                nickname,
            } if v == PROTOCOL_VERSION => (transfer_id, name, size, chunk_size, quick_sig, nickname),
            _ => return Err(TransferError::InvalidProtocol),
        };

    if chunk_size == 0 || chunk_size > MAX_CHUNK_SIZE {
        let _ = send_control(link, &ControlMsg::Reject).await;
        return Err(TransferError::InvalidProtocol);
    }

    tokio::fs::create_dir_all(out_dir).await?;
    let sanitized_name = sanitize_filename(&raw_name);
    let resumable = if !quick_sig.is_empty() {
        find_resumable_dest(out_dir, &sanitized_name, total_size, chunk_size, &quick_sig)
    } else {
        None
    };

    let offer = IncomingOffer {
        transfer_id,
        sanitized_name: sanitized_name.clone(),
        size: total_size,
        chunk_size,
        peer_nickname: nickname,
        resumable_offset: resumable.as_ref().map(|(_, off)| *off),
    };

    let required_space = match &resumable {
        Some((_, off)) => total_size.saturating_sub(*off),
        None => total_size,
    };
    if let Some(free) = available_disk_bytes(out_dir) {
        if free < required_space.saturating_add(1024 * 1024) {
            let _ = send_control(link, &ControlMsg::Reject).await;
            return Err(TransferError::InsufficientSpace {
                required: required_space,
                available: free,
            });
        }
    }

    if !accept_cb(&offer) {
        let _ = send_control(link, &ControlMsg::Reject).await;
        return Err(TransferError::Rejected);
    }

    let (dest, part, mpath, mut hasher, mut expected_index, mut expected_offset, resumed_from) =
        if let Some((res_dest, res_off)) = resumable {
            let res_part = part_path(&res_dest);
            let res_mpath = manifest_path(&res_dest);
            {
                let f = OpenOptions::new().write(true).open(&res_part).await?;
                f.set_len(res_off).await?;
            }
            send_control(
                link,
                &ControlMsg::ResumeVerifying {
                    resume_offset: res_off,
                },
            )
            .await?;

            let prefix_hasher =
                hash_prefix_blocking(res_part.clone(), res_off, ctrl, &mut on_verify).await?;
            let prefix_hex = bytes_to_hex(&prefix_hasher.clone().finalize());

            send_control(
                link,
                &ControlMsg::AcceptResume {
                    resume_offset: res_off,
                    prefix_sha256: prefix_hex,
                },
            )
            .await?;

            match recv_control(link).await? {
                ControlMsg::ResumeConfirmed { ok: true } => {
                    on_progress(res_off, total_size);
                    (
                        res_dest,
                        res_part,
                        res_mpath,
                        prefix_hasher,
                        res_off / (chunk_size as u64),
                        res_off,
                        res_off,
                    )
                }
                ControlMsg::ResumeConfirmed { ok: false } => {
                    let fresh_part = part_path(&res_dest);
                    let _ = File::create(&fresh_part).await?;
                    (
                        res_dest.clone(),
                        fresh_part,
                        manifest_path(&res_dest),
                        Sha256::new(),
                        0,
                        0,
                        0,
                    )
                }
                _ => return Err(TransferError::InvalidProtocol),
            }
        } else {
            let d = unique_dest_path(out_dir, &sanitized_name);
            let p = part_path(&d);
            let m = manifest_path(&d);
            let _ = File::create(&p).await?;
            send_control(link, &ControlMsg::Accept).await?;
            (d, p, m, Sha256::new(), 0, 0, 0)
        };

    let mut file = OpenOptions::new().write(true).open(&part).await?;
    file.seek(std::io::SeekFrom::Start(expected_offset)).await?;
    let mut writer = BufWriter::with_capacity(2 * 1024 * 1024, file);

    let mut manifest = TransferManifest {
        version: MANIFEST_VERSION,
        sanitized_name,
        total_size,
        chunk_size,
        quick_sig,
        chunks_done: expected_index,
    };
    if !manifest.quick_sig.is_empty() {
        let _ = save_manifest_async(&mpath, &manifest).await;
    }

    let start = Instant::now();
    let mut last_manifest_sync = Instant::now();
    let mut session_received: u64 = 0;
    let expected_sha: String;

    loop {
        ctrl.wait_if_paused().await;
        if ctrl.is_cancelled() {
            let _ = writer.flush().await;
            if !manifest.quick_sig.is_empty() {
                manifest.chunks_done = expected_index;
                let _ = save_manifest_async(&mpath, &manifest).await;
            }
            return Err(TransferError::Cancelled);
        }
        let next_frame = tokio::select! {
            _ = ctrl.wait_cancelled() => {
                let _ = writer.flush().await;
                if !manifest.quick_sig.is_empty() {
                    manifest.chunks_done = expected_index;
                    let _ = save_manifest_async(&mpath, &manifest).await;
                }
                return Err(TransferError::Cancelled);
            }
            res = link.recv_frame() => res?,
        };
        match next_frame {
            Some((FRAME_CHUNK, frame)) => {
                let (tid, idx, off, payload) = decode_chunk_frame(&frame)?;
                if tid != transfer_id
                    || idx != expected_index
                    || off != expected_offset
                    || payload.is_empty()
                    || payload.len() > chunk_size
                    || expected_offset.saturating_add(payload.len() as u64) > total_size
                {
                    return Err(TransferError::InvalidChunkSequence);
                }
                writer.write_all(payload).await?;
                hasher.update(payload);
                expected_index += 1;
                expected_offset += payload.len() as u64;
                session_received += payload.len() as u64;
                on_progress(expected_offset, total_size);

                if !manifest.quick_sig.is_empty()
                    && last_manifest_sync.elapsed() >= MANIFEST_SYNC_INTERVAL
                {
                    writer.flush().await?;
                    manifest.chunks_done = expected_index;
                    let _ = save_manifest_async(&mpath, &manifest).await;
                    last_manifest_sync = Instant::now();
                }
            }
            Some((FRAME_CONTROL, ctrl)) => {
                match serde_json::from_slice::<ControlMsg>(&ctrl)
                    .map_err(|_| TransferError::InvalidProtocol)?
                {
                    ControlMsg::Done { sha256 } => {
                        expected_sha = sha256;
                        break;
                    }
                    _ => return Err(TransferError::InvalidProtocol),
                }
            }
            Some(_) => return Err(TransferError::InvalidProtocol),
            None => {
                let _ = writer.flush().await;
                if !manifest.quick_sig.is_empty() {
                    manifest.chunks_done = expected_index;
                    let _ = save_manifest_async(&mpath, &manifest).await;
                }
                return Err(TransferError::Transport(
                    "Connection interrupted before end of file".to_string(),
                ));
            }
        }
    }

    writer.flush().await?;
    drop(writer);

    let actual_sha = bytes_to_hex(&hasher.finalize());
    let ok = expected_offset == total_size && actual_sha.eq_ignore_ascii_case(&expected_sha);
    let _ = send_control(link, &ControlMsg::Verified { ok }).await;

    if !ok {
        return Err(TransferError::IntegrityMismatch(part));
    }

    tokio::fs::rename(&part, &dest).await?;
    let _ = tokio::fs::remove_file(&mpath).await;

    let duration_secs = start.elapsed().as_secs_f64().max(0.001);
    let avg_mb_per_sec = (session_received as f64 / (1024.0 * 1024.0)) / duration_secs;

    Ok(TransferSummary {
        transfer_id,
        bytes_transferred: expected_offset,
        bytes_sent_this_session: session_received,
        resumed_from,
        duration_secs,
        avg_mb_per_sec,
        sha256_hex: actual_sha,
        saved_path: Some(dest),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{duplex, DuplexStream};

    struct MemoryLink {
        stream: DuplexStream,
        drop_after_chunks: Option<usize>,
        chunks_seen: usize,
    }

    impl MemoryLink {
        fn new(stream: DuplexStream) -> Self {
            Self {
                stream,
                drop_after_chunks: None,
                chunks_seen: 0,
            }
        }
    }

    impl TransportLink for MemoryLink {
        fn send_frame<'a>(
            &'a mut self,
            kind: u8,
            payload: &'a [u8],
        ) -> Pin<Box<dyn Future<Output = Result<(), TransferError>> + Send + 'a>> {
            Box::pin(async move {
                if kind == FRAME_CHUNK {
                    if let Some(limit) = self.drop_after_chunks {
                        if self.chunks_seen >= limit {
                            let _ = self.stream.shutdown().await;
                            return Err(TransferError::Transport("simulated drop".to_string()));
                        }
                        self.chunks_seen += 1;
                    }
                }
                let mut hdr = [0u8; 5];
                hdr[0] = kind;
                hdr[1..5].copy_from_slice(&(payload.len() as u32).to_be_bytes());
                self.stream.write_all(&hdr).await?;
                self.stream.write_all(payload).await?;
                self.stream.flush().await?;
                Ok(())
            })
        }

        fn recv_frame<'a>(
            &'a mut self,
        ) -> Pin<Box<dyn Future<Output = Result<Option<(u8, Vec<u8>)>, TransferError>> + Send + 'a>> {
            Box::pin(async move {
                let mut hdr = [0u8; 5];
                match self.stream.read_exact(&mut hdr).await {
                    Ok(_) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
                    Err(e) => return Err(e.into()),
                }
                let len = u32::from_be_bytes([hdr[1], hdr[2], hdr[3], hdr[4]]) as usize;
                let mut buf = vec![0u8; len];
                self.stream.read_exact(&mut buf).await?;
                Ok(Some((hdr[0], buf)))
            })
        }
    }

    #[tokio::test]
    async fn full_transfer_various_sizes_and_integrity() {
        let dir = std::env::temp_dir().join(format!("pearlink_tr_ok_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let src = dir.join("sample.bin");
        let out_dir = dir.join("out");
        let data: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
        std::fs::write(&src, &data).unwrap();

        let (a, b) = duplex(128 * 1024);
        let mut link_a = MemoryLink::new(a);
        let mut link_b = MemoryLink::new(b);

        let send_fut = send_file(&mut link_a, &src, 64 * 1024, "Gab", |_, _| {});
        let recv_fut = receive_file(&mut link_b, &out_dir, |_| true, |_, _| {});
        let (res_s, res_r) = tokio::join!(send_fut, recv_fut);

        let s = res_s.unwrap();
        let r = res_r.unwrap();
        assert_eq!(s.sha256_hex, r.sha256_hex);
        assert_eq!(s.bytes_transferred, data.len() as u64);
        let saved = r.saved_path.unwrap();
        assert_eq!(std::fs::read(&saved).unwrap(), data);
        assert!(!part_path(&saved).exists());
        assert!(!manifest_path(&saved).exists());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn corrupted_chunk_leaves_part_and_fails() {
        let dir = std::env::temp_dir().join(format!("pearlink_tr_bad_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let out_dir = dir.join("out");
        let (a, b) = duplex(64 * 1024);
        let mut link_a = MemoryLink::new(a);
        let mut link_b = MemoryLink::new(b);

        let tid = [7u8; 16];
        let sender = async move {
            send_control(
                &mut link_a,
                &ControlMsg::OfferMeta {
                    v: PROTOCOL_VERSION,
                    transfer_id: tid,
                    name: "../../evil.bin".to_string(),
                    size: 16,
                    chunk_size: 16 * 1024,
                    quick_sig: String::new(),
                    nickname: String::new(),
                },
            )
            .await
            .unwrap();
            assert!(matches!(recv_control(&mut link_a).await.unwrap(), ControlMsg::Accept));
            let mut frame = Vec::new();
            encode_chunk_frame(&tid, 0, 0, b"0123456789abcdef", &mut frame);
            link_a.send_frame(FRAME_CHUNK, &frame).await.unwrap();
            send_control(
                &mut link_a,
                &ControlMsg::Done {
                    sha256: "0".repeat(64),
                },
            )
            .await
            .unwrap();
            let _ = recv_control(&mut link_a).await;
        };

        let receiver = receive_file(&mut link_b, &out_dir, |o| o.sanitized_name == "evil.bin", |_, _| {});
        let (_, res) = tokio::join!(sender, receiver);

        assert!(matches!(res, Err(TransferError::IntegrityMismatch(_))));
        assert!(!out_dir.join("evil.bin").exists());
        assert!(out_dir.join("evil.bin.part").exists());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn resume_after_interruption_and_restart() {
        let dir = std::env::temp_dir().join(format!("pearlink_tr_res_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let src = dir.join("movie.bin");
        let out_dir = dir.join("out");
        let data: Vec<u8> = (0..180_000u32).map(|i| ((i * 7) % 251) as u8).collect();
        std::fs::write(&src, &data).unwrap();

        // Run 1: drop after 3 chunks of 16 KiB (48 KiB).
        let (a1, b1) = duplex(64 * 1024);
        let mut link_a1 = MemoryLink::new(a1);
        link_a1.drop_after_chunks = Some(3);
        let mut link_b1 = MemoryLink::new(b1);

        let (r1_s, r1_r) = tokio::join!(
            send_file(&mut link_a1, &src, 16 * 1024, "Gab", |_, _| {}),
            receive_file(&mut link_b1, &out_dir, |_| true, |_, _| {})
        );
        assert!(r1_s.is_err());
        assert!(r1_r.is_err());
        assert!(out_dir.join("movie.bin.part").exists());
        assert!(out_dir.join("movie.bin.part.manifest").exists());

        // Run 2: reconnect and resume only missing chunks.
        let (a2, b2) = duplex(128 * 1024);
        let mut link_a2 = MemoryLink::new(a2);
        let mut link_b2 = MemoryLink::new(b2);
        let (r2_s, r2_r) = tokio::join!(
            send_file(&mut link_a2, &src, 16 * 1024, "Gab", |_, _| {}),
            receive_file(&mut link_b2, &out_dir, |o| o.resumable_offset == Some(48 * 1024), |_, _| {})
        );

        let s2 = r2_s.unwrap();
        let r2 = r2_r.unwrap();
        assert_eq!(s2.resumed_from, 48 * 1024);
        assert_eq!(r2.resumed_from, 48 * 1024);
        assert_eq!(s2.bytes_sent_this_session, (data.len() as u64) - 48 * 1024);
        assert_eq!(s2.sha256_hex, r2.sha256_hex);

        let saved = r2.saved_path.unwrap();
        assert_eq!(std::fs::read(&saved).unwrap(), data);
        assert!(!part_path(&saved).exists());
        assert!(!manifest_path(&saved).exists());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn resume_rejects_corrupted_part_prefix_and_restarts_cleanly() {
        let dir = std::env::temp_dir().join(format!("pearlink_tr_resbad_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let src = dir.join("doc.bin");
        let out_dir = dir.join("out");
        let data: Vec<u8> = (0..100_000u32).map(|i| (i % 199) as u8).collect();
        std::fs::write(&src, &data).unwrap();

        let (a1, b1) = duplex(64 * 1024);
        let mut link_a1 = MemoryLink::new(a1);
        link_a1.drop_after_chunks = Some(2);
        let mut link_b1 = MemoryLink::new(b1);
        let _ = tokio::join!(
            send_file(&mut link_a1, &src, 16 * 1024, "Gab", |_, _| {}),
            receive_file(&mut link_b1, &out_dir, |_| true, |_, _| {})
        );

        // Corrupt 1 byte in `.part` on disk.
        let part_file = out_dir.join("doc.bin.part");
        let mut bytes = std::fs::read(&part_file).unwrap();
        bytes[10] ^= 0xFF;
        std::fs::write(&part_file, bytes).unwrap();

        let (a2, b2) = duplex(128 * 1024);
        let mut link_a2 = MemoryLink::new(a2);
        let mut link_b2 = MemoryLink::new(b2);
        let (r2_s, r2_r) = tokio::join!(
            send_file(&mut link_a2, &src, 16 * 1024, "Gab", |_, _| {}),
            receive_file(&mut link_b2, &out_dir, |_| true, |_, _| {})
        );
        let s2 = r2_s.unwrap();
        let r2 = r2_r.unwrap();
        // Rejected corrupted prefix and transferred full file from 0 cleanly.
        assert_eq!(s2.resumed_from, 0);
        assert_eq!(r2.resumed_from, 0);
        assert_eq!(std::fs::read(r2.saved_path.unwrap()).unwrap(), data);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
