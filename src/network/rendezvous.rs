use crate::diagnostics::DiagnosticLog;
use crate::network::{
    create_answer_with_diag, create_offer_with_diag, log_diag, NetworkError, QuinnLink,
};
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::{HeaderValue, StatusCode};
use tokio_tungstenite::tungstenite::{Error as WsError, Message};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
enum ClientMsg {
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
enum ServerMsg {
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

pub fn normalize_short_code(raw: &str) -> Result<String, NetworkError> {
    let digits: String = raw.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.len() == 6 {
        Ok(digits)
    } else {
        Err(NetworkError::Rendezvous(
            "Enter a valid 6-digit pairing code (e.g. 482-915).".to_string(),
        ))
    }
}

pub fn normalize_ws_url(raw: &str) -> Result<String, NetworkError> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return Err(NetworkError::Rendezvous(
            "Server URL is empty. Configure it in Settings.".to_string(),
        ));
    }

    let with_scheme = if let Some(rest) = trimmed.strip_prefix("https://") {
        format!("wss://{rest}")
    } else if let Some(rest) = trimmed.strip_prefix("http://") {
        format!("ws://{rest}")
    } else if trimmed.starts_with("wss://") || trimmed.starts_with("ws://") {
        trimmed.to_string()
    } else {
        let host = trimmed.split('/').next().unwrap_or("");
        let host_only = host.split(':').next().unwrap_or(host);
        let is_local = host_only.eq_ignore_ascii_case("localhost")
            || host_only == "127.0.0.1"
            || host_only.starts_with("192.168.")
            || host_only.starts_with("10.");
        if is_local {
            format!("ws://{trimmed}")
        } else {
            format!("wss://{trimmed}")
        }
    };

    let after_scheme = with_scheme
        .split_once("://")
        .map(|(_, r)| r)
        .unwrap_or(&with_scheme);
    if !after_scheme.contains('/') {
        Ok(format!("{with_scheme}/ws"))
    } else {
        Ok(with_scheme)
    }
}

fn build_ws_request(
    ws_url: &str,
    token: &str,
) -> Result<tokio_tungstenite::tungstenite::http::Request<()>, NetworkError> {
    let mut req = ws_url
        .into_client_request()
        .map_err(|e| NetworkError::Rendezvous(format!("Invalid server URL: {e}")))?;
    let tok = token.trim();
    if !tok.is_empty() {
        let header = HeaderValue::from_str(&format!("Bearer {tok}"))
            .map_err(|_| NetworkError::Rendezvous("Invalid Access Token characters.".to_string()))?;
        req.headers_mut().insert("Authorization", header);
    }
    Ok(req)
}

fn map_ws_connect_err(err: WsError) -> NetworkError {
    match err {
        WsError::Http(resp) if resp.status() == StatusCode::UNAUTHORIZED => {
            NetworkError::Rendezvous("Authentication failed: invalid Access Token.".to_string())
        }
        WsError::Http(resp) if resp.status() == StatusCode::FORBIDDEN => {
            NetworkError::Rendezvous("Access blocked or suspended by server administrator.".to_string())
        }
        WsError::Http(resp) if resp.status() == StatusCode::SERVICE_UNAVAILABLE => {
            NetworkError::Rendezvous("Server is busy (connection limit reached). Try again shortly.".to_string())
        }
        WsError::Http(resp) => {
            NetworkError::Rendezvous(format!("Server rejected connection (HTTP {}).", resp.status().as_u16()))
        }
        other => NetworkError::Rendezvous(format!("Unable to reach rendezvous server: {other}")),
    }
}

pub async fn test_server_connection(server_url: &str, token: &str) -> Result<String, NetworkError> {
    let ws_url = normalize_ws_url(server_url)?;
    let req = build_ws_request(&ws_url, token)?;
    let (mut ws, _) = tokio::time::timeout(Duration::from_secs(6), connect_async(req))
        .await
        .map_err(|_| NetworkError::Rendezvous("Connection to rendezvous server timed out.".to_string()))?
        .map_err(map_ws_connect_err)?;
    let _ = ws.close(None).await;
    Ok("Connected to rendezvous server.".to_string())
}

