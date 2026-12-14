use crate::config::{load_or_default, resolve_data_dir, save_config, AppConfig};
use crate::diagnostics::DiagnosticLog;
use crate::network::{create_answer, create_offer, init_crypto, OfferSession};
use crate::transfer::{
    receive_file_with_control, send_file_with_control, TransferControl,
};
use serde::Serialize;
use std::ffi::{c_char, c_void, CStr, CString};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

pub type PeralinkEventCallback = extern "C" fn(ctx: *mut c_void, event_json: *const c_char);

#[derive(Clone, Copy)]
struct CallbackSink {
    cb: Option<PeralinkEventCallback>,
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
    Progress {
        done: u64,
        total: u64,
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

pub struct PeralinkCoreHandle {
    rt: tokio::runtime::Runtime,
    data_dir: PathBuf,
    cfg: Mutex<AppConfig>,
    diag: DiagnosticLog,
    pending_offer: Mutex<Option<OfferSession>>,
    keepalive_stop: Mutex<Option<Arc<AtomicBool>>>,
    control: Mutex<Option<Arc<TransferControl>>>,
    pending_decision: Mutex<Option<mpsc::SyncSender<bool>>>,
    sink: CallbackSink,
}

impl PeralinkCoreHandle {
    fn reset_internal(&self) {
        if let Ok(mut guard) = self.keepalive_stop.lock() {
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
pub extern "C" fn peralink_core_version() -> *const c_char {
    concat!(env!("CARGO_PKG_VERSION"), "\0").as_ptr() as *const c_char
}

#[no_mangle]
pub extern "C" fn peralink_core_new(
    cb: Option<PeralinkEventCallback>,
    ctx: *mut c_void,
) -> *mut PeralinkCoreHandle {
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
    diag.push("Peralink started");

    let handle = Box::new(PeralinkCoreHandle {
        rt,
        data_dir,
        cfg: Mutex::new(cfg),
        diag,
        pending_offer: Mutex::new(None),
        keepalive_stop: Mutex::new(None),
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
pub extern "C" fn peralink_core_free(handle: *mut PeralinkCoreHandle) {
    if handle.is_null() {
        return;
    }
    let boxed = unsafe { Box::from_raw(handle) };
    boxed.reset_internal();
    drop(boxed);
}

#[no_mangle]
pub extern "C" fn peralink_string_free(s: *mut c_char) {
    if s.is_null() {
        return;
    }
    unsafe {
        drop(CString::from_raw(s));
    }
}

#[no_mangle]
pub extern "C" fn peralink_core_get_config_json(handle: *mut PeralinkCoreHandle) -> *mut c_char {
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
pub extern "C" fn peralink_core_save_config_json(
    handle: *mut PeralinkCoreHandle,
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
pub extern "C" fn peralink_core_start_offer(handle: *mut PeralinkCoreHandle) {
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

    h.diag.push("Generating connection code...");
    let sink = h.sink;
    let handle_addr = handle as usize;

    h.rt.spawn(async move {
        match create_offer(cfg.stun_enabled, &cfg.stun_servers, &cfg.nickname).await {
            Ok(offer) => {
                let code = offer.offer_code.clone();
                let keepalive = offer.start_nat_keepalive();
                let h_ref = unsafe { &*(handle_addr as *const PeralinkCoreHandle) };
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
                let h_ref = unsafe { &*(handle_addr as *const PeralinkCoreHandle) };
                h_ref.diag.push(&format!("Error: {msg}"));
                sink.emit(&CoreEvent::Error { message: msg });
            }
        }
    });
}

#[no_mangle]
pub extern "C" fn peralink_core_connect_sender(
    handle: *mut PeralinkCoreHandle,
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
            Ok(mut link) => {
                let conn_label = link.connection_kind.label().to_string();
                diag.push(&format!("Connected ({conn_label}), SAS {}", link.sas_code));
                sink.emit(&CoreEvent::TransferStarted {
                    file_name,
                    peer_nick: link.peer_nickname.clone(),
                    sas_code: link.sas_code.clone(),
                    conn_kind: conn_label,
                    total,
                    is_sender: true,
                });

                let mut last_ui = Instant::now() - Duration::from_secs(1);
                let res = send_file_with_control(
                    &mut link,
                    &file,
                    chunk_size,
                    &nick,
                    &ctrl,
                    |done, tot| {
                        if last_ui.elapsed() >= Duration::from_millis(80) || done == tot {
                            sink.emit(&CoreEvent::Progress { done, total: tot });
                            last_ui = Instant::now();
                        }
                    },
                )
                .await;
                link.close().await;

                let h_ref = unsafe { &*(handle_addr as *const PeralinkCoreHandle) };
                if let Ok(mut guard) = h_ref.control.lock() {
                    *guard = None;
                }

                match res {
                    Ok(summary) => {
                        diag.push(&format!(
                            "Transfer completed ({:.2} MB/s)",
                            summary.avg_mb_per_sec
                        ));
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
                        let msg = e.to_string();
                        diag.push(&format!("Error: {msg}"));
                        sink.emit(&CoreEvent::Error { message: msg });
                    }
                }
            }
            Err(e) => {
                let h_ref = unsafe { &*(handle_addr as *const PeralinkCoreHandle) };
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
pub extern "C" fn peralink_core_start_receive(
    handle: *mut PeralinkCoreHandle,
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

    h.diag.push("Generating response code...");
    let sink = h.sink;
    let diag = h.diag.clone();
    let handle_addr = handle as usize;

    h.rt.spawn(async move {
        let answer = match create_answer(&raw_offer, cfg.stun_enabled, &cfg.stun_servers, &cfg.nickname).await {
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

        let mut link = match answer.wait_connected().await {
            Ok(l) => l,
            Err(e) => {
                let h_ref = unsafe { &*(handle_addr as *const PeralinkCoreHandle) };
                if let Ok(mut guard) = h_ref.control.lock() {
                    *guard = None;
                }
                let msg = e.to_string();
                diag.push(&format!("Error: {msg}"));
                sink.emit(&CoreEvent::Error { message: msg });
                return;
            }
        };

        let sas_code = link.sas_code.clone();
        let conn_label = link.connection_kind.label().to_string();
        let mut last_ui = Instant::now();

        let res = receive_file_with_control(
            &mut link,
            &cfg.download_dir,
            &ctrl,
            |offer| {
                let (d_tx, d_rx) = mpsc::sync_channel::<bool>(1);
                let h_ref = unsafe { &*(handle_addr as *const PeralinkCoreHandle) };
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

                let accepted = d_rx.recv().unwrap_or(false);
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
            |done, total| {
                if last_ui.elapsed() >= Duration::from_millis(80) || done == total {
                    last_ui = Instant::now();
                    sink.emit(&CoreEvent::Progress { done, total });
                }
            },
        )
        .await;

        link.close().await;
        let h_ref = unsafe { &*(handle_addr as *const PeralinkCoreHandle) };
        if let Ok(mut guard) = h_ref.control.lock() {
            *guard = None;
        }
        if let Ok(mut guard) = h_ref.pending_decision.lock() {
            *guard = None;
        }

        match res {
            Ok(summary) => {
                diag.push(&format!(
                    "Transfer completed ({:.2} MB/s)",
                    summary.avg_mb_per_sec
                ));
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
                let msg = e.to_string();
                diag.push(&format!("Error: {msg}"));
                sink.emit(&CoreEvent::Error { message: msg });
            }
        }
    });
}

#[no_mangle]
pub extern "C" fn peralink_core_respond_incoming(handle: *mut PeralinkCoreHandle, accept: bool) {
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
pub extern "C" fn peralink_core_pause(handle: *mut PeralinkCoreHandle) {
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
pub extern "C" fn peralink_core_resume(handle: *mut PeralinkCoreHandle) {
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
pub extern "C" fn peralink_core_cancel(handle: *mut PeralinkCoreHandle) {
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
pub extern "C" fn peralink_core_reset(handle: *mut PeralinkCoreHandle) {
    if handle.is_null() {
        return;
    }
    let h = unsafe { &*handle };
    h.reset_internal();
}

#[no_mangle]
pub extern "C" fn peralink_core_export_diagnostics(handle: *mut PeralinkCoreHandle) -> *mut c_char {
    if handle.is_null() {
        return std::ptr::null_mut();
    }
    let h = unsafe { &*handle };
    string_to_c(h.diag.export_text())
}

#[cfg(test)]
mod tests {
    use super::*;

    extern "C" fn noop_cb(_ctx: *mut c_void, _json: *const c_char) {}

    #[test]
    fn ffi_lifecycle_and_config_roundtrip() {
        let handle = peralink_core_new(Some(noop_cb), std::ptr::null_mut());
        assert!(!handle.is_null());

        let ver = unsafe { CStr::from_ptr(peralink_core_version()) }.to_str().unwrap();
        assert_eq!(ver, env!("CARGO_PKG_VERSION"));

        let cfg_ptr = peralink_core_get_config_json(handle);
        assert!(!cfg_ptr.is_null());
        let cfg_str = unsafe { CStr::from_ptr(cfg_ptr) }.to_str().unwrap().to_string();
        assert!(cfg_str.contains("\"config\""));
        peralink_string_free(cfg_ptr);

        let diag_ptr = peralink_core_export_diagnostics(handle);
        assert!(!diag_ptr.is_null());
        let diag_str = unsafe { CStr::from_ptr(diag_ptr) }.to_str().unwrap().to_string();
        assert!(diag_str.contains("Peralink started"));
        peralink_string_free(diag_ptr);

        peralink_core_free(handle);
    }

    #[test]
    fn ffi_handles_null_pointers_safely() {
        assert!(peralink_core_get_config_json(std::ptr::null_mut()).is_null());
        assert!(!peralink_core_save_config_json(std::ptr::null_mut(), std::ptr::null()));
        assert!(peralink_core_export_diagnostics(std::ptr::null_mut()).is_null());
        peralink_core_reset(std::ptr::null_mut());
        peralink_core_free(std::ptr::null_mut());
        peralink_string_free(std::ptr::null_mut());
    }
}
