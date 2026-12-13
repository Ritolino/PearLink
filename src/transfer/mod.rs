use crate::config::{MAX_CHUNK_SIZE, MIN_CHUNK_SIZE};
use crate::storage::{available_disk_bytes, part_path, sanitize_filename, unique_dest_path};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use thiserror::Error;
use tokio::fs::File;
use tokio::io::{AsyncReadExt, AsyncWriteExt, BufWriter};

pub const PROTOCOL_VERSION: u8 = 1;
pub const FRAME_CONTROL: u8 = 0x01;
pub const FRAME_CHUNK: u8 = 0x02;
pub const CHUNK_HEADER_LEN: usize = 16 + 8 + 8 + 4; // transfer_id(16) + index(8) + offset(8) + len(4)
pub const MAX_FRAME_LEN: usize = CHUNK_HEADER_LEN + MAX_CHUNK_SIZE;

#[derive(Debug, Error)]
pub enum TransferError {
    #[error("Errore I/O su file: {0}")]
    Io(#[from] std::io::Error),
    #[error("Errore di trasporto: {0}")]
    Transport(String),
    #[error("Messaggio di protocollo non valido.")]
    InvalidProtocol,
    #[error("Trasferimento rifiutato dal destinatario.")]
    Rejected,
    #[error("Spazio su disco insufficiente (richiesti {required} byte, disponibili {available} byte).")]
    InsufficientSpace { required: u64, available: u64 },
    #[error("Verifica integrità SHA-256 fallita; il file parziale resta in {0}")]
    IntegrityMismatch(PathBuf),
    #[error("Sequenza o dimensione del blocco ricevuta non valida.")]
    InvalidChunkSequence,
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
        nickname: String,
    },
    Accept,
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
    mut on_progress: P,
) -> Result<TransferSummary, TransferError>
where
    L: TransportLink,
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

    send_control(
        link,
        &ControlMsg::OfferMeta {
            v: PROTOCOL_VERSION,
            transfer_id,
            name: file_name,
            size: total_size,
            chunk_size,
            nickname: nickname.to_string(),
        },
    )
    .await?;

    match recv_control(link).await? {
        ControlMsg::Accept => {}
        ControlMsg::Reject => return Err(TransferError::Rejected),
        _ => return Err(TransferError::InvalidProtocol),
    }

    let mut file = File::open(path).await?;
    let mut read_buf = vec![0u8; chunk_size];
    let mut frame_buf = Vec::with_capacity(CHUNK_HEADER_LEN + chunk_size);
    let mut hasher = Sha256::new();
    let mut offset: u64 = 0;
    let mut chunk_index: u64 = 0;
    let start = Instant::now();

    loop {
        let n = file.read(&mut read_buf).await?;
        if n == 0 {
            break;
        }
        hasher.update(&read_buf[..n]);
        encode_chunk_frame(&transfer_id, chunk_index, offset, &read_buf[..n], &mut frame_buf);
        link.send_frame(FRAME_CHUNK, &frame_buf).await?;
        offset += n as u64;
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

    match recv_control(link).await? {
        ControlMsg::Verified { ok: true } => {}
        ControlMsg::Verified { ok: false } => {
            return Err(TransferError::Transport(
                "Verifica SHA-256 fallita lato destinatario".to_string(),
            ));
        }
        _ => return Err(TransferError::InvalidProtocol),
    }

    let duration_secs = start.elapsed().as_secs_f64().max(0.001);
    let avg_mb_per_sec = (offset as f64 / (1024.0 * 1024.0)) / duration_secs;

    Ok(TransferSummary {
        transfer_id,
        bytes_transferred: offset,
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
    mut on_progress: P,
) -> Result<TransferSummary, TransferError>
where
    L: TransportLink,
    A: FnOnce(&IncomingOffer) -> bool,
    P: FnMut(u64, u64),
{
    let (transfer_id, raw_name, total_size, chunk_size, nickname) = match recv_control(link).await? {
        ControlMsg::OfferMeta {
            v,
            transfer_id,
            name,
            size,
            chunk_size,
            nickname,
        } if v == PROTOCOL_VERSION => (transfer_id, name, size, chunk_size, nickname),
        _ => return Err(TransferError::InvalidProtocol),
    };

    if chunk_size == 0 || chunk_size > MAX_CHUNK_SIZE {
        let _ = send_control(link, &ControlMsg::Reject).await;
        return Err(TransferError::InvalidProtocol);
    }

    let sanitized_name = sanitize_filename(&raw_name);
    let offer = IncomingOffer {
        transfer_id,
        sanitized_name: sanitized_name.clone(),
        size: total_size,
        chunk_size,
        peer_nickname: nickname,
    };

    tokio::fs::create_dir_all(out_dir).await?;
    if let Some(free) = available_disk_bytes(out_dir) {
        if free < total_size.saturating_add(1024 * 1024) {
            let _ = send_control(link, &ControlMsg::Reject).await;
            return Err(TransferError::InsufficientSpace {
                required: total_size,
                available: free,
            });
        }
    }

    if !accept_cb(&offer) {
        let _ = send_control(link, &ControlMsg::Reject).await;
        return Err(TransferError::Rejected);
    }

    let dest = unique_dest_path(out_dir, &sanitized_name);
    let part = part_path(&dest);
    let file = File::create(&part).await?;
    let mut writer = BufWriter::with_capacity(256 * 1024, file);

    send_control(link, &ControlMsg::Accept).await?;

    let start = Instant::now();
    let mut hasher = Sha256::new();
    let mut expected_index: u64 = 0;
    let mut expected_offset: u64 = 0;
    let expected_sha: String;

    loop {
        match link.recv_frame().await? {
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
                on_progress(expected_offset, total_size);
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
                return Err(TransferError::Transport(
                    "Connessione interrotta prima della fine del file".to_string(),
                ))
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

    let duration_secs = start.elapsed().as_secs_f64().max(0.001);
    let avg_mb_per_sec = (expected_offset as f64 / (1024.0 * 1024.0)) / duration_secs;

    Ok(TransferSummary {
        transfer_id,
        bytes_transferred: expected_offset,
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

    struct MemoryLink(DuplexStream);

    impl TransportLink for MemoryLink {
        fn send_frame<'a>(
            &'a mut self,
            kind: u8,
            payload: &'a [u8],
        ) -> Pin<Box<dyn Future<Output = Result<(), TransferError>> + Send + 'a>> {
            Box::pin(async move {
                let mut hdr = [0u8; 5];
                hdr[0] = kind;
                hdr[1..5].copy_from_slice(&(payload.len() as u32).to_be_bytes());
                self.0.write_all(&hdr).await?;
                self.0.write_all(payload).await?;
                self.0.flush().await?;
                Ok(())
            })
        }

        fn recv_frame<'a>(
            &'a mut self,
        ) -> Pin<Box<dyn Future<Output = Result<Option<(u8, Vec<u8>)>, TransferError>> + Send + 'a>> {
            Box::pin(async move {
                let mut hdr = [0u8; 5];
                match self.0.read_exact(&mut hdr).await {
                    Ok(_) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
                    Err(e) => return Err(e.into()),
                }
                let len = u32::from_be_bytes([hdr[1], hdr[2], hdr[3], hdr[4]]) as usize;
                let mut buf = vec![0u8; len];
                self.0.read_exact(&mut buf).await?;
                Ok(Some((hdr[0], buf)))
            })
        }
    }

    #[tokio::test]
    async fn full_transfer_various_sizes_and_integrity() {
        let dir = std::env::temp_dir().join(format!("droplink_tr_ok_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let src = dir.join("sample.bin");
        let out_dir = dir.join("out");
        let data: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
        std::fs::write(&src, &data).unwrap();

        let (a, b) = duplex(128 * 1024);
        let mut link_a = MemoryLink(a);
        let mut link_b = MemoryLink(b);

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

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn corrupted_chunk_leaves_part_and_fails() {
        let dir = std::env::temp_dir().join(format!("droplink_tr_bad_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let out_dir = dir.join("out");
        let (a, b) = duplex(64 * 1024);
        let mut link_a = MemoryLink(a);
        let mut link_b = MemoryLink(b);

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
}