pub struct TransferReportPayload {
    pub bytes: u64,
    pub duration_secs: f64,
    pub avg_mb_s: f64,
    pub conn_kind: String,
    pub ok: bool,
    pub receipt: Option<String>,
    pub role: &'static str,
    pub resumed: bool,
    pub cancelled: bool,
    pub total_bytes: Option<u64>,
    pub error_reason: Option<String>,
    pub diag_log: Option<String>,
}

/// Sends a tiny, fire-and-forget transfer summary to the self-hosted server after completion.
/// Never blocks the UI, never writes local files, and silently ignores network errors.
pub fn spawn_report_transfer(server_url: String, token: String, payload: TransferReportPayload) {
    tokio::spawn(async move {
        let Ok(ws_url) = normalize_ws_url(&server_url) else {
            return;
        };
        let Ok(req) = build_ws_request(&ws_url, &token) else {
            return;
        };
        let Ok(Ok((mut ws, _))) =
            tokio::time::timeout(Duration::from_secs(3), connect_async(req)).await
        else {
            return;
        };
        if let Ok(json) = serde_json::to_string(&ClientMsg::ReportTransfer {
            bytes: payload.bytes,
            duration_secs: payload.duration_secs,
            avg_mb_s: payload.avg_mb_s,
            conn_kind: payload.conn_kind,
            ok: payload.ok,
            receipt: payload.receipt,
            role: Some(payload.role.to_string()),
            resumed: payload.resumed,
            cancelled: payload.cancelled,
            total_bytes: payload.total_bytes,
            error_reason: payload.error_reason,
            diag_log: payload.diag_log,
        }) {
            let _ = tokio::time::timeout(
                Duration::from_secs(2),
                ws.send(Message::Text(json.into())),
            )
            .await;
        }
        let _ = ws.close(None).await;
    });
}

pub async fn start_server_send_session<F>(
    server_url: &str,
    token: &str,
    stun_enabled: bool,
    stun_servers: &[String],
    nickname: &str,
    cancel: Arc<AtomicBool>,
    on_code_ready: F,
) -> Result<QuinnLink, NetworkError>
where
    F: FnMut(String, u64) + Send,
{
    start_server_send_session_with_diag(
        server_url,
        token,
        stun_enabled,
        stun_servers,
        nickname,
        cancel,
        None,
        on_code_ready,
    )
    .await
}

