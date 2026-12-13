use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use tokio::fs::File;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::engine_quinn::QuinnSession;
use crate::engine_str0m::Str0mSession;
use crate::engine_wrs::{LinkDiagnostics, LinkMessage, WrsSession};
use crate::sanitize::{available_disk_bytes, part_path, sanitize_filename, unique_dest_path};

pub enum PeerSession {
    Wrs(WrsSession),
    Str0m(Str0mSession),
    Quinn(QuinnSession),
}

impl PeerSession {
    pub async fn send_text(&self, text: &str) -> Result<()> {
        match self {
            Self::Wrs(s) => s.send_text(text).await,
            Self::Str0m(s) => s.send_text(text).await,
            Self::Quinn(s) => s.send_text(text).await,
        }
    }

    pub async fn send_chunk(&self, data: &[u8]) -> Result<()> {
        match self {
            Self::Wrs(s) => s.send_chunk(data).await,
            Self::Str0m(s) => s.send_chunk(data).await,
            Self::Quinn(s) => s.send_chunk(data).await,
        }
    }

    pub async fn recv(&self) -> Option<LinkMessage> {
        match self {
            Self::Wrs(s) => s.recv().await,
            Self::Str0m(s) => s.recv().await,
            Self::Quinn(s) => s.recv().await,
        }
    }

    pub async fn diagnostics(&self) -> LinkDiagnostics {
        match self {
            Self::Wrs(s) => s.diagnostics().await,
            Self::Str0m(s) => s.diagnostics().await,
            Self::Quinn(s) => s.diagnostics().await,
        }
    }

    pub async fn close(&self) {
        match self {
            Self::Wrs(s) => s.close().await,
            Self::Str0m(s) => s.close().await,
            Self::Quinn(s) => s.close().await,
        }
    }
}

pub const CHUNK_SIZE: usize = 16 * 1024; // 16 KiB

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "lowercase")]
pub enum ControlMsg {
    Meta {
        name: String,
        size: u64,
        synthetic: bool,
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

#[derive(Debug, Clone)]
pub struct TransferOutcome {
    pub transfer_kind: String,
    pub total_bytes: u64,
    pub duration_secs: f64,
    pub avg_mb_per_sec: f64,
    pub hash_status: String,
    pub saved_path: Option<PathBuf>,
}

pub enum SendSource {
    File(PathBuf),
    SyntheticBytes(u64),
}

fn bytes_to_hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(s, "{b:02x}");
    }
    s
}

pub fn format_size(bytes: u64) -> String {
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    const MIB: f64 = 1024.0 * 1024.0;
    if bytes as f64 >= GIB {
        format!("{:.2} GB", bytes as f64 / GIB)
    } else {
        format!("{:.2} MB", bytes as f64 / MIB)
    }
}

fn format_eta(remaining_bytes: u64, bytes_per_sec: f64) -> String {
    if bytes_per_sec <= 1.0 {
        return "--:--".to_string();
    }
    let secs = (remaining_bytes as f64 / bytes_per_sec).round() as u64;
    let m = secs / 60;
    let s = secs % 60;
    format!("{m:02}:{s:02}")
}

fn print_progress(done: u64, total: u64, elapsed: Duration) {
    let pct = if total == 0 {
        100.0
    } else {
        (done as f64 / total as f64) * 100.0
    };
    let secs = elapsed.as_secs_f64().max(0.001);
    let bps = done as f64 / secs;
    let mb_s = bps / (1024.0 * 1024.0);
    let done_mb = done as f64 / (1024.0 * 1024.0);
    let total_mb = total as f64 / (1024.0 * 1024.0);
    let eta = format_eta(total.saturating_sub(done), bps);
    print!(
        "\rAvanzamento: {pct:5.1}% | {mb_s:6.2} MB/s | {done_mb:.1}/{total_mb:.1} MB | ETA {eta}   "
    );
    let _ = std::io::stdout().flush();
}

struct Xorshift64(u64);

impl Xorshift64 {
    fn fill(&mut self, buf: &mut [u8]) {
        let mut x = self.0;
        let mut i = 0;
        while i + 8 <= buf.len() {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            buf[i..i + 8].copy_from_slice(&x.to_le_bytes());
            i += 8;
        }
        if i < buf.len() {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            let tail = x.to_le_bytes();
            let rem = buf.len() - i;
            buf[i..].copy_from_slice(&tail[..rem]);
        }
        self.0 = x;
    }
}

