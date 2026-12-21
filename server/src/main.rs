mod rooms;
mod stats;
mod stun;
mod users;

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{ConnectInfo, Path as AxumPath, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{Html, IntoResponse};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use futures_util::{SinkExt, StreamExt};
use rooms::{ClientMsg, RoomStore, ServerMsg};
use serde::{Deserialize, Serialize};
use stats::{StatsStore, StatsSummary, TransferLogEntry, TransferReportInput};
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{mpsc, Semaphore};
use users::{AuthOutcome, BanRecord, SecurityStore, UserPublicView, UserStatus};

#[derive(Clone)]
struct AppState {
    store: Arc<Mutex<RoomStore>>,
    stats: Arc<Mutex<StatsStore>>,
    security: Arc<Mutex<SecurityStore>>,
    conn_semaphore: Arc<Semaphore>,
    token: Option<String>,
    stun_port: Option<u16>,
    dashboard_enabled: bool,
    trust_cloudflare: bool,
    ttl_secs: u64,
}

#[derive(Deserialize)]
struct UpdateSettingsReq {
    retention_days: Option<u64>,
    auto_suspend_multi_ip: Option<bool>,
}

#[derive(Deserialize)]
struct UnbanIpReq {
    ip: String,
}

#[derive(Deserialize)]
struct CreateUserReq {
    label: Option<String>,
}

#[derive(Serialize)]
struct CreateUserResp {
    user: UserPublicView,
    token: String,
}

#[derive(Deserialize)]
struct RenameUserReq {
    label: String,
}

#[derive(Deserialize)]
struct SetUserStatusReq {
    status: UserStatus,
}

#[derive(Serialize)]
struct HealthResponse {
    ok: bool,
    version: &'static str,
    auth_required: bool,
    stun_port: Option<u16>,
}

fn is_authorized_simple(headers: &HeaderMap, state: &AppState, ip: IpAddr) -> bool {
    let sec = state.security.lock().unwrap();
    !matches!(
        sec.authenticate(headers, &state.token, ip),
        AuthOutcome::Rejected(_, _)
    )
}

fn client_ip(headers: &HeaderMap, addr: SocketAddr, trust_cloudflare: bool) -> IpAddr {
    if trust_cloudflare {
        if let Some(cf) = headers.get("cf-connecting-ip").and_then(|v| v.to_str().ok()) {
            if let Ok(ip) = cf.trim().parse::<IpAddr>() {
                return ip;
            }
        }
    }
    addr.ip()
}

fn env_bool(name: &str, default: bool) -> bool {
    match std::env::var(name) {
        Ok(v) => matches!(
            v.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "yes"
        ),
        Err(_) => default,
    }
}

async fn api_stats(State(state): State<AppState>) -> Json<StatsSummary> {
    let active_rooms = state.store.lock().map(|g| g.active_count()).unwrap_or(0);
    let (user_mgmt, auto_susp, banned_cnt) = state
        .security
        .lock()
        .map(|s| {
            (
                s.user_management_enabled(),
                s.auto_suspend_multi_ip(),
                s.list_bans().len(),
            )
        })
        .unwrap_or((false, false, 0));

    let summary = state
        .stats
        .lock()
        .map(|g| g.summary(active_rooms, user_mgmt, auto_susp, banned_cnt))
        .unwrap_or(StatsSummary {
            active_rooms,
            transfers_total: 0,
            bytes_total: 0,
            avg_speed_mb_s: 0.0,
            last_transfer_at: None,
            retention_days: 7,
            dashboard_enabled: state.dashboard_enabled,
            log_enabled: false,
            user_management_enabled: user_mgmt,
            auto_suspend_multi_ip: auto_susp,
            banned_ips_count: banned_cnt,
        });
    Json(summary)
}

async fn api_logs(State(state): State<AppState>) -> Json<Vec<TransferLogEntry>> {
    let logs = state
        .stats
        .lock()
        .map(|g| g.recent_logs(100))
        .unwrap_or_default();
    Json(logs)
}

async fn api_delete_log(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
) -> StatusCode {
    let ok = state
        .stats
        .lock()
        .map(|mut g| g.delete_entry(&id))
        .unwrap_or(false);
    if ok {
        StatusCode::OK
    } else {
        StatusCode::NOT_FOUND
    }
}

async fn api_download_diag(
    State(state): State<AppState>,
    AxumPath((id, side)): AxumPath<(String, String)>,
) -> impl IntoResponse {
    let text = state
        .stats
        .lock()
        .ok()
        .and_then(|g| g.get_diag_log(&id, &side).map(str::to_string));
    match text {
        Some(body) => {
            let safe_side = if side == "receiver" { "receiver" } else { "sender" };
            let disp = format!("attachment; filename=\"pearlink-diag-{safe_side}-{id}.txt\"");
            (
                StatusCode::OK,
                [
                    (header::CONTENT_TYPE, "text/plain; charset=utf-8".to_string()),
                    (header::CONTENT_DISPOSITION, disp),
                ],
                body,
            )
                .into_response()
        }
        None => (StatusCode::NOT_FOUND, "Diagnostic log not available").into_response(),
    }
}

async fn api_settings(
    State(state): State<AppState>,
    Json(req): Json<UpdateSettingsReq>,
) -> Json<StatsSummary> {
    if let Some(auto_susp) = req.auto_suspend_multi_ip {
        if let Ok(mut sec) = state.security.lock() {
            sec.set_auto_suspend_multi_ip(auto_susp);
        }
    }
    let active_rooms = state.store.lock().map(|g| g.active_count()).unwrap_or(0);
    let (user_mgmt, auto_susp, banned_cnt) = state
        .security
        .lock()
        .map(|s| {
            (
                s.user_management_enabled(),
                s.auto_suspend_multi_ip(),
                s.list_bans().len(),
            )
        })
        .unwrap_or((false, false, 0));
    let summary = state
        .stats
        .lock()
        .map(|mut g| {
            let days = req.retention_days.unwrap_or_else(|| {
                g.summary(active_rooms, user_mgmt, auto_susp, banned_cnt)
                    .retention_days
            });
            g.set_settings(days, req.auto_suspend_multi_ip);
            g.summary(active_rooms, user_mgmt, auto_susp, banned_cnt)
        })
        .unwrap();
    Json(summary)
}

async fn api_bans(State(state): State<AppState>) -> Json<Vec<BanRecord>> {
    let bans = state
        .security
        .lock()
        .map(|s| s.list_bans())
        .unwrap_or_default();
    Json(bans)
}

async fn api_unban_ip(
    State(state): State<AppState>,
    Json(req): Json<UnbanIpReq>,
) -> StatusCode {
    let ok = state
        .security
        .lock()
        .map(|mut s| s.unban_ip(req.ip.trim()))
        .unwrap_or(false);
    if ok {
        StatusCode::OK
    } else {
        StatusCode::NOT_FOUND
    }
}

async fn api_users(State(state): State<AppState>) -> impl IntoResponse {
    let sec = state.security.lock().unwrap();
    if !sec.user_management_enabled() {
        return (StatusCode::NOT_FOUND, "User management disabled").into_response();
    }
    Json(sec.list_users()).into_response()
}

async fn api_create_user(
    State(state): State<AppState>,
    Json(req): Json<CreateUserReq>,
) -> impl IntoResponse {
    let mut sec = state.security.lock().unwrap();
    if !sec.user_management_enabled() {
        return (StatusCode::NOT_FOUND, "User management disabled").into_response();
    }
    match sec.create_user(req.label.as_deref()) {
        Ok((user, token)) => Json(CreateUserResp { user, token }).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e).into_response(),
    }
}

