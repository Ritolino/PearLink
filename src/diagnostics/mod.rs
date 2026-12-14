use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Default)]
pub struct DiagnosticLog {
    entries: Arc<Mutex<Vec<String>>>,
}

impl DiagnosticLog {
    pub fn push(&self, msg: &str) {
        let safe = redact_sensitive(msg);
        if let Ok(mut guard) = self.entries.lock() {
            if guard.len() >= 200 {
                guard.remove(0);
            }
            guard.push(safe);
        }
    }

    pub fn export_text(&self) -> String {
        let header = format!(
            "Peralink v{} — Diagnostics (IPs and codes redacted)\n--------------------------------------------------\n",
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

/// Redacts IPv4 literals and full Peralink signaling codes from diagnostic strings
/// so ordinary logs never expose network addresses or invite tokens.
pub fn redact_sensitive(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for token in input.split_inclusive(char::is_whitespace) {
        let trimmed = token.trim_end_matches(char::is_whitespace);
        let ws = &token[trimmed.len()..];
        if trimmed.starts_with("DLO1-") || trimmed.starts_with("DLA1-") {
            out.push_str("[REDACTED_CODE]");
        } else if looks_like_ipv4_or_ep(trimmed) {
            out.push_str("[REDACTED_ADDR]");
        } else {
            out.push_str(trimmed);
        }
        out.push_str(ws);
    }
    out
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
}