pub async fn run_sender(session: &PeerSession, source: SendSource) -> Result<TransferOutcome> {
    let (name, total_bytes, synthetic, mut file_opt) = match source {
        SendSource::File(path) => {
            let meta = tokio::fs::metadata(&path)
                .await
                .with_context(|| format!("Impossibile leggere il file {}", path.display()))?;
            if !meta.is_file() {
                bail!("Il percorso selezionato non e un file.");
            }
            let file_name = path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("file.bin")
                .to_string();
            let file = File::open(&path).await?;
            (file_name, meta.len(), false, Some(file))
        }
        SendSource::SyntheticBytes(size) => {
            (format!("test-sintetico-{}MB.bin", size / (1024 * 1024)), size, true, None)
        }
    };

    let meta_json = serde_json::to_string(&ControlMsg::Meta {
        name: name.clone(),
        size: total_bytes,
        synthetic,
    })?;
    session.send_text(&meta_json).await?;
    println!("In attesa che il destinatario accetti ({name}, {})...", format_size(total_bytes));

    loop {
        match session.recv().await {
            Some(LinkMessage::Text(txt)) => {
                let msg: ControlMsg =
                    serde_json::from_str(&txt).context("Risposta di controllo non valida")?;
                match msg {
                    ControlMsg::Accept => break,
                    ControlMsg::Reject => bail!("Il destinatario ha rifiutato il trasferimento."),
                    _ => {}
                }
            }
            Some(LinkMessage::Binary(_)) => {}
            None => bail!("Connessione chiusa dal destinatario prima di accettare."),
        }
    }

    println!("Trasferimento avviato...");
    let start = Instant::now();
    let mut last_print = Instant::now();
    let mut sent: u64 = 0;
    let mut buf = vec![0u8; CHUNK_SIZE];
    let mut hasher = Sha256::new();
    let mut rng = Xorshift64(0x9E37_79B9_7F4A_7C15);

    if let Some(ref mut file) = file_opt {
        loop {
            let n = file.read(&mut buf).await?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
            session.send_chunk(&buf[..n]).await?;
            sent += n as u64;
            if last_print.elapsed() >= Duration::from_secs(1) {
                print_progress(sent, total_bytes, start.elapsed());
                last_print = Instant::now();
            }
        }
    } else {
        while sent < total_bytes {
            let to_send = ((total_bytes - sent) as usize).min(CHUNK_SIZE);
            rng.fill(&mut buf[..to_send]);
            hasher.update(&buf[..to_send]);
            session.send_chunk(&buf[..to_send]).await?;
            sent += to_send as u64;
            if last_print.elapsed() >= Duration::from_secs(1) {
                print_progress(sent, total_bytes, start.elapsed());
                last_print = Instant::now();
            }
        }
    }

    print_progress(sent, total_bytes, start.elapsed());
    println!();

    let sha_hex = bytes_to_hex(&hasher.finalize());
    let done_json = serde_json::to_string(&ControlMsg::Done { sha256: sha_hex })?;
    session.send_text(&done_json).await?;
    println!("Invio completato. In attesa della verifica SHA-256 del destinatario...");

    let verified_ok = tokio::time::timeout(Duration::from_secs(120), async {
        while let Some(msg) = session.recv().await {
            if let LinkMessage::Text(txt) = msg {
                if let Ok(ControlMsg::Verified { ok }) = serde_json::from_str(&txt) {
                    return Ok(ok);
                }
            }
        }
        bail!("Connessione chiusa prima della conferma SHA-256.")
    })
    .await
    .map_err(|_| anyhow::anyhow!("Timeout in attesa della verifica SHA-256 del destinatario."))??;

    let elapsed = start.elapsed().as_secs_f64().max(0.001);
    let avg_mb_s = (sent as f64 / (1024.0 * 1024.0)) / elapsed;
    let hash_status = if verified_ok {
        "OK (SHA-256 verificato dal destinatario)".to_string()
    } else {
        "FALLITO (hash non corrispondente)".to_string()
    };

    println!(
        "Finito in {elapsed:.2} s ({avg_mb_s:.2} MB/s) — Verifica integrita: {hash_status}"
    );
    if !verified_ok {
        bail!("Il file ricevuto non corrisponde all'originale (verifica SHA-256 fallita).");
    }

    Ok(TransferOutcome {
        transfer_kind: if synthetic {
            format!("sintetico ({})", format_size(total_bytes))
        } else {
            "file".to_string()
        },
        total_bytes: sent,
        duration_secs: elapsed,
        avg_mb_per_sec: avg_mb_s,
        hash_status,
        saved_path: None,
    })
}