async fn api_rename_user(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<RenameUserReq>,
) -> StatusCode {
    let mut sec = state.security.lock().unwrap();
    if !sec.user_management_enabled() {
        return StatusCode::NOT_FOUND;
    }
    if sec.rename_user(&id, &req.label) {
        StatusCode::OK
    } else {
        StatusCode::BAD_REQUEST
    }
}

async fn api_set_user_status(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<SetUserStatusReq>,
) -> StatusCode {
    let mut sec = state.security.lock().unwrap();
    if !sec.user_management_enabled() {
        return StatusCode::NOT_FOUND;
    }
    if sec.set_user_status(&id, req.status) {
        StatusCode::OK
    } else {
        StatusCode::NOT_FOUND
    }
}

async fn api_delete_user(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
) -> StatusCode {
    let mut sec = state.security.lock().unwrap();
    if !sec.user_management_enabled() {
        return StatusCode::NOT_FOUND;
    }
    if sec.delete_user(&id) {
        StatusCode::OK
    } else {
        StatusCode::NOT_FOUND
    }
}

async fn admin_dashboard(State(state): State<AppState>) -> impl IntoResponse {
    if !state.dashboard_enabled {
        return (StatusCode::NOT_FOUND, "Dashboard disabled").into_response();
    }
    Html(include_str!("dashboard.html")).into_response()
}

