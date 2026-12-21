use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::net::IpAddr;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

pub const MAX_SIGNALING_CODE_LEN: usize = 2048;
const MAX_RECEIPTS: usize = 512;
const RECEIPT_TTL: Duration = Duration::from_secs(7200);

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum ClientMsg {
    CreateRoom {
        offer_code: String,
        #[serde(default)]
        nick: Option<String>,
    },
    JoinRoom {
        code: String,
        #[serde(default)]
        nick: Option<String>,
    },
    SendAnswer { code: String, answer_code: String },
    ReportTransfer {
        bytes: u64,
        duration_secs: f64,
        avg_mb_s: f64,
        conn_kind: String,
        ok: bool,
        #[serde(default)]
        receipt: Option<String>,
        #[serde(default)]
        role: Option<String>,
        #[serde(default)]
        resumed: bool,
        #[serde(default)]
        cancelled: bool,
        #[serde(default)]
        total_bytes: Option<u64>,
        #[serde(default)]
        error_reason: Option<String>,
        #[serde(default)]
        diag_log: Option<String>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum ServerMsg {
    RoomCreated { code: String, ttl_secs: u64 },
    PeerOffer { offer_code: String },
    PeerAnswer {
        answer_code: String,
        #[serde(default)]
        receipt: Option<String>,
    },
    AnswerAccepted {
        #[serde(default)]
        receipt: Option<String>,
    },
    Error { message: String },
}

struct Room {
    offer_code: String,
    sender_tx: mpsc::Sender<ServerMsg>,
    created_at: Instant,
    joined: bool,
    failed_attempts: u8,
}

struct IpRateState {
    window_start: Instant,
    ops_count: u32,
    failed_joins: u32,
}

struct ReceiptMeta {
    created_at: Instant,
    transfer_id: String,
    expected_role: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConsumedReceipt {
    pub transfer_id: String,
    pub expected_role: &'static str,
}

pub struct RoomStore {
    rooms: HashMap<String, Room>,
    ip_limits: HashMap<IpAddr, IpRateState>,
    receipts: HashMap<String, ReceiptMeta>,
    ttl: Duration,
    max_rooms: usize,
    max_failed_attempts: u32,
}

#[derive(Debug)]
pub struct JoinError {
    pub message: &'static str,
    pub ban_triggered: bool,
}

impl RoomStore {
    pub fn new(ttl: Duration, max_rooms: usize) -> Self {
        Self::with_max_failed(ttl, max_rooms, 3)
    }

    pub fn with_max_failed(ttl: Duration, max_rooms: usize, max_failed_attempts: u32) -> Self {
        Self {
            rooms: HashMap::new(),
            ip_limits: HashMap::new(),
            receipts: HashMap::new(),
            ttl,
            max_rooms,
            max_failed_attempts: max_failed_attempts.clamp(2, 10),
        }
    }

    pub fn normalize_code(raw: &str) -> Option<String> {
        let digits: String = raw.chars().filter(|c| c.is_ascii_digit()).collect();
        if digits.len() == 6 {
            Some(digits)
        } else {
            None
        }
    }

    pub fn format_code(digits: &str) -> String {
        if digits.len() == 6 {
            format!("{}-{}", &digits[..3], &digits[3..])
        } else {
            digits.to_string()
        }
    }

    fn check_rate_limit(&mut self, ip: IpAddr, is_join: bool) -> Result<(), &'static str> {
        let now = Instant::now();
        let state = self.ip_limits.entry(ip).or_insert(IpRateState {
            window_start: now,
            ops_count: 0,
            failed_joins: 0,
        });
        if now.duration_since(state.window_start) >= Duration::from_secs(60) {
            state.window_start = now;
            state.ops_count = 0;
            state.failed_joins = 0;
        }
        if is_join && state.failed_joins >= self.max_failed_attempts {
            return Err("Too many failed attempts. IP permanently banned.");
        }
        if state.ops_count >= 20 {
            return Err("Rate limit exceeded. Please wait a moment.");
        }
        state.ops_count += 1;
        Ok(())
    }

    fn record_failed_join(&mut self, ip: IpAddr) -> bool {
        if let Some(state) = self.ip_limits.get_mut(&ip) {
            state.failed_joins = state.failed_joins.saturating_add(1);
            return state.failed_joins >= self.max_failed_attempts;
        }
        false
    }

    pub fn create_room(
        &mut self,
        ip: IpAddr,
        offer_code: String,
        sender_tx: mpsc::Sender<ServerMsg>,
    ) -> Result<(String, String), &'static str> {
        self.check_rate_limit(ip, false)?;
        if offer_code.is_empty() || offer_code.len() > MAX_SIGNALING_CODE_LEN {
            return Err("Invalid offer payload.");
        }
        if self.rooms.len() >= self.max_rooms {
            self.cleanup_expired();
            if self.rooms.len() >= self.max_rooms {
                return Err("Server is temporarily at capacity.");
            }
        }

        let code = self.generate_unique_code()?;
        let formatted = Self::format_code(&code);
        self.rooms.insert(
            code.clone(),
            Room {
                offer_code,
                sender_tx,
                created_at: Instant::now(),
                joined: false,
                failed_attempts: 0,
            },
        );
        Ok((code, formatted))
    }

    pub fn join_room(&mut self, ip: IpAddr, raw_code: &str) -> Result<(String, String), JoinError> {
        if let Err(msg) = self.check_rate_limit(ip, true) {
            return Err(JoinError {
                message: msg,
                ban_triggered: true,
            });
        }
        let Some(code) = Self::normalize_code(raw_code) else {
            let ban = self.record_failed_join(ip);
            return Err(JoinError {
                message: if ban {
                    "Too many failed attempts. IP permanently banned."
                } else {
                    "Invalid 6-digit code."
                },
                ban_triggered: ban,
            });
        };

        let now = Instant::now();
        let expired = self
            .rooms
            .get(&code)
            .is_some_and(|r| now.duration_since(r.created_at) >= self.ttl);
        if expired {
            self.rooms.remove(&code);
            return Err(JoinError {
                message: "Code expired. Ask the sender for a new code.",
                ban_triggered: false,
            });
        }

        let Some(room) = self.rooms.get_mut(&code) else {
            let ban = self.record_failed_join(ip);
            return Err(JoinError {
                message: if ban {
                    "Too many failed attempts. IP permanently banned."
                } else {
                    "Code not found or expired."
                },
                ban_triggered: ban,
            });
        };
        if room.joined {
            room.failed_attempts = room.failed_attempts.saturating_add(1);
            if room.failed_attempts >= 3 {
                self.rooms.remove(&code);
            }
            return Err(JoinError {
                message: "This code has already been used.",
                ban_triggered: false,
            });
        }
        room.joined = true;
        Ok((code, room.offer_code.clone()))
    }

    pub fn send_answer(
        &mut self,
        ip: IpAddr,
        raw_code: &str,
        answer_code: String,
    ) -> Result<Option<String>, &'static str> {
        self.check_rate_limit(ip, false)?;
        if answer_code.is_empty() || answer_code.len() > MAX_SIGNALING_CODE_LEN {
            return Err("Invalid answer payload.");
        }
        let Some(code) = Self::normalize_code(raw_code) else {
            return Err("Invalid 6-digit code.");
        };
        let Some(room) = self.rooms.remove(&code) else {
            return Err("Code expired or sender disconnected.");
        };
        let transfer_id = generate_transfer_id().unwrap_or_else(|| code.clone());
        let sender_receipt = self.issue_receipt(transfer_id.clone(), "send");
        let recv_receipt = self.issue_receipt(transfer_id, "recv");
        if room
            .sender_tx
            .try_send(ServerMsg::PeerAnswer {
                answer_code,
                receipt: sender_receipt,
            })
            .is_err()
        {
            return Err("Sender disconnected before receiving response.");
        }
        Ok(recv_receipt)
    }

    fn issue_receipt(&mut self, transfer_id: String, expected_role: &'static str) -> Option<String> {
        let mut buf = [0u8; 16];
        getrandom::fill(&mut buf).ok()?;
        let token: String = buf.iter().map(|b| format!("{b:02x}")).collect();
        if self.receipts.len() >= MAX_RECEIPTS {
            let now = Instant::now();
            self.receipts
                .retain(|_, meta| now.duration_since(meta.created_at) < RECEIPT_TTL);
            if self.receipts.len() >= MAX_RECEIPTS {
                if let Some(oldest_k) = self
                    .receipts
                    .iter()
                    .min_by_key(|(_, meta)| meta.created_at)
                    .map(|(k, _)| k.clone())
                {
                    self.receipts.remove(&oldest_k);
                }
            }
        }
        self.receipts.insert(
            token.clone(),
            ReceiptMeta {
                created_at: Instant::now(),
                transfer_id,
                expected_role,
            },
        );
        Some(token)
    }

    pub fn consume_receipt(&mut self, receipt: &str) -> Option<ConsumedReceipt> {
        let meta = self.receipts.remove(receipt)?;
        if meta.created_at.elapsed() < RECEIPT_TTL {
            Some(ConsumedReceipt {
                transfer_id: meta.transfer_id,
                expected_role: meta.expected_role,
            })
        } else {
            None
        }
    }

    pub fn remove_room(&mut self, code: &str) {
        self.rooms.remove(code);
    }

    pub fn cleanup_expired(&mut self) {
        let now = Instant::now();
        let ttl = self.ttl;
        self.rooms
            .retain(|_, room| now.duration_since(room.created_at) < ttl);
        self.ip_limits
            .retain(|_, state| now.duration_since(state.window_start) < Duration::from_secs(600));
        self.receipts
            .retain(|_, meta| now.duration_since(meta.created_at) < RECEIPT_TTL);
    }

    pub fn active_count(&self) -> usize {
        self.rooms.len()
    }

    fn generate_unique_code(&self) -> Result<String, &'static str> {
        let mut buf = [0u8; 4];
        for _ in 0..32 {
            getrandom::fill(&mut buf).map_err(|_| "CSPRNG failure.")?;
            let n = u32::from_le_bytes(buf) % 1_000_000;
            let code = format!("{n:06}");
            if !self.rooms.contains_key(&code) {
                return Ok(code);
            }
        }
        Err("Unable to allocate unique room code.")
    }
}

