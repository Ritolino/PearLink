use anyhow::{bail, Context, Result};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use miniz_oxide::deflate::compress_to_vec;
use miniz_oxide::inflate::decompress_to_vec;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::time::{SystemTime, UNIX_EPOCH};

pub const OFFER_PREFIX: &str = "DLO1-";
pub const ANSWER_PREFIX: &str = "DLA1-";
pub const CODE_TTL_SECS: u64 = 30 * 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CodeKind {
    Offer,
    Answer,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SignalingPayload {
    pub v: u8,
    pub engine: String,
    pub kind: CodeKind,
    pub created: u64,
    pub sdp: String,
}

pub fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub fn encode_code(engine: &str, kind: CodeKind, sdp: &str) -> Result<String> {
    encode_code_at(engine, kind, sdp, now_unix_secs())
}

pub fn encode_code_at(engine: &str, kind: CodeKind, sdp: &str, created: u64) -> Result<String> {
    let payload = SignalingPayload {
        v: 1,
        engine: engine.to_string(),
        kind,
        created,
        sdp: sdp.to_string(),
    };
    let json = serde_json::to_vec(&payload)?;
    let compressed = compress_to_vec(&json, 6);
    let b64 = URL_SAFE_NO_PAD.encode(compressed);
    let prefix = match kind {
        CodeKind::Offer => OFFER_PREFIX,
        CodeKind::Answer => ANSWER_PREFIX,
    };
    Ok(format!("{prefix}{b64}"))
}

pub fn decode_code(raw: &str, expected_kind: CodeKind) -> Result<SignalingPayload> {
    decode_code_at(raw, expected_kind, now_unix_secs())
}

pub fn decode_code_at(
    raw: &str,
    expected_kind: CodeKind,
    now_secs: u64,
) -> Result<SignalingPayload> {
    let clean: String = raw.chars().filter(|c| !c.is_whitespace()).collect();
    if clean.is_empty() {
        bail!("Il codice è vuoto.");
    }

    let (actual_kind, body) = if let Some(rest) = clean.strip_prefix(OFFER_PREFIX) {
        (CodeKind::Offer, rest)
    } else if let Some(rest) = clean.strip_prefix(ANSWER_PREFIX) {
        (CodeKind::Answer, rest)
    } else {
        bail!("Formato codice non riconosciuto. Assicurati di averlo copiato tutto.");
    };

    if actual_kind != expected_kind {
        match (expected_kind, actual_kind) {
            (CodeKind::Offer, CodeKind::Answer) => {
                bail!("Questo è un codice di risposta, non un codice di connessione.");
            }
            (CodeKind::Answer, CodeKind::Offer) => {
                bail!("Questo è un codice di connessione, non un codice di risposta.");
            }
            _ => unreachable!(),
        }
    }

    let compressed = URL_SAFE_NO_PAD
        .decode(body)
        .context("Codice corrotto o troncato.")?;
    let json = decompress_to_vec(&compressed).map_err(|_| anyhow::anyhow!("Codice corrotto o incompleto."))?;
    let payload: SignalingPayload =
        serde_json::from_slice(&json).context("Contenuto del codice non valido.")?;

    if payload.v != 1 {
        bail!("Versione codice non supportata ({}).", payload.v);
    }
    if payload.engine != "wrs" && payload.engine != "str0m" && payload.engine != "quinn" {
        bail!("Motore di rete sconosciuto nel codice ('{}').", payload.engine);
    }
    if payload.kind != expected_kind {
        bail!("Tipo del codice incoerente.");
    }
    if now_secs.saturating_sub(payload.created) > CODE_TTL_SECS {
        bail!("Codice scaduto (più vecchio di 30 minuti). Generane uno nuovo.");
    }
    if payload.sdp.trim().is_empty() {
        bail!("Il codice non contiene dati di connessione validi.");
    }

    Ok(payload)
}

pub fn extract_fingerprints(sdp: &str) -> Vec<String> {
    sdp.lines()
        .map(str::trim)
        .filter(|line| line.starts_with("a=fingerprint:"))
        .map(ToString::to_string)
        .collect()
}

pub fn compute_sas(local_sdp: &str, remote_sdp: &str) -> Option<String> {
    let mut fps = extract_fingerprints(local_sdp);
    fps.extend(extract_fingerprints(remote_sdp));
    if fps.len() < 2 {
        return None;
    }
    fps.sort();
    fps.dedup();
    let mut hasher = Sha256::new();
    for fp in &fps {
        hasher.update(fp.as_bytes());
        hasher.update(b"\n");
    }
    let digest = hasher.finalize();
    Some(format!("{:02X}-{:02X}-{:02X}", digest[0], digest[1], digest[2]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_with_whitespace() {
        let sdp = "v=0\r\na=fingerprint:sha-256 AA:BB\r\n";
        let code = encode_code_at("wrs", CodeKind::Offer, sdp, 1_000).unwrap();
        assert!(code.starts_with(OFFER_PREFIX));
        let formatted = format!("  {}\n  {}\r\n ", &code[..12], &code[12..]);
        let decoded = decode_code_at(&formatted, CodeKind::Offer, 1_060).unwrap();
        assert_eq!(decoded.sdp, sdp);
        assert_eq!(decoded.engine, "wrs");
    }

    #[test]
    fn wrong_prefix_rejected() {
        let code = encode_code_at("wrs", CodeKind::Answer, "v=0\r\n", 1_000).unwrap();
        let err = decode_code_at(&code, CodeKind::Offer, 1_010).unwrap_err();
        assert!(err.to_string().contains("risposta"));
    }

    #[test]
    fn expired_code_rejected() {
        let code = encode_code_at("wrs", CodeKind::Offer, "v=0\r\n", 1_000).unwrap();
        let err = decode_code_at(&code, CodeKind::Offer, 1_000 + CODE_TTL_SECS + 1).unwrap_err();
        assert!(err.to_string().contains("scaduto"));
    }

    #[test]
    fn sas_is_symmetric() {
        let sdp_a = "v=0\r\na=fingerprint:sha-256 11:22\r\n";
        let sdp_b = "v=0\r\na=fingerprint:sha-256 AA:BB\r\n";
        assert_eq!(compute_sas(sdp_a, sdp_b), compute_sas(sdp_b, sdp_a));
    }
}
