use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Default)]
pub struct DiagnosticLog {
    entries: Arc<Mutex<Vec<String>>>,
}

impl DiagnosticLog {
    pub fn push(&self, msg: &str) {
        let safe = redact_sensitive(msg);
        let (_, _, _, hh, mm, ss) = utc_now_ymdhms();
        let line = format!("[{hh:02}:{mm:02}:{ss:02}] {safe}");
        if let Ok(mut guard) = self.entries.lock() {
            if guard.len() >= 200 {
                guard.remove(0);
            }
            guard.push(line);
        }
    }

    pub fn export_text(&self) -> String {
        let header = format!(
            "PearLink v{} — Diagnostics (UTC, IPs and codes redacted)\n--------------------------------------------------\n",
            env!("CARGO_PKG_VERSION")
        );
        let body = self
            .entries
            .lock()
            .map(|g| g.join("\n"))
            .unwrap_or_default();
        format!("{header}{body}\n")
    }
}

/// Redacts IPv4 literals and full PearLink signaling codes from diagnostic strings
/// so ordinary logs never expose network addresses or invite tokens.
pub fn redact_sensitive(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut redact_next = false;
    for token in input.split_inclusive(char::is_whitespace) {
        let trimmed = token.trim_end_matches(char::is_whitespace);
        let ws = &token[trimmed.len()..];
        if redact_next {
            out.push_str("[REDACTED_TOKEN]");
            redact_next = false;
        } else if trimmed.eq_ignore_ascii_case("Bearer") {
            out.push_str(trimmed);
            redact_next = true;
        } else if trimmed.starts_with("DLO1-") || trimmed.starts_with("DLA1-") {
            out.push_str("[REDACTED_CODE]");
        } else if looks_like_short_code(trimmed) {
            out.push_str("[REDACTED_PIN]");
        } else if looks_like_ipv4_or_ep(trimmed) {
            out.push_str("[REDACTED_ADDR]");
        } else {
            out.push_str(trimmed);
        }
        out.push_str(ws);
    }
    out
}

fn looks_like_short_code(token: &str) -> bool {
    let clean = token.trim_matches(|c: char| matches!(c, '(' | ')' | '[' | ']' | ',' | ';' | '"' | '.'));
    let bytes = clean.as_bytes();
    bytes.len() == 7
        && bytes[3] == b'-'
        && bytes[..3].iter().all(|b| b.is_ascii_digit())
        && bytes[4..].iter().all(|b| b.is_ascii_digit())
}

fn looks_like_ipv4_or_ep(token: &str) -> bool {
    let host = token
        .trim_matches(|c: char| matches!(c, '(' | ')' | '[' | ']' | ',' | ';' | '"'))
        .split(':')
        .next()
        .unwrap_or("");
    let parts: Vec<&str> = host.split('.').collect();
    parts.len() == 4 && parts.iter().all(|p| !p.is_empty() && p.parse::<u8>().is_ok())
}

/// Howard Hinnant's civil-from-days algorithm returning UTC (year, month, day, hour, min, sec).
fn utc_now_ymdhms() -> (i64, u32, u32, u32, u32, u32) {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400) as u32;
    let hh = rem / 3_600;
    let mm = (rem % 3_600) / 60;
    let ss = rem % 60;

    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + if m <= 2 { 1 } else { 0 };
    (year, m as u32, d as u32, hh, mm, ss)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_ips_and_codes() {
        let raw = "connect to 192.168.1.45:5000 with DLO1-abcdef123456";
        let red = redact_sensitive(raw);
        assert!(!red.contains("192.168.1.45"));
        assert!(!red.contains("DLO1-abcdef"));
        assert!(red.contains("[REDACTED_ADDR]"));
        assert!(red.contains("[REDACTED_CODE]"));
    }

    #[test]
    fn push_adds_timestamp_and_redacts() {
        let log = DiagnosticLog::default();
        log.push("STUN peer 203.0.113.5:41234 token Bearer secret123 code DLO1-abc code DLA1-xyz");
        let text = log.export_text();
        assert!(text.contains("Diagnostics (UTC, IPs and codes redacted)"));
        assert!(text.contains("[") && text.contains(":"));
        assert!(!text.contains("203.0.113.5"));
        assert!(!text.contains("secret123"));
        assert!(!text.contains("DLO1-abc"));
        assert!(!text.contains("DLA1-xyz"));
        assert!(text.contains("[REDACTED_ADDR]"));
        assert!(text.contains("[REDACTED_TOKEN]"));
        assert!(text.contains("[REDACTED_CODE]"));
    }
}
