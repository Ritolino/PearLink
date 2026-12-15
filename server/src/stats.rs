use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_MEMORY_ENTRIES: usize = 1000;
const MAX_DISK_ENTRIES: usize = 5000;
const MAX_REPORT_BYTES: u64 = 10 * 1024 * 1024 * 1024 * 1024; // 10 TiB sanity cap

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TransferLogEntry {
    pub ts_unix: u64,
    pub ts_iso: String,
    pub client_ip: String,
    pub bytes: u64,
    pub duration_secs: f64,
    pub avg_mb_s: f64,
    pub conn_kind: String,
    pub ok: bool,
    #[serde(default)]
    pub user_id: Option<String>,
    #[serde(default)]
    pub user_label: Option<String>,
    #[serde(default)]
    pub role: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PersistedSettings {
    retention_days: u64,
    #[serde(default)]
    auto_suspend_multi_ip: Option<bool>,
}

#[derive(Debug, Clone, Serialize)]
pub struct StatsSummary {
    pub active_rooms: usize,
    pub transfers_total: usize,
    pub bytes_total: u64,
    pub avg_speed_mb_s: f64,
    pub last_transfer_at: Option<String>,
    pub retention_days: u64,
    pub dashboard_enabled: bool,
    pub log_enabled: bool,
    pub user_management_enabled: bool,
    pub auto_suspend_multi_ip: bool,
    pub banned_ips_count: usize,
}

pub struct StatsStore {
    entries: Vec<TransferLogEntry>,
    log_enabled: bool,
    dashboard_enabled: bool,
    retention_days: u64,
    data_dir: PathBuf,
}

impl StatsStore {
    pub fn new(
        log_enabled: bool,
        dashboard_enabled: bool,
        default_retention_days: u64,
        data_dir: PathBuf,
    ) -> Self {
        let mut retention_days = default_retention_days.clamp(1, 365);
        let mut entries = Vec::new();

        if log_enabled || dashboard_enabled {
            let settings_path = data_dir.join("settings.json");
            if let Ok(raw) = fs::read_to_string(&settings_path) {
                if let Ok(s) = serde_json::from_str::<PersistedSettings>(&raw) {
                    retention_days = s.retention_days.clamp(1, 365);
                }
            }
        }

        if log_enabled {
            let log_path = data_dir.join("transfers.jsonl");
            if let Ok(raw) = fs::read_to_string(&log_path) {
                for line in raw.lines() {
                    if let Ok(entry) = serde_json::from_str::<TransferLogEntry>(line) {
                        entries.push(entry);
                    }
                }
            }
        }

        let mut store = Self {
            entries,
            log_enabled,
            dashboard_enabled,
            retention_days,
            data_dir,
        };
        store.prune_expired();
        store
    }

    pub fn load_persisted_auto_suspend(data_dir: &Path) -> Option<bool> {
        let raw = fs::read_to_string(data_dir.join("settings.json")).ok()?;
        let s = serde_json::from_str::<PersistedSettings>(&raw).ok()?;
        s.auto_suspend_multi_ip
    }

    pub fn is_collecting(&self) -> bool {
        self.log_enabled || self.dashboard_enabled
    }

    pub fn record_transfer(
        &mut self,
        ip: IpAddr,
        bytes: u64,
        duration_secs: f64,
        avg_mb_s: f64,
        conn_kind: String,
        ok: bool,
        user_id: Option<String>,
        user_label: Option<String>,
        role: Option<String>,
    ) {
        if !self.is_collecting() {
            return;
        }
        let ts_unix = now_unix_secs();
        let entry = TransferLogEntry {
            ts_unix,
            ts_iso: format_iso8601_utc(ts_unix),
            client_ip: ip.to_string(),
            bytes: bytes.min(MAX_REPORT_BYTES),
            duration_secs: duration_secs.clamp(0.0, 30.0 * 86_400.0),
            avg_mb_s: avg_mb_s.clamp(0.0, 100_000.0),
            conn_kind: conn_kind.chars().take(48).collect(),
            ok,
            user_id,
            user_label,
            role,
        };

        if self.log_enabled {
            let log_path = self.data_dir.join("transfers.jsonl");
            let _ = append_jsonl(&log_path, &entry);
            // Keep disk log bounded at MAX_DISK_ENTRIES
            if let Ok(raw) = fs::read_to_string(&log_path) {
                let count = raw.lines().count();
                if count > MAX_DISK_ENTRIES {
                    let keep_from = count - MAX_DISK_ENTRIES;
                    let trimmed: String = raw
                        .lines()
                        .skip(keep_from)
                        .map(|l| format!("{l}\n"))
                        .collect();
                    let _ = fs::write(&log_path, trimmed);
                }
            }
        }

        self.entries.push(entry);
        if self.entries.len() > MAX_MEMORY_ENTRIES {
            let drop_n = self.entries.len() - MAX_MEMORY_ENTRIES;
            self.entries.drain(0..drop_n);
        }
    }

    pub fn set_settings(&mut self, days: u64, auto_suspend_multi_ip: Option<bool>) -> u64 {
        self.retention_days = days.clamp(1, 365);
        if self.log_enabled || self.dashboard_enabled {
            let _ = fs::create_dir_all(&self.data_dir);
            let existing = fs::read_to_string(self.data_dir.join("settings.json"))
                .ok()
                .and_then(|r| serde_json::from_str::<PersistedSettings>(&r).ok())
                .and_then(|s| s.auto_suspend_multi_ip);
            if let Ok(json) = serde_json::to_string_pretty(&PersistedSettings {
                retention_days: self.retention_days,
                auto_suspend_multi_ip: auto_suspend_multi_ip.or(existing),
            }) {
                let _ = fs::write(self.data_dir.join("settings.json"), json);
            }
        }
        self.prune_expired();
        self.retention_days
    }

    pub fn prune_expired(&mut self) {
        if !self.is_collecting() {
            return;
        }
        let cutoff = now_unix_secs().saturating_sub(self.retention_days * 86_400);
        let before = self.entries.len();
        self.entries.retain(|e| e.ts_unix >= cutoff);

        if self.log_enabled && self.entries.len() != before {
            let _ = rewrite_jsonl(&self.data_dir.join("transfers.jsonl"), &self.entries);
        }
    }

    pub fn summary(
        &self,
        active_rooms: usize,
        user_management_enabled: bool,
        auto_suspend_multi_ip: bool,
        banned_ips_count: usize,
    ) -> StatsSummary {
        let transfers_total = self.entries.len();
        let bytes_total: u64 = self.entries.iter().map(|e| e.bytes).sum();
        let ok_speeds: Vec<f64> = self
            .entries
            .iter()
            .filter(|e| e.ok && e.avg_mb_s > 0.0)
            .map(|e| e.avg_mb_s)
            .collect();
        let avg_speed_mb_s = if ok_speeds.is_empty() {
            0.0
        } else {
            let sum: f64 = ok_speeds.iter().sum();
            ((sum / ok_speeds.len() as f64) * 100.0).round() / 100.0
        };
        let last_transfer_at = self.entries.last().map(|e| e.ts_iso.clone());

        StatsSummary {
            active_rooms,
            transfers_total,
            bytes_total,
            avg_speed_mb_s,
            last_transfer_at,
            retention_days: self.retention_days,
            dashboard_enabled: self.dashboard_enabled,
            log_enabled: self.log_enabled,
            user_management_enabled,
            auto_suspend_multi_ip,
            banned_ips_count,
        }
    }

    pub fn recent_logs(&self, limit: usize) -> Vec<TransferLogEntry> {
        self.entries.iter().rev().take(limit).cloned().collect()
    }
}

fn append_jsonl(path: &Path, entry: &TransferLogEntry) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut f = OpenOptions::new().create(true).append(true).open(path)?;
    let line = serde_json::to_string(entry)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    writeln!(f, "{line}")
}