pub async fn start_server_send_session_with_diag<F>(
    server_url: &str,
    token: &str,
    stun_enabled: bool,
    stun_servers: &[String],
    nickname: &str,
    cancel: Arc<AtomicBool>,
    diag: Option<DiagnosticLog>,
    mut on_code_ready: F,
) -> Result<QuinnLink, NetworkError>
where
    F: FnMut(String, u64) + Send,
{
    let ws_url = normalize_ws_url(server_url)?;
    let req = build_ws_request(&ws_url, token)?;
    let offer = create_offer_with_diag(stun_enabled, stun_servers, nickname, diag.clone()).await?;
    let keepalive = offer.start_nat_keepalive();

    let result = async {
        let (ws, _) = tokio::time::timeout(Duration::from_secs(8), connect_async(req))
            .await
            .map_err(|_| {
                NetworkError::Rendezvous("Timed out connecting to rendezvous server.".to_string())
            })?
            .map_err(map_ws_connect_err)?;

        let (mut ws_tx, mut ws_rx) = ws.split();
        let clean_nick = (!nickname.trim().is_empty()).then(|| nickname.trim().to_string());
        let create_json = serde_json::to_string(&ClientMsg::CreateRoom {
            offer_code: offer.offer_code.clone(),
            nick: clean_nick,
        })
        .map_err(|_| NetworkError::Rendezvous("Serialization error.".to_string()))?;

        ws_tx
            .send(Message::Text(create_json.into()))
            .await
            .map_err(|e| NetworkError::Rendezvous(format!("Server send error: {e}")))?;

        let mut got_code = false;
        let mut answer_code: Option<(String, Option<String>)> = None;

        let deadline = tokio::time::Instant::now() + Duration::from_secs(900);
        while tokio::time::Instant::now() < deadline {
            if cancel.load(Ordering::Relaxed) {
                let _ = ws_tx.close().await;
                return Err(NetworkError::Rendezvous("Cancelled.".to_string()));
            }
            let next = tokio::time::timeout(Duration::from_millis(200), ws_rx.next()).await;
            let frame = match next {
                Ok(Some(Ok(f))) => f,
                Ok(Some(Err(e))) => {
                    return Err(NetworkError::Rendezvous(format!("Server connection lost: {e}")))
                }
                Ok(None) => {
                    return Err(NetworkError::Rendezvous(
                        "Server closed the pairing session.".to_string(),
                    ))
                }
                Err(_) => continue,
            };

            let Message::Text(txt) = frame else {
                if matches!(frame, Message::Close(_)) {
                    return Err(NetworkError::Rendezvous(
                        "Server closed the pairing session.".to_string(),
                    ));
                }
                continue;
            };

            let msg: ServerMsg = serde_json::from_str(&txt)
                .map_err(|_| NetworkError::Rendezvous("Invalid message from server.".to_string()))?;

            match msg {
                ServerMsg::RoomCreated { code, ttl_secs: t } => {
                    got_code = true;
                    log_diag(diag.as_ref(), "Rendezvous room created");
                    on_code_ready(code, t);
                }
                ServerMsg::PeerAnswer {
                    answer_code: ans,
                    receipt,
                } => {
                    log_diag(diag.as_ref(), "Rendezvous received peer answer");
                    answer_code = Some((ans, receipt));
                    break;
                }
                ServerMsg::Error { message } => {
                    return Err(NetworkError::Rendezvous(message));
                }
                ServerMsg::PeerOffer { .. } | ServerMsg::AnswerAccepted { .. } => {}
            }
        }

        let _ = ws_tx.close().await;
        if !got_code {
            return Err(NetworkError::Rendezvous(
                "Server did not allocate a pairing code.".to_string(),
            ));
        }
        let ans = answer_code.ok_or_else(|| {
            NetworkError::Rendezvous("Pairing code expired before receiver joined.".to_string())
        })?;
        Ok(ans)
    }
    .await;

    keepalive.store(true, Ordering::Relaxed);
    let (answer_code, receipt) = result?;
    let mut link = offer.connect_with_answer(&answer_code).await?;
    link.rendezvous_receipt = receipt;
    Ok(link)
}

pub async fn start_server_receive_session(
    server_url: &str,
    token: &str,
    short_code: &str,
    stun_enabled: bool,
    stun_servers: &[String],
    nickname: &str,
) -> Result<QuinnLink, NetworkError> {
    start_server_receive_session_with_diag(
        server_url,
        token,
        short_code,
        stun_enabled,
        stun_servers,
        nickname,
        None,
    )
    .await
}

