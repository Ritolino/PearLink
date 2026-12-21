use crate::config::{load_or_default, resolve_data_dir, save_config, AppConfig};
use crate::diagnostics::DiagnosticLog;
use crate::network::rendezvous::{
    spawn_report_transfer, start_server_receive_session_with_diag,
    start_server_send_session_with_diag, test_server_connection, TransferReportPayload,
};
use crate::network::{
    create_answer_with_diag, create_offer_with_diag, init_crypto, spawn_pause_sync, OfferSession,
    QuinnLink,
};
use crate::storage::manifest::{
    current_unix_secs, delete_pending_incoming, load_interrupted_transfers,
    record_interrupted_send, remove_interrupted_send, InterruptedSend,
};
use crate::transfer::{
    receive_file_with_verify, send_file_with_verify, TransferControl,
};
use serde::Serialize;
use std::ffi::{c_char, c_void, CStr, CString};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

pub type PearLinkEventCallback = extern "C" fn(ctx: *mut c_void, event_json: *const c_char);

#[derive(Clone, Copy)]
struct CallbackSink {
    cb: Option<PearLinkEventCallback>,
    ctx: usize,
}

unsafe impl Send for CallbackSink {}
unsafe impl Sync for CallbackSink {}

impl CallbackSink {
    fn emit(&self, event: &CoreEvent) {
        let Some(cb) = self.cb else {
            return;
        };
        let Ok(json) = serde_json::to_string(event) else {
            return;
        };
        let Ok(c_str) = CString::new(json) else {
            return;
        };
        cb(self.ctx as *mut c_void, c_str.as_ptr());
    }
}

#[derive(Serialize)]
#[serde(tag = "type")]
enum CoreEvent {
    OfferReady {
        code: String,
    },
    ShortCodeReady {
        code: String,
        ttl_secs: u64,
    },
    ServerTestResult {
        ok: bool,
        message: String,
    },
    AnswerCodeReady {
        code: String,
    },
    IncomingAcceptPrompt {
        sanitized_name: String,
        size: u64,
        peer_nickname: String,
        resumable_offset: Option<u64>,
        sas_code: String,
        conn_kind: String,
    },
    TransferStarted {
        file_name: String,
        peer_nick: String,
        sas_code: String,
        conn_kind: String,
        total: u64,
        is_sender: bool,
    },
    VerifyProgress {
        done: u64,
        total: u64,
    },
    Progress {
        done: u64,
        total: u64,
    },
    RemotePaused {
        paused: bool,
    },
    Finished {
        bytes_transferred: u64,
        bytes_sent_this_session: u64,
        resumed_from: u64,
        duration_secs: f64,
        avg_mb_per_sec: f64,
        sha256_hex: String,
        saved_path: Option<String>,
        is_sender: bool,
    },
    Error {
        message: String,
    },
}

#[derive(Serialize)]
struct ConfigEnvelope {
    config: AppConfig,
    data_dir: String,
}

pub struct PearLinkCoreHandle {
    rt: tokio::runtime::Runtime,
    data_dir: PathBuf,
    cfg: Mutex<AppConfig>,
    diag: DiagnosticLog,
    pending_offer: Mutex<Option<OfferSession>>,
    keepalive_stop: Mutex<Option<Arc<AtomicBool>>>,
    rendezvous_cancel: Mutex<Option<Arc<AtomicBool>>>,
    control: Mutex<Option<Arc<TransferControl>>>,
    pending_decision: Mutex<Option<mpsc::SyncSender<bool>>>,
    sink: CallbackSink,
}

impl PearLinkCoreHandle {
    fn reset_internal(&self) {
        if let Ok(mut guard) = self.keepalive_stop.lock() {
            if let Some(stop) = guard.take() {
                stop.store(true, Ordering::Relaxed);
            }
        }
        if let Ok(mut guard) = self.rendezvous_cancel.lock() {
            if let Some(stop) = guard.take() {
                stop.store(true, Ordering::Relaxed);
            }
        }
        if let Ok(mut guard) = self.pending_decision.lock() {
            if let Some(tx) = guard.take() {
                let _ = tx.send(false);
            }
        }
        if let Ok(mut guard) = self.control.lock() {
            if let Some(ctrl) = guard.take() {
                ctrl.cancel();
            }
        }
        if let Ok(mut guard) = self.pending_offer.lock() {
            *guard = None;
        }
    }
}

fn cstr_to_string(ptr: *const c_char) -> Option<String> {
    if ptr.is_null() {
        return None;
    }
    unsafe { CStr::from_ptr(ptr) }
        .to_str()
        .ok()
        .map(|s| s.to_string())
}