fn generate_transfer_id() -> Option<String> {
    let mut buf = [0u8; 16];
    getrandom::fill(&mut buf).ok()?;
    Some(buf.iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    #[test]
    fn create_join_and_relay_deletes_room() {
        let mut store = RoomStore::new(Duration::from_secs(300), 16);
        let ip1 = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1));
        let ip2 = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 2));
        let (tx, mut rx) = mpsc::channel(4);

        let (code, formatted) = store
            .create_room(ip1, "DLO1-testoffer".to_string(), tx)
            .unwrap();
        assert_eq!(code.len(), 6);
        assert_eq!(formatted.len(), 7);
        assert_eq!(store.active_count(), 1);

        let (joined_code, offer) = store.join_room(ip2, &formatted).unwrap();
        assert_eq!(joined_code, code);
        assert_eq!(offer, "DLO1-testoffer");

        let recv_receipt = store
            .send_answer(ip2, &formatted, "DLA1-testanswer".to_string())
            .unwrap()
            .expect("receiver receipt");
        assert_eq!(store.active_count(), 0);

        let msg = rx.try_recv().unwrap();
        let sender_receipt = match msg {
            ServerMsg::PeerAnswer {
                answer_code,
                receipt,
            } => {
                assert_eq!(answer_code, "DLA1-testanswer");
                receipt.expect("sender receipt")
            }
            _ => panic!("unexpected server msg"),
        };

        let c1 = store
            .consume_receipt(&sender_receipt)
            .expect("sender receipt consumed");
        assert_eq!(c1.expected_role, "send");
        assert!(store.consume_receipt(&sender_receipt).is_none());

        let c2 = store
            .consume_receipt(&recv_receipt)
            .expect("receiver receipt consumed");
        assert_eq!(c2.expected_role, "recv");
        assert_eq!(c1.transfer_id, c2.transfer_id);
        assert!(store.consume_receipt("fake-receipt").is_none());
    }

    #[test]
    fn three_failed_joins_block_ip_in_window() {
        let mut store = RoomStore::new(Duration::from_secs(300), 16);
        let ip = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 9));

        assert!(!store.join_room(ip, "111-111").unwrap_err().ban_triggered);
        assert!(!store.join_room(ip, "222-222").unwrap_err().ban_triggered);
        let third = store.join_room(ip, "333-333").unwrap_err();
        assert!(third.ban_triggered);
        assert!(third.message.contains("permanently banned"));
    }

    #[test]
    fn expired_room_is_rejected() {
        let mut store = RoomStore::new(Duration::from_millis(1), 16);
        let ip1 = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1));
        let ip2 = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 2));
        let (tx, _rx) = mpsc::channel(4);

        let (code, _) = store
            .create_room(ip1, "DLO1-exp".to_string(), tx)
            .unwrap();
        std::thread::sleep(Duration::from_millis(10));
        assert!(store.join_room(ip2, &code).is_err());
        assert_eq!(store.active_count(), 0);
    }
}
