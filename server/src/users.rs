use crate::stats::format_iso8601_utc;
use axum::http::{HeaderMap, StatusCode};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs;
use std::net::IpAddr;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum UserStatus {
    Active,
    Suspended,
    Banned,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IpSeen {
    pub ip: String,
    pub ts_unix: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BanRecord {
    pub ip: String,
    pub reason: String,
    pub banned_at_unix: u64,
    pub banned_at_iso: String,
    #[serde(default)]
    pub user_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserRecord {
    pub id: String,
    pub token_hash: String,
    pub token_prefix: String,
    pub label: String,
    pub custom_label_set: bool,
    pub status: UserStatus,
    pub created_at: u64,
    pub created_at_iso: String,
    pub last_seen_at: Option<u64>,
    pub last_seen_iso: Option<String>,
    pub last_ip: Option<String>,
    #[serde(default)]
    pub recent_ips: Vec<IpSeen>,
    #[serde(default)]
    pub anomaly_warning: Option<String>,
    pub bytes_sent: u64,
    pub bytes_received: u64,
    pub transfers_count: u64,
    pub avg_speed_mb_s: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct UserPublicView {
    pub id: String,
    pub token_prefix: String,
    pub label: String,
    pub custom_label_set: bool,
    pub status: UserStatus,
    pub created_at_iso: String,
    pub last_seen_iso: Option<String>,
    pub last_ip: Option<String>,
    pub recent_ip_count: usize,
    pub active_ip_count: usize,
    pub anomaly_warning: Option<String>,
    pub bytes_sent: u64,
    pub bytes_received: u64,
    pub transfers_count: u64,
    pub avg_speed_mb_s: f64,
}

#[derive(Debug, Clone)]
pub enum AuthOutcome {
    Master,
    Open,
    User {
        id: String,
        #[allow(dead_code)]
        label: String,
    },
    Rejected(StatusCode, &'static str),
}

pub struct SecurityStore {
    users: Vec<UserRecord>,
    bans: Vec<BanRecord>,
    active_ip_counts: HashMap<String, HashMap<String, usize>>,
    user_management_enabled: bool,
    auto_suspend_multi_ip: bool,
    persist_enabled: bool,
    data_dir: PathBuf,
}

impl SecurityStore {
    pub fn new(
        user_management_enabled: bool,
        auto_suspend_multi_ip: bool,
        persist_enabled: bool,
        data_dir: PathBuf,
    ) -> Self {
        let mut users = Vec::new();
        let mut bans = Vec::new();

        if persist_enabled {
            if user_management_enabled {
                if let Ok(raw) = fs::read_to_string(data_dir.join("users.json")) {
                    if let Ok(parsed) = serde_json::from_str::<Vec<UserRecord>>(&raw) {
                        users = parsed;
                    }
                }
            }
            if let Ok(raw) = fs::read_to_string(data_dir.join("bans.json")) {
                if let Ok(parsed) = serde_json::from_str::<Vec<BanRecord>>(&raw) {
                    bans = parsed;
                }
            }
        }

        Self {
            users,
            bans,
            active_ip_counts: HashMap::new(),
            user_management_enabled,
            auto_suspend_multi_ip,
            persist_enabled,
            data_dir,
        }
    }

    pub fn user_management_enabled(&self) -> bool {
        self.user_management_enabled
    }

    pub fn auto_suspend_multi_ip(&self) -> bool {
        self.auto_suspend_multi_ip
    }

    pub fn set_auto_suspend_multi_ip(&mut self, enabled: bool) {
        self.auto_suspend_multi_ip = enabled;
    }

    pub fn is_ip_banned(&self, ip: IpAddr) -> bool {
        let ip_str = ip.to_string();
        self.bans.iter().any(|b| b.ip == ip_str)
    }

    pub fn ban_ip_and_optional_token(
        &mut self,
        ip: IpAddr,
        user_id: Option<&str>,
        reason: &str,
    ) {
        let ip_str = ip.to_string();
        let now = now_unix_secs();
        if !self.bans.iter().any(|b| b.ip == ip_str) {
            self.bans.push(BanRecord {
                ip: ip_str,
                reason: reason.to_string(),
                banned_at_unix: now,
                banned_at_iso: format_iso8601_utc(now),
                user_id: user_id.map(|s| s.to_string()),
            });
            self.save_bans();
        }
        if let Some(uid) = user_id {
            if let Some(u) = self.users.iter_mut().find(|u| u.id == uid) {
                u.status = UserStatus::Banned;
                self.save_users();
            }
        }
    }

    pub fn unban_ip(&mut self, ip_str: &str) -> bool {
        let before = self.bans.len();
        let mut unbanned_uid: Option<String> = None;
        self.bans.retain(|b| {
            if b.ip == ip_str {
                if b.user_id.is_some() {
                    unbanned_uid = b.user_id.clone();
                }
                false
            } else {
                true
            }
        });
        let changed = self.bans.len() != before;
        if changed {
            self.save_bans();
            if let Some(uid) = unbanned_uid {
                if let Some(u) = self.users.iter_mut().find(|u| u.id == uid) {
                    if u.status == UserStatus::Banned {
                        u.status = UserStatus::Active;
                        self.save_users();
                    }
                }
            }
        }
        changed
    }

    pub fn list_bans(&self) -> Vec<BanRecord> {
        self.bans.clone()
    }

    pub fn authenticate(
        &self,
        headers: &HeaderMap,
        master_token: &Option<String>,
        ip: IpAddr,
    ) -> AuthOutcome {
        if self.is_ip_banned(ip) {
            return AuthOutcome::Rejected(StatusCode::FORBIDDEN, "IP permanently banned.");
        }

        let provided = extract_bearer(headers);

        if let Some(master) = master_token {
            if let Some(tok) = provided {
                if constant_time_eq(tok.as_bytes(), master.as_bytes()) {
                    return AuthOutcome::Master;
                }
            }
        }

        if self.user_management_enabled {
            if let Some(tok) = provided {
                let hash = sha256_hex(tok.as_bytes());
                if let Some(u) = self
                    .users
                    .iter()
                    .find(|u| constant_time_eq(u.token_hash.as_bytes(), hash.as_bytes()))
                {
                    return match u.status {
                        UserStatus::Active => AuthOutcome::User {
                            id: u.id.clone(),
                            label: u.label.clone(),
                        },
                        UserStatus::Suspended => AuthOutcome::Rejected(
                            StatusCode::FORBIDDEN,
                            "Token suspended by server administrator.",
                        ),
                        UserStatus::Banned => AuthOutcome::Rejected(
                            StatusCode::FORBIDDEN,
                            "Token permanently banned.",
                        ),
                    };
                }
            }
            return AuthOutcome::Rejected(StatusCode::UNAUTHORIZED, "Unauthorized");
        }

        if master_token.is_none() {
            AuthOutcome::Open
        } else {
            AuthOutcome::Rejected(StatusCode::UNAUTHORIZED, "Unauthorized")
        }
    }

    /// Registers an active WebSocket session for a managed user and checks for multi-IP anomalies.
    /// Returns `Ok(())` if allowed, or `Err(reason)` if auto-suspended.
    pub fn on_ws_open(&mut self, user_id: &str, ip: IpAddr) -> Result<(), &'static str> {
        let ip_str = ip.to_string();
        let now = now_unix_secs();

        let counts = self
            .active_ip_counts
            .entry(user_id.to_string())
            .or_default();
        *counts.entry(ip_str.clone()).or_insert(0) += 1;
        let active_distinct = counts.len();

        let Some(u) = self.users.iter_mut().find(|u| u.id == user_id) else {
            return Ok(());
        };
        if u.status != UserStatus::Active {
            return Err("Token is not active.");
        }

        u.last_seen_at = Some(now);
        u.last_seen_iso = Some(format_iso8601_utc(now));
        u.last_ip = Some(ip_str.clone());

        let cutoff_24h = now.saturating_sub(86_400);
        u.recent_ips.retain(|entry| entry.ts_unix >= cutoff_24h && entry.ip != ip_str);
        u.recent_ips.push(IpSeen {
            ip: ip_str,
            ts_unix: now,
        });

        let recent_distinct = u.recent_ips.len();
        let mut warning: Option<String> = None;
        if active_distinct >= 2 {
            warning = Some(format!("{active_distinct} concurrent IPs"));
        } else if recent_distinct >= 3 {
            warning = Some(format!("{recent_distinct} distinct IPs in 24h"));
        }

        if let Some(w) = warning {
            u.anomaly_warning = Some(w);
            if self.auto_suspend_multi_ip {
                u.status = UserStatus::Suspended;
                self.save_users();
                return Err("Token auto-suspended due to multi-IP anomaly.");
            }
        }
        self.save_users();
        Ok(())
    }

    pub fn on_ws_close(&mut self, user_id: &str, ip: IpAddr) {
        let ip_str = ip.to_string();
        if let Some(counts) = self.active_ip_counts.get_mut(user_id) {
            if let Some(c) = counts.get_mut(&ip_str) {
                *c = c.saturating_sub(1);
                if *c == 0 {
                    counts.remove(&ip_str);
                }
            }
            if counts.is_empty() {
                self.active_ip_counts.remove(user_id);
            }
        }
    }

    pub fn maybe_apply_app_nick(&mut self, user_id: &str, nick: &str) {
        let clean: String = nick
            .trim()
            .chars()
            .filter(|c| !c.is_control())
            .take(40)
            .collect();
        if clean.is_empty() {
            return;
        }
        if let Some(u) = self.users.iter_mut().find(|u| u.id == user_id) {
            if !u.custom_label_set && u.label != clean {
                u.label = clean;
                self.save_users();
            }
        }
    }

    pub fn get_user_label(&self, user_id: &str) -> Option<String> {
        self.users
            .iter()
            .find(|u| u.id == user_id)
            .map(|u| u.label.clone())
    }

    pub fn record_user_transfer(
        &mut self,
        user_id: &str,
        role: Option<&str>,
        bytes: u64,
        avg_mb_s: f64,
        ok: bool,
    ) {
        let Some(u) = self.users.iter_mut().find(|u| u.id == user_id) else {
            return;
        };
        let prev_bytes = u.bytes_sent.saturating_add(u.bytes_received);
        if role == Some("recv") {
            u.bytes_received = u.bytes_received.saturating_add(bytes);
        } else {
            u.bytes_sent = u.bytes_sent.saturating_add(bytes);
        }
        u.transfers_count = u.transfers_count.saturating_add(1);
        const MIN_USER_SPEED_BYTES: u64 = 1024 * 1024; // 1 MiB
        if ok && avg_mb_s > 0.0 && (bytes >= MIN_USER_SPEED_BYTES || u.avg_speed_mb_s == 0.0) {
            let w_prev = if u.avg_speed_mb_s > 0.0 {
                prev_bytes as f64
            } else {
                0.0
            };
            let w_new = bytes.max(1) as f64;
            u.avg_speed_mb_s =
                (((u.avg_speed_mb_s * w_prev + avg_mb_s * w_new) / (w_prev + w_new)) * 100.0)
                    .round()
                    / 100.0;
        }
        self.save_users();
    }

    pub fn create_user(&mut self, initial_label: Option<&str>) -> Result<(UserPublicView, String), &'static str> {
        let mut raw_bytes = [0u8; 24];
        getrandom::fill(&mut raw_bytes).map_err(|_| "CSPRNG failure.")?;
        let token: String = raw_bytes.iter().map(|b| format!("{b:02x}")).collect();
        let token_hash = sha256_hex(token.as_bytes());
        let token_prefix = token[..8].to_string();

        let mut id_bytes = [0u8; 3];
        getrandom::fill(&mut id_bytes).map_err(|_| "CSPRNG failure.")?;
        let id = format!("u_{:02x}{:02x}{:02x}", id_bytes[0], id_bytes[1], id_bytes[2]);

        let custom = initial_label.map(|s| s.trim()).filter(|s| !s.is_empty());
        let (label, custom_label_set) = match custom {
            Some(l) => (l.chars().take(40).collect(), true),
            None => ("Anonymous".to_string(), false),
        };

        let now = now_unix_secs();
        let record = UserRecord {
            id: id.clone(),
            token_hash,
            token_prefix,
            label,
            custom_label_set,
            status: UserStatus::Active,
            created_at: now,
            created_at_iso: format_iso8601_utc(now),
            last_seen_at: None,
            last_seen_iso: None,
            last_ip: None,
            recent_ips: Vec::new(),
            anomaly_warning: None,
            bytes_sent: 0,
            bytes_received: 0,
            transfers_count: 0,
            avg_speed_mb_s: 0.0,
        };
        let view = self.to_public_view(&record);
        self.users.push(record);
        self.save_users();
        Ok((view, token))
    }

    pub fn rename_user(&mut self, user_id: &str, new_label: &str) -> bool {
        let clean: String = new_label
            .trim()
            .chars()
            .filter(|c| !c.is_control())
            .take(40)
            .collect();
        if clean.is_empty() {
            return false;
        }
        if let Some(u) = self.users.iter_mut().find(|u| u.id == user_id) {
            u.label = clean;
            u.custom_label_set = true;
            self.save_users();
            true
        } else {
            false
        }
    }

    pub fn set_user_status(&mut self, user_id: &str, status: UserStatus) -> bool {
        if let Some(u) = self.users.iter_mut().find(|u| u.id == user_id) {
            u.status = status.clone();
            if status == UserStatus::Active {
                u.anomaly_warning = None;
            }
            self.save_users();
            true
        } else {
            false
        }
    }

    pub fn delete_user(&mut self, user_id: &str) -> bool {
        let before = self.users.len();
        self.users.retain(|u| u.id != user_id);
        self.active_ip_counts.remove(user_id);
        let changed = self.users.len() != before;
        if changed {
            self.save_users();
        }
        changed
    }

    pub fn list_users(&self) -> Vec<UserPublicView> {
        self.users.iter().map(|u| self.to_public_view(u)).collect()
    }

    fn to_public_view(&self, u: &UserRecord) -> UserPublicView {
        let active_ip_count = self
            .active_ip_counts
            .get(&u.id)
            .map(|m| m.len())
            .unwrap_or(0);
        UserPublicView {
            id: u.id.clone(),
            token_prefix: u.token_prefix.clone(),
            label: u.label.clone(),
            custom_label_set: u.custom_label_set,
            status: u.status.clone(),
            created_at_iso: u.created_at_iso.clone(),
            last_seen_iso: u.last_seen_iso.clone(),
            last_ip: u.last_ip.clone(),
            recent_ip_count: u.recent_ips.len(),
            active_ip_count,
            anomaly_warning: u.anomaly_warning.clone(),
            bytes_sent: u.bytes_sent,
            bytes_received: u.bytes_received,
            transfers_count: u.transfers_count,
            avg_speed_mb_s: u.avg_speed_mb_s,
        }
    }

    fn save_users(&self) {
        if !self.persist_enabled || !self.user_management_enabled {
            return;
        }
        let _ = fs::create_dir_all(&self.data_dir);
        if let Ok(json) = serde_json::to_string_pretty(&self.users) {
            let _ = fs::write(self.data_dir.join("users.json"), json);
        }
    }

    fn save_bans(&self) {
        if !self.persist_enabled {
            return;
        }
        let _ = fs::create_dir_all(&self.data_dir);
        if let Ok(json) = serde_json::to_string_pretty(&self.bans) {
            let _ = fs::write(self.data_dir.join("bans.json"), json);
        }
    }
}

pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn extract_bearer(headers: &HeaderMap) -> Option<&str> {
    let auth = headers.get(axum::http::header::AUTHORIZATION)?.to_str().ok()?;
    auth.strip_prefix("Bearer ").map(str::trim)
}

fn sha256_hex(data: &[u8]) -> String {
    let digest = Sha256::digest(data);
    let mut out = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(out, "{b:02x}");
    }
    out
}

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;
    use std::net::Ipv4Addr;

    #[test]
    fn user_multi_ip_triggers_warning_and_optional_auto_suspend() {
        let dir = std::env::temp_dir().join(format!("pearlink_users_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);

        let mut store = SecurityStore::new(true, true, true, dir.clone());
        let (view, token) = store.create_user(None).unwrap();
        assert_eq!(view.label, "Anonymous");

        let mut headers = HeaderMap::new();
        headers.insert(
            axum::http::header::AUTHORIZATION,
            HeaderValue::from_str(&format!("Bearer {token}")).unwrap(),
        );

        let ip1 = IpAddr::V4(Ipv4Addr::new(1, 2, 3, 4));
        let ip2 = IpAddr::V4(Ipv4Addr::new(5, 6, 7, 8));

        assert!(matches!(
            store.authenticate(&headers, &None, ip1),
            AuthOutcome::User { .. }
        ));
        assert!(store.on_ws_open(&view.id, ip1).is_ok());

        // Simultaneous second IP triggers warning + auto-suspend
        let err = store.on_ws_open(&view.id, ip2).unwrap_err();
        assert!(err.contains("auto-suspended"));

        assert!(matches!(
            store.authenticate(&headers, &None, ip1),
            AuthOutcome::Rejected(StatusCode::FORBIDDEN, _)
        ));

        // 1-click reactivate restores access and clears warning
        assert!(store.set_user_status(&view.id, UserStatus::Active));
        assert!(matches!(
            store.authenticate(&headers, &None, ip1),
            AuthOutcome::User { .. }
        ));

        let _ = fs::remove_dir_all(&dir);
    }
}
