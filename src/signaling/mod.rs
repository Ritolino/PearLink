use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use miniz_oxide::deflate::compress_to_vec;
use miniz_oxide::inflate::decompress_to_vec;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::net::SocketAddr;
use std::time::{SystemTime, UNIX_EPOCH};
use thiserror::Error;

pub const OFFER_PREFIX: &str = "DLO1-";
pub const ANSWER_PREFIX: &str = "DLA1-";
pub const CODE_VERSION: u8 = 1;
pub const CODE_TTL_SECS: u64 = 30 * 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CodeKind {
    Offer,
    Answer,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignalingCode {
    pub v: u8,
    pub kind: CodeKind,
    pub created: u64,
    pub pub_ep: Option<SocketAddr>,
    pub priv_ep: SocketAddr,
    pub fp: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub nick: String,
}

#[derive(Debug, Error)]
pub enum SignalingError {
    #[error("Il codice è vuoto.")]
    Empty,
    #[error("Formato del codice non riconosciuto. Assicurati di averlo copiato tutto.")]
    UnknownPrefix,
    #[error("Questo è un codice di risposta, non un codice di connessione.")]
    ExpectedOfferGotAnswer,
    #[error("Questo è un codice di connessione, non un codice di risposta.")]
    ExpectedAnswerGotOffer,
    #[error("Codice corrotto o troncato.")]
    Corrupted,
    #[error("Versione del codice non supportata ({0}).")]
    UnsupportedVersion(u8),
    #[error("Codice scaduto (più vecchio di 30 minuti). Generane uno nuovo.")]
    Expired,
    #[error("Impronta TLS nel codice non valida.")]
    InvalidFingerprint,
}

pub fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub fn encode_code(code: &SignalingCode) -> Result<String, SignalingError> {
    if !is_valid_fp(&code.fp) {
        return Err(SignalingError::InvalidFingerprint);
    }
    let mut normalized = code.clone();
    normalized.v = CODE_VERSION;
    normalized.nick = sanitize_nick(&code.nick);
    let json = serde_json::to_vec(&normalized).map_err(|_| SignalingError::Corrupted)?;
    let compressed = compress_to_vec(&json, 6);
    let b64 = URL_SAFE_NO_PAD.encode(compressed);
    let prefix = match code.kind {
        CodeKind::Offer => OFFER_PREFIX,
        CodeKind::Answer => ANSWER_PREFIX,
    };
    Ok(format!("{prefix}{b64}"))
}

pub fn decode_code(raw: &str, expected: CodeKind) -> Result<SignalingCode, SignalingError> {
    decode_code_at(raw, expected, now_unix_secs())
}

pub fn decode_code_at(
    raw: &str,
    expected: CodeKind,
    now_secs: u64,
) -> Result<SignalingCode, SignalingError> {
    let clean: String = raw.chars().filter(|c| !c.is_whitespace()).collect();
    if clean.is_empty() {
        return Err(SignalingError::Empty);
    }

    let (actual_kind, body) = if let Some(rest) = clean.strip_prefix(OFFER_PREFIX) {
        (CodeKind::Offer, rest)
    } else if let Some(rest) = clean.strip_prefix(ANSWER_PREFIX) {
        (CodeKind::Answer, rest)
    } else {
        return Err(SignalingError::UnknownPrefix);
    };

    if actual_kind != expected {
        return Err(match (expected, actual_kind) {
            (CodeKind::Offer, CodeKind::Answer) => SignalingError::ExpectedOfferGotAnswer,
            (CodeKind::Answer, CodeKind::Offer) => SignalingError::ExpectedAnswerGotOffer,
            _ => unreachable!(),
        });
    }

    let compressed = URL_SAFE_NO_PAD
        .decode(body)
        .map_err(|_| SignalingError::Corrupted)?;
    let json = decompress_to_vec(&compressed).map_err(|_| SignalingError::Corrupted)?;
    let mut payload: SignalingCode =
        serde_json::from_slice(&json).map_err(|_| SignalingError::Corrupted)?;

    if payload.v != CODE_VERSION {
        return Err(SignalingError::UnsupportedVersion(payload.v));
    }
    if payload.kind != expected {
        return Err(SignalingError::Corrupted);
    }
    if now_secs.saturating_sub(payload.created) > CODE_TTL_SECS {
        return Err(SignalingError::Expired);
    }
    if !is_valid_fp(&payload.fp) {
        return Err(SignalingError::InvalidFingerprint);
    }
    payload.nick = sanitize_nick(&payload.nick);
    Ok(payload)
}

pub fn compute_sas(fp_a: &str, fp_b: &str) -> String {
    let mut fps = [fp_a.to_ascii_lowercase(), fp_b.to_ascii_lowercase()];
    fps.sort();
    let mut hasher = Sha256::new();
    hasher.update(fps[0].as_bytes());
    hasher.update(b"\n");
    hasher.update(fps[1].as_bytes());
    let digest = hasher.finalize();
    format!("{:02X}-{:02X}-{:02X}", digest[0], digest[1], digest[2])
}

fn is_valid_fp(fp: &str) -> bool {
    fp.len() == 64 && fp.bytes().all(|b| b.is_ascii_hexdigit())
}

fn sanitize_nick(raw: &str) -> String {
    raw.chars()
        .filter(|c| !c.is_control())
        .take(32)
        .collect::<String>()
        .trim()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_code(kind: CodeKind, created: u64) -> SignalingCode {
        SignalingCode {
            v: 1,
            kind,
            created,
            pub_ep: Some("203.0.113.5:41000".parse().unwrap()),
            priv_ep: "192.168.1.10:41000".parse().unwrap(),
            fp: "a".repeat(64),
            nick: "Leo".to_string(),
        }
    }

    #[test]
    fn roundtrip_with_whitespace() {
        let code = sample_code(CodeKind::Offer, 1_000);
        let encoded = encode_code(&code).unwrap();
        assert!(encoded.starts_with(OFFER_PREFIX));
        let wrapped = format!("  {}\n  {}  ", &encoded[..16], &encoded[16..]);
        let decoded = decode_code_at(&wrapped, CodeKind::Offer, 1_060).unwrap();
        assert_eq!(decoded, code);
    }

    #[test]
    fn rejects_wrong_kind_and_expired() {
        let ans = encode_code(&sample_code(CodeKind::Answer, 1_000)).unwrap();
        assert!(matches!(
            decode_code_at(&ans, CodeKind::Offer, 1_010),
            Err(SignalingError::ExpectedOfferGotAnswer)
        ));
        assert!(matches!(
            decode_code_at(&ans, CodeKind::Answer, 1_000 + CODE_TTL_SECS + 1),
            Err(SignalingError::Expired)
        ));
    }

    #[test]
    fn sas_is_order_independent() {
        let a = "0".repeat(64);
        let b = "f".repeat(64);
        assert_eq!(compute_sas(&a, &b), compute_sas(&b, &a));
    }
}