fn string_to_c(s: String) -> *mut c_char {
    match CString::new(s) {
        Ok(c) => c.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "C" fn pearlink_core_version() -> *const c_char {
    concat!(env!("CARGO_PKG_VERSION"), "\0").as_ptr() as *const c_char
}

#[no_mangle]
pub extern "C" fn pearlink_core_new(
    cb: Option<PearLinkEventCallback>,
    ctx: *mut c_void,
) -> *mut PearLinkCoreHandle {
    init_crypto();
    let Ok(rt) = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    else {
        return std::ptr::null_mut();
    };
    let data_dir = resolve_data_dir();
    let cfg = load_or_default(&data_dir);
    let diag = DiagnosticLog::default();
    diag.push("PearLink started");

    let handle = Box::new(PearLinkCoreHandle {
        rt,
        data_dir,
        cfg: Mutex::new(cfg),
        diag,
        pending_offer: Mutex::new(None),
        keepalive_stop: Mutex::new(None),
        rendezvous_cancel: Mutex::new(None),
        control: Mutex::new(None),
        pending_decision: Mutex::new(None),
        sink: CallbackSink {
            cb,
            ctx: ctx as usize,
        },
    });
    Box::into_raw(handle)
}

#[no_mangle]
pub extern "C" fn pearlink_core_free(handle: *mut PearLinkCoreHandle) {
    if handle.is_null() {
        return;
    }
    let boxed = unsafe { Box::from_raw(handle) };
    boxed.reset_internal();
    drop(boxed);
}

#[no_mangle]
pub extern "C" fn pearlink_string_free(s: *mut c_char) {
    if s.is_null() {
        return;
    }
    unsafe {
        drop(CString::from_raw(s));
    }
}

#[no_mangle]
pub extern "C" fn pearlink_core_get_config_json(handle: *mut PearLinkCoreHandle) -> *mut c_char {
    if handle.is_null() {
        return std::ptr::null_mut();
    }
    let h = unsafe { &*handle };
    let Ok(cfg) = h.cfg.lock() else {
        return std::ptr::null_mut();
    };
    let env = ConfigEnvelope {
        config: cfg.clone(),
        data_dir: h.data_dir.display().to_string(),
    };
    match serde_json::to_string(&env) {
        Ok(json) => string_to_c(json),
        Err(_) => std::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "C" fn pearlink_core_save_config_json(
    handle: *mut PearLinkCoreHandle,
    json: *const c_char,
) -> bool {
    if handle.is_null() {
        return false;
    }
    let Some(raw) = cstr_to_string(json) else {
        return false;
    };
    let Ok(new_cfg) = serde_json::from_str::<AppConfig>(&raw) else {
        return false;
    };
    let h = unsafe { &*handle };
    if save_config(&h.data_dir, &new_cfg).is_err() {
        return false;
    }
    if let Ok(mut guard) = h.cfg.lock() {
        *guard = new_cfg;
        true
    } else {
        false
    }
}

#[no_mangle]
pub extern "C" fn pearlink_core_start_offer(handle: *mut PearLinkCoreHandle) {
    if handle.is_null() {
        return;
    }
    let h = unsafe { &*handle };
    h.reset_internal();
    let Ok(cfg) = h.cfg.lock().map(|g| g.clone()) else {
        h.sink.emit(&CoreEvent::Error {
            message: "Internal configuration lock error.".to_string(),
        });
        return;
    };

    h.diag.begin_transfer_session("send", "manual");
    h.diag.push("Generating connection code...");
    let sink = h.sink;
    let diag = h.diag.clone();
    let handle_addr = handle as usize;

    h.rt.spawn(async move {
        match create_offer_with_diag(cfg.stun_enabled, &cfg.stun_servers, &cfg.nickname, Some(diag))
            .await
        {
            Ok(offer) => {
                let code = offer.offer_code.clone();
                let keepalive = offer.start_nat_keepalive();
                let h_ref = unsafe { &*(handle_addr as *const PearLinkCoreHandle) };
                if let Ok(mut guard) = h_ref.pending_offer.lock() {
                    *guard = Some(offer);
                }
                if let Ok(mut guard) = h_ref.keepalive_stop.lock() {
                    *guard = Some(keepalive);
                }
                sink.emit(&CoreEvent::OfferReady { code });
            }
            Err(e) => {
                let msg = e.to_string();
                let h_ref = unsafe { &*(handle_addr as *const PearLinkCoreHandle) };
                h_ref.diag.push(&format!("Error: {msg}"));
                sink.emit(&CoreEvent::Error { message: msg });
            }
        }
    });
}

async fn run_send_on_link(
    mut link: QuinnLink,
    file: PathBuf,
    file_name: String,
    total: u64,
    chunk_size: usize,
    nick: String,
    report_ctx: Option<(String, String)>,
    ctrl: Arc<TransferControl>,
    sink: CallbackSink,
    diag: DiagnosticLog,
    handle_addr: usize,
) {
    let conn_label = link.connection_kind.label().to_string();
    let receipt = link.rendezvous_receipt.clone();
    let file_name_for_history = file_name.clone();
    diag.push(&format!("Connected ({conn_label}), SAS {}", link.sas_code));
    sink.emit(&CoreEvent::TransferStarted {
        file_name,
        peer_nick: link.peer_nickname.clone(),
        sas_code: link.sas_code.clone(),
        conn_kind: conn_label.clone(),
        total,
        is_sender: true,
    });

    let sink_pause = sink;
    spawn_pause_sync(link.conn_handle(), ctrl.clone(), move |paused| {
        sink_pause.emit(&CoreEvent::RemotePaused { paused });
    });

    let last_done = Arc::new(AtomicU64::new(0));
    let last_done_cb = last_done.clone();
    let started_at = Instant::now();
    let mut last_ui = Instant::now() - Duration::from_secs(1);
    let res = send_file_with_verify(
        &mut link,
        &file,
        chunk_size,
        &nick,
        &ctrl,
        |v_done, v_tot| {
            sink.emit(&CoreEvent::VerifyProgress {
                done: v_done,
                total: v_tot,
            });
        },
        |done, tot| {
            last_done_cb.store(done, Ordering::Relaxed);
            if last_ui.elapsed() >= Duration::from_millis(80) || done == tot {
                sink.emit(&CoreEvent::Progress { done, total: tot });
                last_ui = Instant::now();
            }
        },
    )
    .await;
    link.close().await;

    let h_ref = unsafe { &*(handle_addr as *const PearLinkCoreHandle) };
    if let Ok(mut guard) = h_ref.control.lock() {
        *guard = None;
    }

    match res {
        Ok(summary) => {
            remove_interrupted_send(&h_ref.data_dir, &file.to_string_lossy());
            if let Some((srv_url, srv_tok)) = report_ctx {
                spawn_report_transfer(
                    srv_url,
                    srv_tok,
                    TransferReportPayload {
                        bytes: summary.bytes_transferred,
                        duration_secs: summary.duration_secs,
                        avg_mb_s: summary.avg_mb_per_sec,
                        conn_kind: conn_label,
                        ok: true,
                        receipt,
                        role: "send",
                        resumed: summary.resumed_from > 0,
                        cancelled: false,
                        total_bytes: Some(summary.bytes_transferred),
                        error_reason: None,
                        diag_log: None,
                    },
                );
            }
            diag.push(&format!(
                "Transfer completed ({:.2} MB/s)",
                summary.avg_mb_per_sec
            ));
            if let Ok(cfg) = h_ref.cfg.lock().map(|g| g.clone()) {
                diag.save_transfer_session(cfg.transfer_logs_enabled, &cfg.log_dir, "send", "ok");
            }
            sink.emit(&CoreEvent::Finished {
                bytes_transferred: summary.bytes_transferred,
                bytes_sent_this_session: summary.bytes_sent_this_session,
                resumed_from: summary.resumed_from,
                duration_secs: summary.duration_secs,
                avg_mb_per_sec: summary.avg_mb_per_sec,
                sha256_hex: summary.sha256_hex,
                saved_path: summary.saved_path.map(|p| p.display().to_string()),
                is_sender: true,
            });
        }
        Err(e) => {
            let partial_bytes = last_done.load(Ordering::Relaxed);
            if total > 0 {
                record_interrupted_send(
                    &h_ref.data_dir,
                    InterruptedSend {
                        file_path: file.to_string_lossy().to_string(),
                        file_name: file_name_for_history,
                        total_size: total,
                        sent_bytes: partial_bytes,
                        updated_unix: current_unix_secs(),
                    },
                );
            }
            let msg = e.to_string();
            let is_cancelled = ctrl.is_cancelled()
                || matches!(
                    e,
                    crate::transfer::TransferError::Cancelled
                        | crate::transfer::TransferError::Rejected
                );
            diag.push(&format!("Error: {msg}"));
            if let Ok(cfg) = h_ref.cfg.lock().map(|g| g.clone()) {
                let outcome = if is_cancelled { "cancelled" } else { "err" };
                diag.save_transfer_session(
                    cfg.transfer_logs_enabled,
                    &cfg.log_dir,
                    "send",
                    outcome,
                );
            }
            if let Some((srv_url, srv_tok)) = report_ctx {
                let dur = started_at.elapsed().as_secs_f64();
                let avg = if dur > 0.05 && partial_bytes > 0 {
                    (partial_bytes as f64 / 1_048_576.0) / dur
                } else {
                    0.0
                };
                spawn_report_transfer(
                    srv_url,
                    srv_tok,
                    TransferReportPayload {
                        bytes: partial_bytes,
                        duration_secs: dur,
                        avg_mb_s: avg,
                        conn_kind: conn_label,
                        ok: false,
                        receipt,
                        role: "send",
                        resumed: false,
                        cancelled: is_cancelled,
                        total_bytes: (total > 0).then_some(total),
                        error_reason: (!is_cancelled).then(|| msg.clone()),
                        diag_log: (!is_cancelled).then(|| diag.export_text()),
                    },
                );
            }
            sink.emit(&CoreEvent::Error { message: msg });
        }
    }
}

async fn run_receive_on_link(
    mut link: QuinnLink,
    download_dir: PathBuf,
    auto_accept: bool,
    report_ctx: Option<(String, String)>,
    ctrl: Arc<TransferControl>,
    sink: CallbackSink,
    diag: DiagnosticLog,
    handle_addr: usize,
) {
    let sas_code = link.sas_code.clone();
    let conn_label = link.connection_kind.label().to_string();
    let receipt = link.rendezvous_receipt.clone();
    let conn = link.conn_handle();
    let sink_pause = sink;
    spawn_pause_sync(conn.clone(), ctrl.clone(), move |paused| {
        sink_pause.emit(&CoreEvent::RemotePaused { paused });
    });
    let peer_closed_during_prompt = Arc::new(AtomicBool::new(false));
    let peer_closed_flag = peer_closed_during_prompt.clone();
    let ctrl_prompt = ctrl.clone();
    let last_done = Arc::new(AtomicU64::new(0));
    let last_done_cb = last_done.clone();
    let recv_total = Arc::new(AtomicU64::new(0));
    let recv_total_cb = recv_total.clone();
    let started_at = Instant::now();
    let mut last_ui = Instant::now();

    let res = receive_file_with_verify(
        &mut link,
        &download_dir,
        &ctrl,
        |offer| {
            let accepted = if auto_accept {
                true
            } else {
                let (d_tx, d_rx) = mpsc::sync_channel::<bool>(1);
                let h_ref = unsafe { &*(handle_addr as *const PearLinkCoreHandle) };
                if let Ok(mut guard) = h_ref.pending_decision.lock() {
                    *guard = Some(d_tx);
                }
                sink.emit(&CoreEvent::IncomingAcceptPrompt {
                    sanitized_name: offer.sanitized_name.clone(),
                    size: offer.size,
                    peer_nickname: offer.peer_nickname.clone(),
                    resumable_offset: offer.resumable_offset,
                    sas_code: sas_code.clone(),
                    conn_kind: conn_label.clone(),
                });
                loop {
                    match d_rx.recv_timeout(Duration::from_millis(200)) {
                        Ok(v) => break v,
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            if conn.close_reason().is_some() {
                                peer_closed_flag.store(true, Ordering::Relaxed);
                                break false;
                            }
                            if ctrl_prompt.is_cancelled() {
                                break false;
                            }
                        }
                        Err(mpsc::RecvTimeoutError::Disconnected) => break false,
                    }
                }
            };
            if accepted {
                diag.push(&format!("Connected ({conn_label}), SAS {sas_code}"));
                sink.emit(&CoreEvent::TransferStarted {
                    file_name: offer.sanitized_name.clone(),
                    peer_nick: offer.peer_nickname.clone(),
                    sas_code: sas_code.clone(),
                    conn_kind: conn_label.clone(),
                    total: offer.size,
                    is_sender: false,
                });
            }
            accepted
        },
        |v_done, v_tot| {
            sink.emit(&CoreEvent::VerifyProgress {
                done: v_done,
                total: v_tot,
            });
        },
        |done, total| {
            last_done_cb.store(done, Ordering::Relaxed);
            recv_total_cb.store(total, Ordering::Relaxed);
            if last_ui.elapsed() >= Duration::from_millis(80) || done == total {
                last_ui = Instant::now();
                sink.emit(&CoreEvent::Progress { done, total });
            }
        },
    )
    .await;

    link.close().await;
    let h_ref = unsafe { &*(handle_addr as *const PearLinkCoreHandle) };
    if let Ok(mut guard) = h_ref.control.lock() {
        *guard = None;
    }
    if let Ok(mut guard) = h_ref.pending_decision.lock() {
        *guard = None;
    }

    match res {
        Ok(summary) => {
            if let Some((srv_url, srv_tok)) = report_ctx {
                spawn_report_transfer(
                    srv_url,
                    srv_tok,
                    TransferReportPayload {
                        bytes: summary.bytes_transferred,
                        duration_secs: summary.duration_secs,
                        avg_mb_s: summary.avg_mb_per_sec,
                        conn_kind: conn_label,
                        ok: true,
                        receipt,
                        role: "recv",
                        resumed: summary.resumed_from > 0,
                        cancelled: false,
                        total_bytes: Some(summary.bytes_transferred),
                        error_reason: None,
                        diag_log: None,
                    },
                );
            }
            diag.push(&format!(
                "Transfer completed ({:.2} MB/s)",
                summary.avg_mb_per_sec
            ));
            if let Ok(cfg) = h_ref.cfg.lock().map(|g| g.clone()) {
                diag.save_transfer_session(cfg.transfer_logs_enabled, &cfg.log_dir, "recv", "ok");
            }
            sink.emit(&CoreEvent::Finished {
                bytes_transferred: summary.bytes_transferred,
                bytes_sent_this_session: summary.bytes_sent_this_session,
                resumed_from: summary.resumed_from,
                duration_secs: summary.duration_secs,
                avg_mb_per_sec: summary.avg_mb_per_sec,
                sha256_hex: summary.sha256_hex,
                saved_path: summary.saved_path.map(|p| p.display().to_string()),
                is_sender: false,
            });
        }
        Err(e) => {
            let msg = if matches!(e, crate::transfer::TransferError::Rejected)
                && peer_closed_during_prompt.load(Ordering::Relaxed)
            {
                "Transfer cancelled by sender.".to_string()
            } else {
                e.to_string()
            };
            let is_cancelled = ctrl.is_cancelled()
                || matches!(
                    e,
                    crate::transfer::TransferError::Cancelled
                        | crate::transfer::TransferError::Rejected
                );
            diag.push(&format!("Error: {msg}"));
            if let Ok(cfg) = h_ref.cfg.lock().map(|g| g.clone()) {
                let outcome = if is_cancelled { "cancelled" } else { "err" };
                diag.save_transfer_session(
                    cfg.transfer_logs_enabled,
                    &cfg.log_dir,
                    "recv",
                    outcome,
                );
            }
            if let Some((srv_url, srv_tok)) = report_ctx {
                let partial_bytes = last_done.load(Ordering::Relaxed);
                let tot_bytes = recv_total.load(Ordering::Relaxed);
                let dur = started_at.elapsed().as_secs_f64();
                let avg = if dur > 0.05 && partial_bytes > 0 {
                    (partial_bytes as f64 / 1_048_576.0) / dur
                } else {
                    0.0
                };
                spawn_report_transfer(
                    srv_url,
                    srv_tok,
                    TransferReportPayload {
                        bytes: partial_bytes,
                        duration_secs: dur,
                        avg_mb_s: avg,
                        conn_kind: conn_label,
                        ok: false,
                        receipt,
                        role: "recv",
                        resumed: false,
                        cancelled: is_cancelled,
                        total_bytes: (tot_bytes > 0).then_some(tot_bytes),
                        error_reason: (!is_cancelled).then(|| msg.clone()),
                        diag_log: (!is_cancelled).then(|| diag.export_text()),
                    },
                );
            }
            sink.emit(&CoreEvent::Error { message: msg });
        }
    }
}

#[no_mangle]
pub extern "C" fn pearlink_core_connect_sender(
    handle: *mut PearLinkCoreHandle,
    file_path: *const c_char,
    answer_code: *const c_char,
) {
    if handle.is_null() {
        return;
    }
    let h = unsafe { &*handle };
    let Some(path_str) = cstr_to_string(file_path) else {
        h.sink.emit(&CoreEvent::Error {
            message: "Invalid file path.".to_string(),
        });
        return;
    };
    let Some(raw_answer) = cstr_to_string(answer_code) else {
        h.sink.emit(&CoreEvent::Error {
            message: "Invalid response code.".to_string(),
        });
        return;
    };

    let offer = h
        .pending_offer
        .lock()
        .ok()
        .and_then(|mut g| g.take());
    let Some(offer) = offer else {
        h.sink.emit(&CoreEvent::Error {
            message: "No active connection code. Generate a new one first.".to_string(),
        });
        return;
    };

    if let Ok(mut guard) = h.keepalive_stop.lock() {
        if let Some(stop) = guard.take() {
            stop.store(true, Ordering::Relaxed);
        }
    }

    let ctrl = Arc::new(TransferControl::default());
    if let Ok(mut guard) = h.control.lock() {
        *guard = Some(ctrl.clone());
    }

    let Ok(cfg) = h.cfg.lock().map(|g| g.clone()) else {
        return;
    };
    let file = PathBuf::from(path_str);
    let file_name = file
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("file")
        .to_string();
    let total = std::fs::metadata(&file).map(|m| m.len()).unwrap_or(0);
    let chunk_size = cfg.normalized_chunk_size();
    let nick = cfg.nickname;
    let sink = h.sink;
    let diag = h.diag.clone();
    let handle_addr = handle as usize;

    h.rt.spawn(async move {
        match offer.connect_with_answer(&raw_answer).await {
            Ok(link) => {
                run_send_on_link(
                    link,
                    file,
                    file_name,
                    total,
                    chunk_size,
                    nick,
                    None,
                    ctrl,
                    sink,
                    diag,
                    handle_addr,
                )
                .await;
            }
            Err(e) => {
                let h_ref = unsafe { &*(handle_addr as *const PearLinkCoreHandle) };
                if let Ok(mut guard) = h_ref.control.lock() {
                    *guard = None;
                }
                let msg = e.to_string();
                diag.push(&format!("Error: {msg}"));
                sink.emit(&CoreEvent::Error { message: msg });
            }
        }
    });
}

#[no_mangle]
pub extern "C" fn pearlink_core_start_receive(
    handle: *mut PearLinkCoreHandle,
    offer_code: *const c_char,
) {
    if handle.is_null() {
        return;
    }
    let h = unsafe { &*handle };
    let Some(raw_offer) = cstr_to_string(offer_code) else {
        h.sink.emit(&CoreEvent::Error {
            message: "Invalid connection code.".to_string(),
        });
        return;
    };

    h.reset_internal();
    let ctrl = Arc::new(TransferControl::default());
    if let Ok(mut guard) = h.control.lock() {
        *guard = Some(ctrl.clone());
    }
    let Ok(cfg) = h.cfg.lock().map(|g| g.clone()) else {
        return;
    };

    h.diag.begin_transfer_session("recv", "manual");
    h.diag.push("Generating response code...");
    let sink = h.sink;
    let diag = h.diag.clone();
    let handle_addr = handle as usize;

    h.rt.spawn(async move {
        let answer = match create_answer_with_diag(
            &raw_offer,
            cfg.stun_enabled,
            &cfg.stun_servers,
            &cfg.nickname,
            Some(diag.clone()),
        )
        .await
        {
            Ok(a) => a,
            Err(e) => {
                let msg = e.to_string();
                diag.push(&format!("Error: {msg}"));
                sink.emit(&CoreEvent::Error { message: msg });
                return;
            }
        };

        sink.emit(&CoreEvent::AnswerCodeReady {
            code: answer.answer_code.clone(),
        });

        let link = match answer.wait_connected().await {
            Ok(l) => l,
            Err(e) => {
                let h_ref = unsafe { &*(handle_addr as *const PearLinkCoreHandle) };
                if let Ok(mut guard) = h_ref.control.lock() {
                    *guard = None;
                }
                let msg = e.to_string();
                diag.push(&format!("Error: {msg}"));
                sink.emit(&CoreEvent::Error { message: msg });
                return;
            }
        };

        run_receive_on_link(
            link,
            cfg.download_dir,
            false,
            None,
            ctrl,
            sink,
            diag,
            handle_addr,
        )
        .await;
    });
}

#[no_mangle]
pub extern "C" fn pearlink_core_test_server(
    handle: *mut PearLinkCoreHandle,
    url: *const c_char,
    token: *const c_char,
) {
    if handle.is_null() {
        return;
    }
    let h = unsafe { &*handle };
    let url = cstr_to_string(url).unwrap_or_default();
    let token = cstr_to_string(token).unwrap_or_default();
    let sink = h.sink;

    h.rt.spawn(async move {
        match test_server_connection(&url, &token).await {
            Ok(msg) => sink.emit(&CoreEvent::ServerTestResult {
                ok: true,
                message: msg,
            }),
            Err(e) => sink.emit(&CoreEvent::ServerTestResult {
                ok: false,
                message: e.to_string(),
            }),
        }
    });
}

#[no_mangle]
pub extern "C" fn pearlink_core_start_server_send(
    handle: *mut PearLinkCoreHandle,
    file_path: *const c_char,
) {
    if handle.is_null() {
        return;
    }
    let h = unsafe { &*handle };
    let Some(path_str) = cstr_to_string(file_path) else {
        h.sink.emit(&CoreEvent::Error {
            message: "Invalid file path.".to_string(),
        });
        return;
    };

    h.reset_internal();
    let ctrl = Arc::new(TransferControl::default());
    if let Ok(mut guard) = h.control.lock() {
        *guard = Some(ctrl.clone());
    }
    let cancel = Arc::new(AtomicBool::new(false));
    if let Ok(mut guard) = h.rendezvous_cancel.lock() {
        *guard = Some(cancel.clone());
    }
    let Ok(cfg) = h.cfg.lock().map(|g| g.clone()) else {
        return;
    };

    let file = PathBuf::from(path_str);
    let file_name = file
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("file")
        .to_string();
    let total = std::fs::metadata(&file).map(|m| m.len()).unwrap_or(0);
    let chunk_size = cfg.normalized_chunk_size();
    let sink = h.sink;
    let diag = h.diag.clone();
    let handle_addr = handle as usize;

    diag.begin_transfer_session("send", "server");
    diag.push("Creating 6-digit pairing room on rendezvous server...");

    h.rt.spawn(async move {
        let cancel_check = cancel.clone();
        let res = start_server_send_session_with_diag(
            &cfg.server_url,
            &cfg.server_token,
            cfg.stun_enabled,
            &cfg.stun_servers,
            &cfg.nickname,
            cancel,
            Some(diag.clone()),
            |code, ttl_secs| {
                sink.emit(&CoreEvent::ShortCodeReady { code, ttl_secs });
            },
        )
        .await;

        let h_ref = unsafe { &*(handle_addr as *const PearLinkCoreHandle) };
        if let Ok(mut guard) = h_ref.rendezvous_cancel.lock() {
            *guard = None;
        }

        match res {
            Ok(link) => {
                run_send_on_link(
                    link,
                    file,
                    file_name,
                    total,
                    chunk_size,
                    cfg.nickname,
                    Some((cfg.server_url, cfg.server_token)),
                    ctrl,
                    sink,
                    diag,
                    handle_addr,
                )
                .await;
            }
            Err(e) => {
                if let Ok(mut guard) = h_ref.control.lock() {
                    *guard = None;
                }
                if !cancel_check.load(Ordering::Relaxed) {
                    let msg = e.to_string();
                    diag.push(&format!("Error: {msg}"));
                    sink.emit(&CoreEvent::Error { message: msg });
                }
            }
        }
    });
}

#[no_mangle]
pub extern "C" fn pearlink_core_start_server_receive(
    handle: *mut PearLinkCoreHandle,
    short_code: *const c_char,
) {
    if handle.is_null() {
        return;
    }
    let h = unsafe { &*handle };
    let Some(code_str) = cstr_to_string(short_code) else {
        h.sink.emit(&CoreEvent::Error {
            message: "Invalid 6-digit pairing code.".to_string(),
        });
        return;
    };

    h.reset_internal();
    let ctrl = Arc::new(TransferControl::default());
    if let Ok(mut guard) = h.control.lock() {
        *guard = Some(ctrl.clone());
    }
    let Ok(cfg) = h.cfg.lock().map(|g| g.clone()) else {
        return;
    };

    let sink = h.sink;
    let diag = h.diag.clone();
    let handle_addr = handle as usize;
    diag.begin_transfer_session("recv", "server");
    diag.push("Joining pairing room on rendezvous server...");

    h.rt.spawn(async move {
        let link = match start_server_receive_session_with_diag(
            &cfg.server_url,
            &cfg.server_token,
            &code_str,
            cfg.stun_enabled,
            &cfg.stun_servers,
            &cfg.nickname,
            Some(diag.clone()),
        )
        .await
        {
            Ok(l) => l,
            Err(e) => {
                let h_ref = unsafe { &*(handle_addr as *const PearLinkCoreHandle) };
                if let Ok(mut guard) = h_ref.control.lock() {
                    *guard = None;
                }
                let msg = e.to_string();
                diag.push(&format!("Error: {msg}"));
                sink.emit(&CoreEvent::Error { message: msg });
                return;
            }
        };

        run_receive_on_link(
            link,
            cfg.download_dir,
            cfg.auto_accept,
            Some((cfg.server_url, cfg.server_token)),
            ctrl,
            sink,
            diag,
            handle_addr,
        )
        .await;
    });
}

#[no_mangle]
pub extern "C" fn pearlink_core_respond_incoming(handle: *mut PearLinkCoreHandle, accept: bool) {
    if handle.is_null() {
        return;
    }
    let h = unsafe { &*handle };
    if let Ok(mut guard) = h.pending_decision.lock() {
        if let Some(tx) = guard.take() {
            let _ = tx.send(accept);
        }
    }
}

#[no_mangle]
pub extern "C" fn pearlink_core_pause(handle: *mut PearLinkCoreHandle) {
    if handle.is_null() {
        return;
    }
    let h = unsafe { &*handle };
    if let Ok(guard) = h.control.lock() {
        if let Some(ctrl) = guard.as_ref() {
            ctrl.pause();
        }
    }
}

#[no_mangle]
pub extern "C" fn pearlink_core_resume(handle: *mut PearLinkCoreHandle) {
    if handle.is_null() {
        return;
    }
    let h = unsafe { &*handle };
    if let Ok(guard) = h.control.lock() {
        if let Some(ctrl) = guard.as_ref() {
            ctrl.resume();
        }
    }
}

#[no_mangle]
pub extern "C" fn pearlink_core_cancel(handle: *mut PearLinkCoreHandle) {
    if handle.is_null() {
        return;
    }
    let h = unsafe { &*handle };
    if let Ok(guard) = h.control.lock() {
        if let Some(ctrl) = guard.as_ref() {
            ctrl.cancel();
        }
    }
}

#[no_mangle]
pub extern "C" fn pearlink_core_reset(handle: *mut PearLinkCoreHandle) {
    if handle.is_null() {
        return;
    }
    let h = unsafe { &*handle };
    h.reset_internal();
}

#[no_mangle]
pub extern "C" fn pearlink_core_export_diagnostics(handle: *mut PearLinkCoreHandle) -> *mut c_char {
    if handle.is_null() {
        return std::ptr::null_mut();
    }
    let h = unsafe { &*handle };
    string_to_c(h.diag.export_text())
}

#[no_mangle]
pub extern "C" fn pearlink_core_list_interrupted_json(
    handle: *mut PearLinkCoreHandle,
) -> *mut c_char {
    if handle.is_null() {
        return std::ptr::null_mut();
    }
    let h = unsafe { &*handle };
    let Ok(cfg) = h.cfg.lock().map(|g| g.clone()) else {
        return std::ptr::null_mut();
    };
    let payload = load_interrupted_transfers(&h.data_dir, &cfg.download_dir);
    match serde_json::to_string(&payload) {
        Ok(json) => string_to_c(json),
        Err(_) => std::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "C" fn pearlink_core_delete_partial(
    handle: *mut PearLinkCoreHandle,
    final_path: *const c_char,
) -> bool {
    if handle.is_null() {
        return false;
    }
    let Some(path_str) = cstr_to_string(final_path) else {
        return false;
    };
    let h = unsafe { &*handle };
    let Ok(cfg) = h.cfg.lock().map(|g| g.clone()) else {
        return false;
    };
    delete_pending_incoming(&cfg.download_dir, std::path::Path::new(&path_str)).is_ok()
}

#[no_mangle]
pub extern "C" fn pearlink_core_remove_interrupted_send(
    handle: *mut PearLinkCoreHandle,
    file_path: *const c_char,
) -> bool {
    if handle.is_null() {
        return false;
    }
    let Some(path_str) = cstr_to_string(file_path) else {
        return false;
    };
    let h = unsafe { &*handle };
    remove_interrupted_send(&h.data_dir, &path_str)
}

#[cfg(test)]
mod tests {
    use super::*;

    extern "C" fn noop_cb(_ctx: *mut c_void, _json: *const c_char) {}

    #[test]
    fn ffi_lifecycle_and_config_roundtrip() {
        let handle = pearlink_core_new(Some(noop_cb), std::ptr::null_mut());
        assert!(!handle.is_null());

        let ver = unsafe { CStr::from_ptr(pearlink_core_version()) }.to_str().unwrap();
        assert_eq!(ver, env!("CARGO_PKG_VERSION"));

        let cfg_ptr = pearlink_core_get_config_json(handle);
        assert!(!cfg_ptr.is_null());
        let cfg_str = unsafe { CStr::from_ptr(cfg_ptr) }.to_str().unwrap().to_string();
        assert!(cfg_str.contains("\"config\""));
        pearlink_string_free(cfg_ptr);

        let diag_ptr = pearlink_core_export_diagnostics(handle);
        assert!(!diag_ptr.is_null());
        let diag_str = unsafe { CStr::from_ptr(diag_ptr) }.to_str().unwrap().to_string();
        assert!(diag_str.contains("PearLink started"));
        pearlink_string_free(diag_ptr);

        pearlink_core_free(handle);
    }

    #[test]
    fn ffi_handles_null_pointers_safely() {
        assert!(pearlink_core_get_config_json(std::ptr::null_mut()).is_null());
        assert!(!pearlink_core_save_config_json(std::ptr::null_mut(), std::ptr::null()));
        assert!(pearlink_core_export_diagnostics(std::ptr::null_mut()).is_null());
        assert!(pearlink_core_list_interrupted_json(std::ptr::null_mut()).is_null());
        assert!(!pearlink_core_delete_partial(std::ptr::null_mut(), std::ptr::null()));
        assert!(!pearlink_core_remove_interrupted_send(std::ptr::null_mut(), std::ptr::null()));
        pearlink_core_reset(std::ptr::null_mut());
        pearlink_core_free(std::ptr::null_mut());
        pearlink_string_free(std::ptr::null_mut());
    }
}
