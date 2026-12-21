use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_MEMORY_ENTRIES: usize = 1000;
const MAX_DISK_ENTRIES: usize = 5000;
const MAX_REPORT_BYTES: u64 = 10 * 1024 * 1024 * 1024 * 1024; // 10 TiB sanity cap
const MAX_DIAG_LOG_BYTES: usize = 32 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TransferLogEntry {
    #[serde(default)]
    pub id: Option<String>,
    pub ts_unix: u64,
    pub ts_iso: String,
    #[serde(default)]
    pub client_ip: String,
    pub bytes: u64,
    pub duration_secs: f64,
    pub avg_mb_s: f64,
    pub conn_kind: String,
    pub ok: bool,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub total_bytes: Option<u64>,
    #[serde(default)]
    pub error_reason: Option<String>,
    #[serde(default)]
    pub user_id: Option<String>,
    #[serde(default)]
    pub user_label: Option<String>,
    #[serde(default)]
    pub role: Option<String>,
    #[serde(default)]
    pub transfer_id: Option<String>,
    #[serde(default)]
    pub sender_ip: Option<String>,
    #[serde(default)]
    pub sender_user_id: Option<String>,
    #[serde(default)]
    pub sender_label: Option<String>,
    #[serde(default)]
    pub receiver_ip: Option<String>,
    #[serde(default)]
    pub receiver_user_id: Option<String>,
    #[serde(default)]
    pub receiver_label: Option<String>,
    #[serde(default)]
    pub sender_diag_log: Option<String>,
    #[serde(default)]
    pub receiver_diag_log: Option<String>,
}

pub struct TransferReportInput {
    pub transfer_id: Option<String>,
    pub ip: IpAddr,
    pub bytes: u64,
    pub duration_secs: f64,
    pub avg_mb_s: f64,
    pub conn_kind: String,
    pub ok: bool,
    pub resumed: bool,
    pub cancelled: bool,
    pub total_bytes: Option<u64>,
    pub error_reason: Option<String>,
    pub diag_log: Option<String>,
    pub user_id: Option<String>,
    pub user_label: Option<String>,
    pub role: &'static str,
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

        let mut changed_on_load = false;
        if log_enabled {
            let log_path = data_dir.join("transfers.jsonl");
            if let Ok(raw) = fs::read_to_string(&log_path) {
                for line in raw.lines() {
                    if let Ok(entry) = serde_json::from_str::<TransferLogEntry>(line) {
                        entries.push(entry);
                    }
                }
            }
            let (coalesced, changed) = normalize_and_coalesce_legacy(entries);
            entries = coalesced;
            changed_on_load = changed;
        }

        let mut store = Self {
            entries,
            log_enabled,
            dashboard_enabled,
            retention_days,
            data_dir,
        };
        if changed_on_load && store.log_enabled {
            let _ = rewrite_jsonl(&store.data_dir.join("transfers.jsonl"), &store.entries);
        }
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