async fn healthz(
    State(state): State<AppState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> impl IntoResponse {
    let ip = client_ip(&headers, addr, state.trust_cloudflare);
    if !is_authorized_simple(&headers, &state, ip) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(HealthResponse {
                ok: false,
                version: env!("CARGO_PKG_VERSION"),
                auth_required: true,
                stun_port: state.stun_port,
            }),
        );
    }
    let auth_req = state.token.is_some()
        || state
            .security
            .lock()
            .is_ok_and(|s| s.user_management_enabled());
    (
        StatusCode::OK,
        Json(HealthResponse {
            ok: true,
            version: env!("CARGO_PKG_VERSION"),
            auth_required: auth_req,
            stun_port: state.stun_port,
        }),
    )
}

async fn ws_handler(
    ws: WebSocketUpgrade,
    State(state): State<AppState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> impl IntoResponse {
    let ip = client_ip(&headers, addr, state.trust_cloudflare);
    let auth = {
        let sec = state.security.lock().unwrap();
        sec.authenticate(&headers, &state.token, ip)
    };
    let is_master = matches!(auth, AuthOutcome::Master);
    let user_id = match auth {
        AuthOutcome::Rejected(code, msg) => return (code, msg).into_response(),
        AuthOutcome::User { id, .. } => Some(id),
        AuthOutcome::Master | AuthOutcome::Open => None,
    };

    let Ok(permit) = state.conn_semaphore.clone().try_acquire_owned() else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            "Server connection limit reached.",
        )
            .into_response();
    };

    if let Some(ref uid) = user_id {
        let open_res = state.security.lock().unwrap().on_ws_open(uid, ip);
        if let Err(msg) = open_res {
            return (StatusCode::FORBIDDEN, msg).into_response();
        }
    }

    ws.max_message_size(8 * 1024).on_upgrade(move |socket| async move {
        let _permit = permit;
        handle_socket(socket, state.clone(), ip, user_id.clone(), is_master).await;
        if let Some(uid) = user_id {
            if let Ok(mut sec) = state.security.lock() {
                sec.on_ws_close(&uid, ip);
            }
        }
    })
}

async fn handle_socket(
    socket: WebSocket,
    state: AppState,
    ip: IpAddr,
    user_id: Option<String>,
    is_master: bool,
) {
    let (mut ws_tx, mut ws_rx) = socket.split();
    let (tx, mut rx) = mpsc::channel::<ServerMsg>(8);
    let mut owned_room: Option<String> = None;

    let writer = tokio::spawn(async move {
        while let Some(msg) = rx.recv().await {
            let Ok(json) = serde_json::to_string(&msg) else {
                continue;
            };
            if ws_tx.send(Message::Text(json.into())).await.is_err() {
                break;
            }
        }
    });

    while let Some(Ok(frame)) = ws_rx.next().await {
        let text = match frame {
            Message::Text(t) => t,
            Message::Close(_) => break,
            Message::Ping(_) | Message::Pong(_) => continue,
            _ => break,
        };
        let Ok(msg) = serde_json::from_str::<ClientMsg>(&text) else {
            let _ = tx
                .send(ServerMsg::Error {
                    message: "Invalid signaling message.".to_string(),
                })
                .await;
            continue;
        };

        match msg {
            ClientMsg::CreateRoom { offer_code, nick } => {
                if let (Some(uid), Some(n)) = (&user_id, &nick) {
                    if let Ok(mut sec) = state.security.lock() {
                        sec.maybe_apply_app_nick(uid, n);
                    }
                }
                let res = {
                    let mut guard = state.store.lock().unwrap();
                    guard.create_room(ip, offer_code, tx.clone())
                };
                match res {
                    Ok((code, formatted)) => {
                        owned_room = Some(code);
                        let _ = tx
                            .send(ServerMsg::RoomCreated {
                                code: formatted,
                                ttl_secs: state.ttl_secs,
                            })
                            .await;
                    }
                    Err(e) => {
                        let _ = tx
                            .send(ServerMsg::Error {
                                message: e.to_string(),
                            })
                            .await;
                    }
                }
            }
            ClientMsg::JoinRoom { code, nick } => {
                if let (Some(uid), Some(n)) = (&user_id, &nick) {
                    if let Ok(mut sec) = state.security.lock() {
                        sec.maybe_apply_app_nick(uid, n);
                    }
                }
                let res = {
                    let mut guard = state.store.lock().unwrap();
                    guard.join_room(ip, &code)
                };
                match res {
                    Ok((_norm, offer_code)) => {
                        let _ = tx.send(ServerMsg::PeerOffer { offer_code }).await;
                    }
                    Err(err) => {
                        if err.ban_triggered && !is_master {
                            if let Ok(mut sec) = state.security.lock() {
                                sec.ban_ip_and_optional_token(
                                    ip,
                                    user_id.as_deref(),
                                    "3+ failed pairing attempts",
                                );
                            }
                        }
                        let _ = tx
                            .send(ServerMsg::Error {
                                message: err.message.to_string(),
                            })
                            .await;
                        if err.ban_triggered && !is_master {
                            break;
                        }
                    }
                }
            }
            ClientMsg::SendAnswer { code, answer_code } => {
                let res = {
                    let mut guard = state.store.lock().unwrap();
                    guard.send_answer(ip, &code, answer_code)
                };
                match res {
                    Ok(recv_receipt) => {
                        let _ = tx
                            .send(ServerMsg::AnswerAccepted {
                                receipt: recv_receipt,
                            })
                            .await;
                        break;
                    }
                    Err(e) => {
                        let _ = tx
                            .send(ServerMsg::Error {
                                message: e.to_string(),
                            })
                            .await;
                    }
                }
            }
            ClientMsg::ReportTransfer {
                bytes,
                duration_secs,
                avg_mb_s,
                conn_kind,
                ok,
                receipt,
                role: _,
                resumed,
                cancelled,
                total_bytes,
                error_reason,
                diag_log,
            } => {
                let Some(consumed) = receipt
                    .as_deref()
                    .and_then(|r| state.store.lock().unwrap().consume_receipt(r))
                else {
                    break;
                };
                let effective_role = consumed.expected_role;
                let user_label = if let Some(ref uid) = user_id {
                    let mut sec = state.security.lock().unwrap();
                    sec.record_user_transfer(uid, Some(effective_role), bytes, avg_mb_s, ok);
                    sec.get_user_label(uid)
                } else {
                    None
                };
                if let Ok(mut guard) = state.stats.lock() {
                    guard.record_transfer(TransferReportInput {
                        transfer_id: Some(consumed.transfer_id),
                        ip,
                        bytes,
                        duration_secs,
                        avg_mb_s,
                        conn_kind,
                        ok,
                        resumed,
                        cancelled,
                        total_bytes,
                        error_reason,
                        diag_log,
                        user_id: user_id.clone(),
                        user_label,
                        role: effective_role,
                    });
                }
                break;
            }
        }
    }

    if let Some(code) = owned_room {
        if let Ok(mut guard) = state.store.lock() {
            guard.remove_room(&code);
        }
    }
    drop(tx);
    let _ = writer.await;
}

