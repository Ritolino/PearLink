use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Default)]
pub struct DiagnosticLog {
    entries: Arc<Mutex<Vec<String>>>,
    session_entries: Arc<Mutex<Vec<String>>>,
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
            guard.push(line.clone());
        }
        if let Ok(mut guard) = self.session_entries.lock() {
            if guard.len() >= 500 {
                guard.remove(0);
            }
            guard.push(line);
        }
    }

    /// Starts a fresh per-transfer diagnostic session (opt-in logging):
    /// clears the buffered session entries and records the session start.
    pub fn begin_transfer_session(&self, role: &str, mode: &str) {
        if let Ok(mut guard) = self.session_entries.lock() {
            guard.clear();
        }
        self.push(&format!("Session started (role={role}, mode={mode})"));
    }

    /// Saves the buffered (already redacted) per-transfer session log to disk.
    /// Returns `None` when logging is disabled, the buffer is empty, or the
    /// file could not be written. The filename never contains sensitive data.
    pub fn save_transfer_session(
        &self,
        enabled: bool,
        log_dir: &Path,
        role: &str,
        outcome: &str,
    ) -> Option<PathBuf> {
        if !enabled {
            return None;
        }
        let lines: Vec<String> = self
            .session_entries
            .lock()
            .map(|mut g| std::mem::take(&mut *g))
            .unwrap_or_default();
        if lines.is_empty() {
            return None;
        }
        fs::create_dir_all(log_dir).ok()?;
        let (year, month, day, hh, mm, ss) = utc_now_ymdhms();
        let name = format!(
            "pearlink-{year:04}{month:02}{day:02}-{hh:02}{mm:02}{ss:02}-{}-{}.log",
            sanitize_tag(role),
            sanitize_tag(outcome)
        );
        let path = log_dir.join(name);
        fs::write(&path, lines.join("\n") + "\n").ok()?;
        Some(path)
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

/// Keeps only `[A-Za-z0-9-_]` for safe filename tags; falls back to "unknown".
fn sanitize_tag(tag: &str) -> String {
    let clean: String = tag
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect();
    if clean.is_empty() {
        "unknown".to_string()
    } else {
        clean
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

    #[test]
    fn saves_redacted_transfer_session_log() {
        let dir = std::env::temp_dir().join(format!(
            "pearlink_diag_test_{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let log = DiagnosticLog::default();
        log.begin_transfer_session("send", "manual");
        log.push("peer 203.0.113.5:41234 token Bearer secret123 code DLO1-abc code DLA1-xyz");

        let saved = log
            .save_transfer_session(true, &dir, "send", "err")
            .expect("expected log file to be written");
        assert!(saved.exists());
        let content = fs::read_to_string(&saved).expect("read saved log");
        assert!(content.contains("Session started (role=send, mode=manual)"));
        assert!(!content.contains("203.0.113.5"));
        assert!(!content.contains("secret123"));
        assert!(!content.contains("DLO1-abc"));
        assert!(!content.contains("DLA1-xyz"));
        assert!(content.contains("[REDACTED_ADDR]"));
        assert!(content.contains("[REDACTED_TOKEN]"));
        assert!(content.contains("[REDACTED_CODE]"));

        // Disabled flag writes nothing.
        log.begin_transfer_session("recv", "server");
        assert!(log.save_transfer_session(false, &dir, "recv", "ok").is_none());

        let _ = fs::remove_dir_all(&dir);
    }
}