    pub fn record_transfer(&mut self, input: TransferReportInput) {
        if !self.is_collecting() {
            return;
        }
        let clamped_bytes = input.bytes.min(MAX_REPORT_BYTES);
        let clamped_total = input.total_bytes.map(|t| t.min(MAX_REPORT_BYTES));
        let clamped_dur = input.duration_secs.clamp(0.0, 30.0 * 86_400.0);
        let clamped_speed = input.avg_mb_s.clamp(0.0, 100_000.0);
        let clamped_kind: String = input.conn_kind.chars().take(48).collect();
        let clamped_err = input
            .error_reason
            .map(|s| s.chars().take(240).collect::<String>())
            .filter(|s| !s.is_empty());
        let clamped_diag = if !input.ok && !input.cancelled {
            input.diag_log.map(|s| truncate_utf8(&s, MAX_DIAG_LOG_BYTES))
        } else {
            None
        };
        let ip_str = input.ip.to_string();
        let incoming_status = determine_status(input.ok, input.resumed, input.cancelled);
        let is_send = input.role == "send";

        if let Some(ref tid) = input.transfer_id {
            if let Some(existing) = self
                .entries
                .iter_mut()
                .rev()
                .take(64)
                .find(|e| e.transfer_id.as_deref() == Some(tid.as_str()))
            {
                if existing.id.is_none() {
                    existing.id = Some(tid.clone());
                }
                if is_send {
                    if existing.sender_ip.is_none() {
                        existing.sender_ip = Some(ip_str);
                        existing.sender_user_id = input.user_id;
                        existing.sender_label = input.user_label;
                    }
                    if existing.sender_diag_log.is_none() {
                        existing.sender_diag_log = clamped_diag;
                    }
                } else {
                    if existing.receiver_ip.is_none() {
                        existing.receiver_ip = Some(ip_str);
                        existing.receiver_user_id = input.user_id;
                        existing.receiver_label = input.user_label;
                    }
                    if existing.receiver_diag_log.is_none() {
                        existing.receiver_diag_log = clamped_diag;
                    }
                }
                existing.bytes = existing.bytes.max(clamped_bytes);
                existing.total_bytes = existing.total_bytes.or(clamped_total);
                existing.duration_secs = existing.duration_secs.max(clamped_dur);
                existing.ok = existing.ok && input.ok;
                existing.status = Some(merge_status(
                    existing.status.as_deref(),
                    existing.ok,
                    incoming_status,
                ));
                if existing.error_reason.is_none() {
                    existing.error_reason = clamped_err;
                }
                if existing.ok {
                    existing.sender_diag_log = None;
                    existing.receiver_diag_log = None;
                }
                existing.avg_mb_s = merge_speed(existing.avg_mb_s, clamped_speed);
                if existing.conn_kind.is_empty() {
                    existing.conn_kind = clamped_kind;
                }

                if self.log_enabled {
                    let _ = rewrite_jsonl(&self.data_dir.join("transfers.jsonl"), &self.entries);
                }
                return;
            }
        }

        let ts_unix = now_unix_secs();
        let entry_id = input
            .transfer_id
            .clone()
            .unwrap_or_else(|| format!("log-{ts_unix}-{}", self.entries.len()));
        let entry = TransferLogEntry {
            id: Some(entry_id),
            ts_unix,
            ts_iso: format_iso8601_utc(ts_unix),
            client_ip: ip_str.clone(),
            bytes: clamped_bytes,
            duration_secs: clamped_dur,
            avg_mb_s: clamped_speed,
            conn_kind: clamped_kind,
            ok: input.ok,
            status: Some(incoming_status.to_string()),
            total_bytes: clamped_total,
            error_reason: clamped_err,
            user_id: input.user_id.clone(),
            user_label: input.user_label.clone(),
            role: Some(input.role.to_string()),
            transfer_id: input.transfer_id,
            sender_ip: is_send.then(|| ip_str.clone()),
            sender_user_id: if is_send { input.user_id.clone() } else { None },
            sender_label: if is_send { input.user_label.clone() } else { None },
            receiver_ip: (!is_send).then_some(ip_str),
            receiver_user_id: if !is_send { input.user_id } else { None },
            receiver_label: if !is_send { input.user_label } else { None },
            sender_diag_log: if is_send { clamped_diag.clone() } else { None },
            receiver_diag_log: if !is_send { clamped_diag } else { None },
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

    pub fn delete_entry(&mut self, id: &str) -> bool {
        let before = self.entries.len();
        self.entries
            .retain(|e| e.id.as_deref() != Some(id) && e.transfer_id.as_deref() != Some(id));
        let removed = self.entries.len() != before;
        if removed && self.log_enabled {
            let _ = rewrite_jsonl(&self.data_dir.join("transfers.jsonl"), &self.entries);
        }
        removed
    }

    pub fn get_diag_log(&self, id: &str, side: &str) -> Option<&str> {
        let entry = self
            .entries
            .iter()
            .rev()
            .find(|e| e.id.as_deref() == Some(id) || e.transfer_id.as_deref() == Some(id))?;
        match side {
            "sender" => entry.sender_diag_log.as_deref(),
            "receiver" => entry.receiver_diag_log.as_deref(),
            _ => None,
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
        let avg_speed_mb_s = weighted_avg_speed(&self.entries);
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

fn weighted_avg_speed(entries: &[TransferLogEntry]) -> f64 {
    const MIN_SPEED_SAMPLE_BYTES: u64 = 1024 * 1024; // 1 MiB
    let mut weighted_sum = 0.0_f64;
    let mut weight_bytes = 0.0_f64;

    for e in entries
        .iter()
        .filter(|e| e.ok && e.avg_mb_s > 0.0 && e.bytes >= MIN_SPEED_SAMPLE_BYTES)
    {
        let w = e.bytes as f64;
        weighted_sum += e.avg_mb_s * w;
        weight_bytes += w;
    }
    if weight_bytes == 0.0 {
        for e in entries.iter().filter(|e| e.ok && e.avg_mb_s > 0.0 && e.bytes > 0) {
            let w = e.bytes as f64;
            weighted_sum += e.avg_mb_s * w;
            weight_bytes += w;
        }
    }
    if weight_bytes == 0.0 {
        0.0
    } else {
        ((weighted_sum / weight_bytes) * 100.0).round() / 100.0
    }
}

fn determine_status(ok: bool, resumed: bool, cancelled: bool) -> &'static str {
    if ok {
        if resumed {
            "resumed"
        } else {
            "ok"
        }
    } else if cancelled {
        "cancelled"
    } else {
        "failed"
    }
}

fn merge_status(existing: Option<&str>, combined_ok: bool, incoming: &str) -> String {
    if combined_ok {
        if existing == Some("resumed") || incoming == "resumed" {
            "resumed".to_string()
        } else {
            "ok".to_string()
        }
    } else if existing == Some("failed") || incoming == "failed" {
        "failed".to_string()
    } else {
        "cancelled".to_string()
    }
}

fn truncate_utf8(s: &str, max_bytes: usize) -> String {
    if s.len() <= max_bytes {
        return s.to_string();
    }
    let mut end = max_bytes;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].to_string()
}

fn merge_speed(a: f64, b: f64) -> f64 {
    if a > 0.0 && b > 0.0 {
        (((a + b) / 2.0) * 100.0).round() / 100.0
    } else if a > 0.0 {
        a
    } else {
        b
    }
}

fn normalize_and_coalesce_legacy(entries: Vec<TransferLogEntry>) -> (Vec<TransferLogEntry>, bool) {
    let mut out: Vec<TransferLogEntry> = Vec::with_capacity(entries.len());
    let mut changed = false;

    for (idx, mut entry) in entries.into_iter().enumerate() {
        if entry.id.is_none() {
            entry.id = entry
                .transfer_id
                .clone()
                .or_else(|| Some(format!("log-{}-{idx}", entry.ts_unix)));
            changed = true;
        }
        if entry.status.is_none() {
            entry.status = Some(if entry.ok { "ok" } else { "failed" }.to_string());
        }
        if entry.transfer_id.is_none() && entry.sender_ip.is_none() && entry.receiver_ip.is_none() {
            let role = entry.role.as_deref().unwrap_or("send");
            if role == "recv" {
                entry.receiver_ip = (!entry.client_ip.is_empty()).then(|| entry.client_ip.clone());
                entry.receiver_user_id = entry.user_id.clone();
                entry.receiver_label = entry.user_label.clone();
            } else {
                entry.sender_ip = (!entry.client_ip.is_empty()).then(|| entry.client_ip.clone());
                entry.sender_user_id = entry.user_id.clone();
                entry.sender_label = entry.user_label.clone();
            }

            let is_send = role != "recv";
            if let Some(prev) = out.iter_mut().rev().take(8).find(|p| {
                p.transfer_id.is_none()
                    && p.bytes == entry.bytes
                    && p.ok == entry.ok
                    && p.ts_unix.abs_diff(entry.ts_unix) <= 5
                    && if is_send {
                        p.sender_ip.is_none() && p.receiver_ip.is_some()
                    } else {
                        p.receiver_ip.is_none() && p.sender_ip.is_some()
                    }
            }) {
                if is_send {
                    prev.sender_ip = entry.sender_ip;
                    prev.sender_user_id = entry.sender_user_id;
                    prev.sender_label = entry.sender_label;
                } else {
                    prev.receiver_ip = entry.receiver_ip;
                    prev.receiver_user_id = entry.receiver_user_id;
                    prev.receiver_label = entry.receiver_label;
                }
                prev.duration_secs = prev.duration_secs.max(entry.duration_secs);
                prev.avg_mb_s = merge_speed(prev.avg_mb_s, entry.avg_mb_s);
                changed = true;
                continue;
            }
        }
        out.push(entry);
    }

    (out, changed)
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
        store.record_transfer(TransferReportInput {
            transfer_id: Some("tid-1".to_string()),
            ip: IpAddr::V4(Ipv4Addr::new(192, 168, 1, 50)),
            bytes: 1024 * 1024 * 100,
            duration_secs: 2.0,
            avg_mb_s: 50.0,
            conn_kind: "LAN (same network)".to_string(),
            ok: true,
            resumed: false,
            cancelled: false,
            total_bytes: Some(1024 * 1024 * 100),
            error_reason: None,
            diag_log: None,
            user_id: None,
            user_label: None,
            role: "send",
        });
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

    #[test]
    fn paired_reports_merge_into_single_transfer() {
        let dir = std::env::temp_dir().join(format!("pearlink_paired_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);

        let bytes = 208 * 1024 * 1024 * 1024_u64;
        let mut store = StatsStore::new(true, true, 7, dir.clone());
        store.record_transfer(TransferReportInput {
            transfer_id: Some("pair-abc".to_string()),
            ip: IpAddr::V4(Ipv4Addr::new(198, 51, 100, 10)),
            bytes,
            duration_secs: 100.3,
            avg_mb_s: 77.06,
            conn_kind: "Direct Internet".to_string(),
            ok: true,
            resumed: true,
            cancelled: false,
            total_bytes: Some(bytes),
            error_reason: None,
            diag_log: None,
            user_id: Some("u1".to_string()),
            user_label: Some("PeerA".to_string()),
            role: "send",
        });
        store.record_transfer(TransferReportInput {
            transfer_id: Some("pair-abc".to_string()),
            ip: IpAddr::V4(Ipv4Addr::new(203, 0, 113, 20)),
            bytes,
            duration_secs: 100.2,
            avg_mb_s: 77.08,
            conn_kind: "Direct Internet".to_string(),
            ok: true,
            resumed: false,
            cancelled: false,
            total_bytes: Some(bytes),
            error_reason: None,
            diag_log: None,
            user_id: Some("u2".to_string()),
            user_label: Some("PeerB".to_string()),
            role: "recv",
        });

        let s = store.summary(0, true, false, 0);
        assert_eq!(s.transfers_total, 1);
        assert_eq!(s.bytes_total, bytes);
        let logs = store.recent_logs(10);
        assert_eq!(logs.len(), 1);
        assert_eq!(logs[0].sender_label.as_deref(), Some("PeerA"));
        assert_eq!(logs[0].receiver_label.as_deref(), Some("PeerB"));
        assert_eq!(logs[0].status.as_deref(), Some("resumed"));

        let reloaded = StatsStore::new(true, true, 7, dir.clone());
        assert_eq!(reloaded.summary(0, true, false, 0).transfers_total, 1);
        assert_eq!(reloaded.summary(0, true, false, 0).bytes_total, bytes);

        assert!(store.delete_entry("pair-abc"));
        assert_eq!(store.summary(0, true, false, 0).transfers_total, 0);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_unpaired_jsonl_entries_coalesce_on_load() {
        let dir = std::env::temp_dir().join(format!("pearlink_legacy_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let now = now_unix_secs();
        let iso = format_iso8601_utc(now);
        let bytes = 208_800_000_000_u64;
        let line1 = format!(
            r#"{{"ts_unix":{now},"ts_iso":"{iso}","client_ip":"198.51.100.10","bytes":{bytes},"duration_secs":100.3,"avg_mb_s":77.06,"conn_kind":"Direct Internet","ok":true,"user_id":"u1","user_label":"PeerA","role":"send"}}"#
        );
        let line2 = format!(
            r#"{{"ts_unix":{},"ts_iso":"{iso}","client_ip":"203.0.113.20","bytes":{bytes},"duration_secs":100.2,"avg_mb_s":77.08,"conn_kind":"Direct Internet","ok":true,"user_id":"u2","user_label":"PeerB","role":"recv"}}"#,
            now + 1
        );
        fs::write(dir.join("transfers.jsonl"), format!("{line1}\n{line2}\n")).unwrap();

        let store = StatsStore::new(true, true, 7, dir.clone());
        let s = store.summary(0, true, false, 0);
        assert_eq!(s.transfers_total, 1);
        assert_eq!(s.bytes_total, bytes);
        let logs = store.recent_logs(10);
        assert_eq!(logs[0].sender_label.as_deref(), Some("PeerA"));
        assert_eq!(logs[0].receiver_label.as_deref(), Some("PeerB"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn tiny_transfers_do_not_skew_weighted_avg_speed() {
        let dir = std::env::temp_dir().join(format!("pearlink_tiny_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);

        let mut store = StatsStore::new(false, true, 7, dir.clone());
        store.record_transfer(TransferReportInput {
            transfer_id: Some("big-1".to_string()),
            ip: IpAddr::V4(Ipv4Addr::new(198, 51, 100, 10)),
            bytes: 10 * 1024 * 1024 * 1024, // 10 GiB
            duration_secs: 130.0,
            avg_mb_s: 78.0,
            conn_kind: "Direct Internet".to_string(),
            ok: true,
            resumed: false,
            cancelled: false,
            total_bytes: None,
            error_reason: None,
            diag_log: None,
            user_id: None,
            user_label: None,
            role: "send",
        });
        store.record_transfer(TransferReportInput {
            transfer_id: Some("tiny-1".to_string()),
            ip: IpAddr::V4(Ipv4Addr::new(198, 51, 100, 11)),
            bytes: 2700, // 2.7 KB
            duration_secs: 0.02,
            avg_mb_s: 0.12,
            conn_kind: "Direct Internet".to_string(),
            ok: true,
            resumed: false,
            cancelled: false,
            total_bytes: None,
            error_reason: None,
            diag_log: None,
            user_id: None,
            user_label: None,
            role: "send",
        });

        let s = store.summary(0, false, false, 0);
        assert_eq!(s.avg_speed_mb_s, 78.0);
    }
}