fn rewrite_jsonl(path: &Path, entries: &[TransferLogEntry]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut out = String::new();
    for e in entries {
        if let Ok(line) = serde_json::to_string(e) {
            out.push_str(&line);
            out.push('\n');
        }
    }
    fs::write(path, out)
}

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// Converts Unix timestamp (seconds) to `YYYY-MM-DDTHH:MM:SSZ` without external crates.
pub fn format_iso8601_utc(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let h = rem / 3600;
    let m = (rem % 3600) / 60;
    let s = rem % 60;

    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    let yr = if mo <= 2 { y + 1 } else { y };

    format!("{yr:04}-{mo:02}-{d:02}T{h:02}:{m:02}:{s:02}Z")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    #[test]
    fn stats_record_summary_and_retention() {
        let dir = std::env::temp_dir().join(format!("pearlink_stats_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);

        let mut store = StatsStore::new(true, true, 7, dir.clone());
        store.record_transfer(
            IpAddr::V4(Ipv4Addr::new(192, 168, 1, 50)),
            1024 * 1024 * 100,
            2.0,
            50.0,
            "LAN (same network)".to_string(),
            true,
            None,
            None,
            Some("send".to_string()),
        );
        let s = store.summary(1, false, false, 0);
        assert_eq!(s.active_rooms, 1);
        assert_eq!(s.transfers_total, 1);
        assert_eq!(s.bytes_total, 1024 * 1024 * 100);
        assert_eq!(s.avg_speed_mb_s, 50.0);
        assert_eq!(s.retention_days, 7);

        assert_eq!(store.set_settings(14, None), 14);
        let reloaded = StatsStore::new(true, true, 7, dir.clone());
        assert_eq!(reloaded.summary(0, false, false, 0).retention_days, 14);
        assert_eq!(reloaded.summary(0, false, false, 0).transfers_total, 1);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn iso8601_formatting_epoch_and_known_date() {
        assert_eq!(format_iso8601_utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(format_iso8601_utc(1_700_000_000), "2023-11-14T22:13:20Z");
    }
}