pub async fn run_receiver<F>(
    session: &PeerSession,
    out_dir: &Path,
    prompt_accept: F,
) -> Result<TransferOutcome>
where
    F: FnOnce(&str, u64, bool) -> Result<bool>,
{
    let (raw_name, total_bytes, synthetic) = loop {
        match session.recv().await {
            Some(LinkMessage::Text(txt)) => {
                if let Ok(ControlMsg::Meta {
                    name,
                    size,
                    synthetic,
                }) = serde_json::from_str(&txt)
                {
                    break (name, size, synthetic);
                }
            }
            Some(LinkMessage::Binary(_)) => {}
            None => bail!("Connessione chiusa dal mittente prima dell'inizio."),
        }
    };

    if synthetic {
        println!(
            "Test di velocita sintetico in arrivo ({}): accettato automaticamente.",
            format_size(total_bytes)
        );
    } else {
        tokio::fs::create_dir_all(out_dir).await?;
        if let Some(free) = available_disk_bytes(out_dir) {
            if free < total_bytes.saturating_add(1024 * 1024) {
                let _ = session
                    .send_text(&serde_json::to_string(&ControlMsg::Reject)?)
                    .await;
                bail!(
                    "Spazio su disco insufficiente (richiesti {}, disponibili {}).",
                    format_size(total_bytes),
                    format_size(free)
                );
            }
        }
    }

    let accepted = if synthetic {
        true
    } else {
        prompt_accept(&raw_name, total_bytes, synthetic)?
    };

    if !accepted {
        let _ = session
            .send_text(&serde_json::to_string(&ControlMsg::Reject)?)
            .await;
        bail!("Trasferimento rifiutato.");
    }

    let (final_dest, tmp_part, mut writer) = if synthetic {
        (None, None, None)
    } else {
        let safe_name = sanitize_filename(&raw_name);
        let dest = unique_dest_path(out_dir, &safe_name);
        let part = part_path(&dest);
        let f = File::create(&part)
            .await
            .with_context(|| format!("Impossibile creare file temporaneo {}", part.display()))?;
        (Some(dest), Some(part), Some(tokio::io::BufWriter::with_capacity(256 * 1024, f)))
    };

    session
        .send_text(&serde_json::to_string(&ControlMsg::Accept)?)
        .await?;
    println!("Ricezione in corso...");

    let start = Instant::now();
    let mut last_print = Instant::now();
    let mut received: u64 = 0;
    let mut hasher = Sha256::new();
    let expected_sha: String;

    loop {
        match session.recv().await {
            Some(LinkMessage::Binary(chunk)) => {
                received += chunk.len() as u64;
                hasher.update(&chunk);
                if let Some(ref mut w) = writer {
                    w.write_all(&chunk).await?;
                }
                if last_print.elapsed() >= Duration::from_secs(1) {
                    print_progress(received, total_bytes, start.elapsed());
                    last_print = Instant::now();
                }
            }
            Some(LinkMessage::Text(txt)) => {
                if let Ok(ControlMsg::Done { sha256 }) = serde_json::from_str(&txt) {
                    expected_sha = sha256;
                    break;
                }
            }
            None => bail!("Connessione interrotta durante la ricezione."),
        }
    }

    print_progress(received, total_bytes, start.elapsed());
    println!();

    if let Some(mut w) = writer {
        w.flush().await?;
        drop(w);
    }

    let actual_sha = bytes_to_hex(&hasher.finalize());
    let ok = actual_sha.eq_ignore_ascii_case(&expected_sha) && received == total_bytes;
    let _ = session
        .send_text(&serde_json::to_string(&ControlMsg::Verified { ok })?)
        .await;

    let elapsed = start.elapsed().as_secs_f64().max(0.001);
    let avg_mb_s = (received as f64 / (1024.0 * 1024.0)) / elapsed;

    if !ok {
        let msg = if let Some(part) = tmp_part {
            format!(
                "ERRORE: verifica SHA-256 fallita! Il file parziale corrotto resta in {}",
                part.display()
            )
        } else {
            "ERRORE: verifica SHA-256 fallita sul test sintetico!".to_string()
        };
        println!("{msg}");
        bail!("{msg}");
    }

    if let (Some(part), Some(dest)) = (tmp_part, &final_dest) {
        tokio::fs::rename(&part, dest)
            .await
            .with_context(|| format!("Impossibile rinominare {} in {}", part.display(), dest.display()))?;
        println!("File salvato e verificato in: {}", dest.display());
    } else {
        println!("Test sintetico verificato: hash SHA-256 identico!");
    }

    println!("Finito in {elapsed:.2} s ({avg_mb_s:.2} MB/s) — Hash OK");

    Ok(TransferOutcome {
        transfer_kind: if synthetic {
            format!("sintetico ({})", format_size(total_bytes))
        } else {
            "file".to_string()
        },
        total_bytes: received,
        duration_secs: elapsed,
        avg_mb_per_sec: avg_mb_s,
        hash_status: "OK".to_string(),
        saved_path: final_dest,
    })
}