#[tokio::main]
async fn main() {
    let port: u16 = std::env::var("PEARLINK_PORT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(8787);
    let ttl_secs: u64 = std::env::var("PEARLINK_TTL_SECS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(300)
        .clamp(60, 900);
    let max_rooms: usize = std::env::var("PEARLINK_MAX_ROOMS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(256)
        .clamp(16, 4096);
    let token = std::env::var("PEARLINK_TOKEN")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let stun_enabled = env_bool("PEARLINK_STUN_ENABLED", false);
    let stun_port: u16 = std::env::var("PEARLINK_STUN_PORT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(3478);

    let max_connections: usize = std::env::var("PEARLINK_MAX_CONNECTIONS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(10)
        .clamp(2, 128);
    let trust_cloudflare = env_bool("PEARLINK_TRUST_CLOUDFLARE", true);
    let max_failed_attempts: u32 = std::env::var("PEARLINK_MAX_FAILED_ATTEMPTS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(3)
        .clamp(2, 10);

    let log_enabled = env_bool("PEARLINK_LOG", false);
    let dashboard_enabled = env_bool("PEARLINK_DASHBOARD", false);
    let user_management_enabled = env_bool("PEARLINK_USER_MANAGEMENT", false);
    let data_dir = std::env::var("PEARLINK_DATA_DIR")
        .ok()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/data"));
    let auto_suspend_multi_ip = StatsStore::load_persisted_auto_suspend(&data_dir)
        .unwrap_or_else(|| env_bool("PEARLINK_AUTO_SUSPEND_MULTI_IP", false));

    let retention_days: u64 = std::env::var("PEARLINK_LOG_RETENTION_DAYS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(7)
        .clamp(1, 365);
    let admin_port: u16 = std::env::var("PEARLINK_ADMIN_PORT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(8788);

    let store = Arc::new(Mutex::new(RoomStore::with_max_failed(
        Duration::from_secs(ttl_secs),
        max_rooms,
        max_failed_attempts,
    )));
    let persist_enabled = log_enabled || dashboard_enabled || user_management_enabled;
    let stats = Arc::new(Mutex::new(StatsStore::new(
        log_enabled,
        dashboard_enabled,
        retention_days,
        data_dir.clone(),
    )));
    let security = Arc::new(Mutex::new(SecurityStore::new(
        user_management_enabled,
        auto_suspend_multi_ip,
        persist_enabled,
        data_dir,
    )));

    let cleanup_store = store.clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(15));
        loop {
            interval.tick().await;
            if let Ok(mut guard) = cleanup_store.lock() {
                guard.cleanup_expired();
            }
        }
    });

    if log_enabled || dashboard_enabled {
        let prune_stats = stats.clone();
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_secs(3600));
            loop {
                interval.tick().await;
                if let Ok(mut guard) = prune_stats.lock() {
                    guard.prune_expired();
                }
            }
        });
    }

    if stun_enabled {
        tokio::spawn(async move {
            if let Err(e) = stun::run_stun_responder(stun_port).await {
                eprintln!("STUN responder error on port {stun_port}: {e}");
            }
        });
    }

    let state = AppState {
        store,
        stats,
        security,
        conn_semaphore: Arc::new(Semaphore::new(max_connections)),
        token,
        stun_port: stun_enabled.then_some(stun_port),
        dashboard_enabled,
        trust_cloudflare,
        ttl_secs,
    };

    if log_enabled || dashboard_enabled || user_management_enabled {
        let admin_state = state.clone();
        tokio::spawn(async move {
            let admin_app = Router::new()
                .route("/", get(admin_dashboard))
                .route("/dashboard", get(admin_dashboard))
                .route("/api/stats", get(api_stats))
                .route("/api/logs", get(api_logs))
                .route("/api/logs/{id}", delete(api_delete_log))
                .route("/api/logs/{id}/diag/{side}", get(api_download_diag))
                .route("/api/settings", post(api_settings))
                .route("/api/bans", get(api_bans))
                .route("/api/bans/unban", post(api_unban_ip))
                .route("/api/users", get(api_users).post(api_create_user))
                .route("/api/users/{id}/rename", post(api_rename_user))
                .route("/api/users/{id}/status", post(api_set_user_status))
                .route("/api/users/{id}", delete(api_delete_user))
                .with_state(admin_state);
            let admin_addr = SocketAddr::from(([0, 0, 0, 0], admin_port));
            if let Ok(listener) = tokio::net::TcpListener::bind(admin_addr).await {
                println!(
                    "pearlink-server internal admin listening on port {} (log={}, dashboard={}, users={})",
                    admin_port, log_enabled, dashboard_enabled, user_management_enabled
                );
                let _ = axum::serve(listener, admin_app).await;
            } else {
                eprintln!("Failed to bind internal admin port {admin_port}");
            }
        });
    }

    let app = Router::new()
        .route("/healthz", get(healthz))
        .route("/ws", get(ws_handler))
        .with_state(state);

    let addr = SocketAddr::from(([0, 0, 0, 0], port));
    println!(
        "pearlink-server v{} listening on port {} (max_conns={}, STUN: {})",
        env!("CARGO_PKG_VERSION"),
        port,
        max_connections,
        if stun_enabled {
            format!("UDP:{stun_port}")
        } else {
            "disabled".to_string()
        }
    );

    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .expect("bind pearlink-server port");
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(async {
        let _ = tokio::signal::ctrl_c().await;
    })
    .await
    .expect("serve pearlink-server");
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;
    use std::net::Ipv4Addr;

    #[test]
    fn client_ip_ignores_x_forwarded_for_when_trust_cloudflare() {
        let peer: SocketAddr = "172.18.0.5:54321".parse().unwrap();
        let mut headers = HeaderMap::new();
        headers.insert("x-forwarded-for", HeaderValue::from_static("1.2.3.4"));
        assert_eq!(client_ip(&headers, peer, true), peer.ip());

        headers.insert("cf-connecting-ip", HeaderValue::from_static("198.51.100.77"));
        assert_eq!(
            client_ip(&headers, peer, true),
            IpAddr::V4(Ipv4Addr::new(198, 51, 100, 77))
        );
    }

    #[test]
    fn connection_limit_rejects_above_max() {
        let sem = Arc::new(Semaphore::new(10));
        let mut permits = Vec::new();
        for _ in 0..10 {
            permits.push(sem.clone().try_acquire_owned().expect("within cap"));
        }
        assert!(sem.clone().try_acquire_owned().is_err());
        drop(permits.pop());
        assert!(sem.clone().try_acquire_owned().is_ok());
    }
}