pub async fn start_server_receive_session_with_diag(
    server_url: &str,
    token: &str,
    short_code: &str,
    stun_enabled: bool,
    stun_servers: &[String],
    nickname: &str,
    diag: Option<DiagnosticLog>,
) -> Result<QuinnLink, NetworkError> {
    let code = normalize_short_code(short_code)?;
    let ws_url = normalize_ws_url(server_url)?;
    let req = build_ws_request(&ws_url, token)?;

    let (ws, _) = tokio::time::timeout(Duration::from_secs(8), connect_async(req))
        .await
        .map_err(|_| {
            NetworkError::Rendezvous("Timed out connecting to rendezvous server.".to_string())
        })?
        .map_err(map_ws_connect_err)?;

    let (mut ws_tx, mut ws_rx) = ws.split();
    let clean_nick = (!nickname.trim().is_empty()).then(|| nickname.trim().to_string());
    let join_json = serde_json::to_string(&ClientMsg::JoinRoom {
        code: code.clone(),
        nick: clean_nick,
    })
    .map_err(|_| NetworkError::Rendezvous("Serialization error.".to_string()))?;

    ws_tx
        .send(Message::Text(join_json.into()))
        .await
        .map_err(|e| NetworkError::Rendezvous(format!("Server send error: {e}")))?;

    let mut offer_code: Option<String> = None;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while tokio::time::Instant::now() < deadline {
        let Some(Ok(frame)) = ws_rx.next().await else {
            break;
        };
        if let Message::Text(txt) = frame {
            let msg: ServerMsg = serde_json::from_str(&txt).map_err(|_| {
                NetworkError::Rendezvous("Invalid message from server.".to_string())
            })?;
            match msg {
                ServerMsg::PeerOffer { offer_code: off } => {
                    log_diag(diag.as_ref(), "Rendezvous received peer offer");
                    offer_code = Some(off);
                    break;
                }
                ServerMsg::Error { message } => {
                    return Err(NetworkError::Rendezvous(message));
                }
                _ => {}
            }
        }
    }

    let offer_code = offer_code.ok_or_else(|| {
        NetworkError::Rendezvous("Code not found, expired, or server did not respond.".to_string())
    })?;

    let answer = create_answer_with_diag(&offer_code, stun_enabled, stun_servers, nickname, diag.clone()).await?;
    let ans_json = serde_json::to_string(&ClientMsg::SendAnswer {
        code,
        answer_code: answer.answer_code.clone(),
    })
    .map_err(|_| NetworkError::Rendezvous("Serialization error.".to_string()))?;

    ws_tx
        .send(Message::Text(ans_json.into()))
        .await
        .map_err(|e| NetworkError::Rendezvous(format!("Server send error: {e}")))?;
    log_diag(diag.as_ref(), "Rendezvous sent answer");

    let mut recv_receipt: Option<String> = None;
    if let Ok(Some(Ok(Message::Text(txt)))) =
        tokio::time::timeout(Duration::from_secs(2), ws_rx.next()).await
    {
        if let Ok(ServerMsg::AnswerAccepted { receipt }) = serde_json::from_str::<ServerMsg>(&txt) {
            recv_receipt = receipt;
        }
    }
    let _ = ws_tx.close().await;

    let mut link = answer.wait_connected().await?;
    link.rendezvous_receipt = recv_receipt;
    Ok(link)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_urls_and_short_codes() {
        assert_eq!(
            normalize_ws_url("https://pear.example.com").unwrap(),
            "wss://pear.example.com/ws"
        );
        assert_eq!(
            normalize_ws_url("http://192.168.1.10:8787/").unwrap(),
            "ws://192.168.1.10:8787/ws"
        );
        assert_eq!(
            normalize_ws_url("192.168.1.10:8787").unwrap(),
            "ws://192.168.1.10:8787/ws"
        );
        assert_eq!(
            normalize_ws_url("wss://pear.example.com/ws").unwrap(),
            "wss://pear.example.com/ws"
        );
        assert_eq!(normalize_short_code("482-915").unwrap(), "482915");
        assert!(normalize_short_code("12345").is_err());
    }

    #[tokio::test]
    async fn rendezvous_ws_signaling_and_auth_roundtrip() {
        use crate::network::{create_answer, create_offer, init_crypto};
        use crate::signaling::{decode_code, CodeKind};
        use std::collections::HashMap;
        use tokio::net::TcpListener;
        use tokio::sync::{mpsc, Mutex};

        init_crypto();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let url = format!("ws://127.0.0.1:{port}/ws");

        let rooms: Arc<Mutex<HashMap<String, (String, mpsc::Sender<String>)>>> =
            Arc::new(Mutex::new(HashMap::new()));

        let server_task = tokio::spawn({
            let rooms = rooms.clone();
            async move {
                // 1 connection for test_server_connection + 2 for sender/receiver
                for _ in 0..3 {
                    let (stream, _) = listener.accept().await.unwrap();
                    let rooms = rooms.clone();
                    tokio::spawn(async move {
                        let ws = tokio_tungstenite::accept_async(stream).await.unwrap();
                        let (mut tx, mut rx) = ws.split();
                        let (out_tx, mut out_rx) = mpsc::channel::<String>(4);
                        let writer = tokio::spawn(async move {
                            while let Some(msg) = out_rx.recv().await {
                                if tx.send(Message::Text(msg.into())).await.is_err() {
                                    break;
                                }
                            }
                        });
                        while let Some(Ok(Message::Text(txt))) = rx.next().await {
                            let msg: ClientMsg = serde_json::from_str(&txt).unwrap();
                            match msg {
                                ClientMsg::CreateRoom { offer_code, .. } => {
                                    rooms.lock().await.insert(
                                        "482915".to_string(),
                                        (offer_code, out_tx.clone()),
                                    );
                                    let reply = serde_json::to_string(&ServerMsg::RoomCreated {
                                        code: "482-915".to_string(),
                                        ttl_secs: 300,
                                    })
                                    .unwrap();
                                    let _ = out_tx.send(reply).await;
                                }
                                ClientMsg::JoinRoom { code, .. } => {
                                    let offer_code =
                                        rooms.lock().await.get(&code).unwrap().0.clone();
                                    let reply =
                                        serde_json::to_string(&ServerMsg::PeerOffer { offer_code })
                                            .unwrap();
                                    let _ = out_tx.send(reply).await;
                                }
                                ClientMsg::SendAnswer { code, answer_code } => {
                                    let (_, sender_tx) =
                                        rooms.lock().await.remove(&code).unwrap();
                                    let reply = serde_json::to_string(&ServerMsg::PeerAnswer {
                                        answer_code,
                                        receipt: Some("test-rcpt".to_string()),
                                    })
                                    .unwrap();
                                    let _ = sender_tx.send(reply).await;
                                    break;
                                }
                                ClientMsg::ReportTransfer { .. } => {
                                    break;
                                }
                            }
                        }
                        drop(out_tx);
                        let _ = writer.await;
                    });
                }
            }
        });

        assert!(test_server_connection(&url, "secret-token").await.is_ok());

        let offer = create_offer(false, &[], "Sender").await.unwrap();
        let req_s = build_ws_request(&url, "secret-token").unwrap();
        let (ws_s, _) = connect_async(req_s).await.unwrap();
        let (mut s_tx, mut s_rx) = ws_s.split();
        s_tx.send(Message::Text(
            serde_json::to_string(&ClientMsg::CreateRoom {
                offer_code: offer.offer_code.clone(),
                nick: Some("Sender".to_string()),
            })
            .unwrap()
            .into(),
        ))
        .await
        .unwrap();

        let Some(Ok(Message::Text(created_txt))) = s_rx.next().await else {
            panic!("expected RoomCreated");
        };
        let ServerMsg::RoomCreated { code, .. } = serde_json::from_str(&created_txt).unwrap() else {
            panic!("unexpected server msg");
        };
        assert_eq!(code, "482-915");

        let norm = normalize_short_code(&code).unwrap();
        let req_r = build_ws_request(&url, "secret-token").unwrap();
        let (ws_r, _) = connect_async(req_r).await.unwrap();
        let (mut r_tx, mut r_rx) = ws_r.split();
        r_tx.send(Message::Text(
            serde_json::to_string(&ClientMsg::JoinRoom {
                code: norm.clone(),
                nick: Some("Receiver".to_string()),
            })
                .unwrap()
                .into(),
        ))
        .await
        .unwrap();

        let Some(Ok(Message::Text(offer_txt))) = r_rx.next().await else {
            panic!("expected PeerOffer");
        };
        let ServerMsg::PeerOffer { offer_code } = serde_json::from_str(&offer_txt).unwrap() else {
            panic!("unexpected server msg");
        };
        let decoded_offer = decode_code(&offer_code, CodeKind::Offer).unwrap();
        assert_eq!(decoded_offer.nick, "Sender");

        let answer = create_answer(&offer_code, false, &[], "Receiver")
            .await
            .unwrap();
        r_tx.send(Message::Text(
            serde_json::to_string(&ClientMsg::SendAnswer {
                code: norm,
                answer_code: answer.answer_code.clone(),
            })
            .unwrap()
            .into(),
        ))
        .await
        .unwrap();

        let Some(Ok(Message::Text(ans_txt))) = s_rx.next().await else {
            panic!("expected PeerAnswer");
        };
        let ServerMsg::PeerAnswer { answer_code, .. } = serde_json::from_str(&ans_txt).unwrap() else {
            panic!("unexpected server msg");
        };
        let decoded_ans = decode_code(&answer_code, CodeKind::Answer).unwrap();
        assert_eq!(decoded_ans.nick, "Receiver");

        let _ = server_task.await;
    }
}
