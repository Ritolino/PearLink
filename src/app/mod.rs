mod updater;
mod views;

use crate::config::{load_or_default, resolve_data_dir, save_config, AppConfig};
use crate::diagnostics::DiagnosticLog;
use crate::network::{create_answer, create_offer, ConnectionKind, OfferSession};
use crate::transfer::{
    receive_file_with_control, send_file_with_control, IncomingOffer, TransferControl,
    TransferSummary,
};
use eframe::egui;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Home,
    Send,
    Receive,
    Settings,
}

#[derive(Debug, Clone)]
pub enum TransferPhase {
    Idle,
    PreparingCode,
    WaitingPeerCode,
    Connecting,
    WaitingAccept {
        offer: IncomingOffer,
        sas_code: String,
        conn_kind: ConnectionKind,
        decision_tx: mpsc::SyncSender<bool>,
    },
    Transferring {
        file_name: String,
        peer_nick: String,
        sas_code: String,
        conn_kind: ConnectionKind,
        done: u64,
        total: u64,
        last_sample_at: Instant,
        last_sample_bytes: u64,
        display_speed_mb: f64,
        display_eta_secs: f64,
        baseline_initialized: bool,
        is_sender: bool,
    },
    Completed {
        summary: TransferSummary,
        is_sender: bool,
    },
    Failed(String),
}

pub enum UiEvent {
    OfferReady {
        code: String,
        offer: OfferSession,
        keepalive_stop: Arc<std::sync::atomic::AtomicBool>,
    },
    AnswerCodeReady(String),
    IncomingAcceptPrompt {
        offer: IncomingOffer,
        sas_code: String,
        conn_kind: ConnectionKind,
        decision_tx: mpsc::SyncSender<bool>,
    },
    TransferStarted {
        file_name: String,
        peer_nick: String,
        sas_code: String,
        conn_kind: ConnectionKind,
        total: u64,
        is_sender: bool,
    },
    Progress {
        done: u64,
        total: u64,
    },
    Finished {
        summary: TransferSummary,
        is_sender: bool,
    },
    Error(String),
    UpdateChecked(updater::UpdateCheckState),
}

pub struct PeralinkApp {
    rt: tokio::runtime::Runtime,
    data_dir: PathBuf,
    cfg: AppConfig,
    diag: DiagnosticLog,
    screen: Screen,
    phase: TransferPhase,
    selected_file: Option<PathBuf>,
    offer_code_display: String,
    answer_code_display: String,
    remote_code_input: String,
    pending_offer: Option<OfferSession>,
    keepalive_stop: Option<Arc<std::sync::atomic::AtomicBool>>,
    control: Option<Arc<TransferControl>>,
    rx: mpsc::Receiver<UiEvent>,
    tx: mpsc::Sender<UiEvent>,
    status_toast: Option<(String, Instant)>,
    stun_servers_text: String,
    pub(super) logo_tex: egui::TextureHandle,
    pub(super) update_state: updater::UpdateCheckState,
}

impl PeralinkApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("tokio runtime");
        let data_dir = resolve_data_dir();
        let cfg = load_or_default(&data_dir);
        let stun_servers_text = cfg.stun_servers.join(", ");
        install_system_fonts(&cc.egui_ctx);
        apply_theme(&cc.egui_ctx, cfg.dark_mode);
        let (tx, rx) = mpsc::channel();
        let diag = DiagnosticLog::default();
        diag.push("Peralink started");
        let logo_img = egui::ColorImage::from_rgba_unmultiplied(
            [128, 128],
            include_bytes!("../../assets/peralink-icon-128.rgba"),
        );
        let logo_tex = cc.egui_ctx.load_texture(
            "peralink_logo",
            logo_img,
            egui::TextureOptions::LINEAR,
        );

        Self {
            rt,
            data_dir,
            cfg,
            diag,
            screen: Screen::Home,
            phase: TransferPhase::Idle,
            selected_file: None,
            offer_code_display: String::new(),
            answer_code_display: String::new(),
            remote_code_input: String::new(),
            pending_offer: None,
            keepalive_stop: None,
            control: None,
            rx,
            tx,
            status_toast: None,
            stun_servers_text,
            logo_tex,
            update_state: updater::UpdateCheckState::Idle,
        }
    }

    fn toast(&mut self, msg: impl Into<String>) {
        self.status_toast = Some((msg.into(), Instant::now()));
    }

    pub(super) fn start_update_check(&mut self, ctx: &egui::Context) {
        if matches!(self.update_state, updater::UpdateCheckState::Checking) {
            return;
        }
        self.update_state = updater::UpdateCheckState::Checking;
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let state = updater::check_github_latest_release(env!("CARGO_PKG_VERSION"));
            let _ = tx.send(UiEvent::UpdateChecked(state));
            ctx.request_repaint();
        });
    }

    fn save_cfg(&mut self) {
        let _ = save_config(&self.data_dir, &self.cfg);
    }

    fn reset_session(&mut self) {
        if let Some(stop) = self.keepalive_stop.take() {
            stop.store(true, Ordering::Relaxed);
        }
        if let Some(ctrl) = self.control.take() {
            ctrl.cancel();
        }
        self.pending_offer = None;
        self.offer_code_display.clear();
        self.answer_code_display.clear();
        self.remote_code_input.clear();
        self.phase = TransferPhase::Idle;
    }

    fn start_generate_offer(&mut self, ctx: &egui::Context) {
        self.reset_session();
        self.phase = TransferPhase::PreparingCode;
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        let stun_en = self.cfg.stun_enabled;
        let stun_srv = self.cfg.stun_servers.clone();
        let nick = self.cfg.nickname.clone();
        self.diag.push("Generating connection code...");

        self.rt.spawn(async move {
            match create_offer(stun_en, &stun_srv, &nick).await {
                Ok(offer) => {
                    let code = offer.offer_code.clone();
                    let keepalive_stop = offer.start_nat_keepalive();
                    let _ = tx.send(UiEvent::OfferReady {
                        code,
                        offer,
                        keepalive_stop,
                    });
                }
                Err(e) => {
                    let _ = tx.send(UiEvent::Error(e.to_string()));
                }
            }
            ctx.request_repaint();
        });
    }

    fn start_connect_sender(&mut self, ctx: &egui::Context) {
        let Some(offer) = self.pending_offer.take() else {
            return;
        };
        let Some(file_path) = self.selected_file.clone() else {
            return;
        };
        if let Some(stop) = self.keepalive_stop.take() {
            stop.store(true, Ordering::Relaxed);
        }

        let raw_answer = self.remote_code_input.clone();
        let ctrl = Arc::new(TransferControl::default());
        self.control = Some(ctrl.clone());
        self.phase = TransferPhase::Connecting;

        let tx = self.tx.clone();
        let ctx = ctx.clone();
        let chunk_size = self.cfg.normalized_chunk_size();
        let nick = self.cfg.nickname.clone();
        let file_name = file_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("file")
            .to_string();
        let total = std::fs::metadata(&file_path).map(|m| m.len()).unwrap_or(0);

        self.rt.spawn(async move {
            match offer.connect_with_answer(&raw_answer).await {
                Ok(mut link) => {
                    let _ = tx.send(UiEvent::TransferStarted {
                        file_name,
                        peer_nick: link.peer_nickname.clone(),
                        sas_code: link.sas_code.clone(),
                        conn_kind: link.connection_kind,
                        total,
                        is_sender: true,
                    });
                    ctx.request_repaint();

                    let tx_p = tx.clone();
                    let ctx_p = ctx.clone();
                    let mut last_ui = Instant::now() - Duration::from_secs(1);
                    let res = send_file_with_control(
                        &mut link,
                        &file_path,
                        chunk_size,
                        &nick,
                        &ctrl,
                        |done, tot| {
                            if last_ui.elapsed() >= Duration::from_millis(100) || done == tot {
                                let _ = tx_p.send(UiEvent::Progress { done, total: tot });
                                ctx_p.request_repaint();
                                last_ui = Instant::now();
                            }
                        },
                    )
                    .await;
                    link.close().await;

                    match res {
                        Ok(summary) => {
                            let _ = tx.send(UiEvent::Finished {
                                summary,
                                is_sender: true,
                            });
                        }
                        Err(e) => {
                            let _ = tx.send(UiEvent::Error(e.to_string()));
                        }
                    }
                }
                Err(e) => {
                    let _ = tx.send(UiEvent::Error(e.to_string()));
                }
            }
            ctx.request_repaint();
        });
    }

    fn start_generate_answer(&mut self, ctx: &egui::Context) {
        let raw_offer = self.remote_code_input.clone();
        self.reset_session();
        self.remote_code_input = raw_offer.clone();
        self.phase = TransferPhase::PreparingCode;

        let tx = self.tx.clone();
        let ctx = ctx.clone();
        let stun_en = self.cfg.stun_enabled;
        let stun_srv = self.cfg.stun_servers.clone();
        let nick = self.cfg.nickname.clone();
        let out_dir = self.cfg.download_dir.clone();
        let ctrl = Arc::new(TransferControl::default());
        self.control = Some(ctrl.clone());
        self.diag.push("Generating response code...");

        self.rt.spawn(async move {
            let answer = match create_answer(&raw_offer, stun_en, &stun_srv, &nick).await {
                Ok(a) => a,
                Err(e) => {
                    let _ = tx.send(UiEvent::Error(e.to_string()));
                    ctx.request_repaint();
                    return;
                }
            };
            let code = answer.answer_code.clone();
            let _ = tx.send(UiEvent::AnswerCodeReady(code));
            ctx.request_repaint();

            let mut link = match answer.wait_connected().await {
                Ok(l) => l,
                Err(e) => {
                    let _ = tx.send(UiEvent::Error(e.to_string()));
                    ctx.request_repaint();
                    return;
                }
            };

            let sas_code = link.sas_code.clone();
            let conn_kind = link.connection_kind;
            let tx_cb = tx.clone();
            let ctx_cb = ctx.clone();
            let tx_prog = tx.clone();
            let ctx_prog = ctx.clone();
            let mut last_ui = Instant::now();

            let res = receive_file_with_control(
                &mut link,
                &out_dir,
                &ctrl,
                |offer| {
                    let (d_tx, d_rx) = mpsc::sync_channel::<bool>(1);
                    let _ = tx_cb.send(UiEvent::IncomingAcceptPrompt {
                        offer: offer.clone(),
                        sas_code: sas_code.clone(),
                        conn_kind,
                        decision_tx: d_tx,
                    });
                    ctx_cb.request_repaint();
                    let accepted = d_rx.recv().unwrap_or(false);
                    if accepted {
                        let _ = tx_cb.send(UiEvent::TransferStarted {
                            file_name: offer.sanitized_name.clone(),
                            peer_nick: offer.peer_nickname.clone(),
                            sas_code: sas_code.clone(),
                            conn_kind,
                            total: offer.size,
                            is_sender: false,
                        });
                        ctx_cb.request_repaint();
                    }
                    accepted
                },
                |done, total| {
                    if last_ui.elapsed() >= Duration::from_millis(80) || done == total {
                        last_ui = Instant::now();
                        let _ = tx_prog.send(UiEvent::Progress { done, total });
                        ctx_prog.request_repaint();
                    }
                },
            )
            .await;

            link.close().await;
            match res {
                Ok(summary) => {
                    let _ = tx.send(UiEvent::Finished {
                        summary,
                        is_sender: false,
                    });
                }
                Err(e) => {
                    let _ = tx.send(UiEvent::Error(e.to_string()));
                }
            }
            ctx.request_repaint();
        });
    }

    fn poll_events(&mut self) {
        while let Ok(evt) = self.rx.try_recv() {
            match evt {
                UiEvent::OfferReady {
                    code,
                    offer,
                    keepalive_stop,
                } => {
                    copy_clipboard(&code);
                    self.offer_code_display = code;
                    self.pending_offer = Some(offer);
                    self.keepalive_stop = Some(keepalive_stop);
                    self.phase = TransferPhase::WaitingPeerCode;
                    self.toast("Connection code copied to clipboard.");
                }
                UiEvent::AnswerCodeReady(code) => {
                    copy_clipboard(&code);
                    self.answer_code_display = code;
                    self.phase = TransferPhase::WaitingPeerCode;
                    self.toast("Response code copied to clipboard.");
                }
                UiEvent::IncomingAcceptPrompt {
                    offer,
                    sas_code,
                    conn_kind,
                    decision_tx,
                } => {
                    self.phase = TransferPhase::WaitingAccept {
                        offer,
                        sas_code,
                        conn_kind,
                        decision_tx,
                    };
                }
                UiEvent::TransferStarted {
                    file_name,
                    peer_nick,
                    sas_code,
                    conn_kind,
                    total,
                    is_sender,
                } => {
                    self.diag.push(&format!(
                        "Connected ({}), SAS {}",
                        conn_kind.label(),
                        sas_code
                    ));
                    self.phase = TransferPhase::Transferring {
                        file_name,
                        peer_nick,
                        sas_code,
                        conn_kind,
                        done: 0,
                        total,
                        last_sample_at: Instant::now(),
                        last_sample_bytes: 0,
                        display_speed_mb: 0.0,
                        display_eta_secs: 0.0,
                        baseline_initialized: false,
                        is_sender,
                    };
                }
                UiEvent::Progress { done, total } => {
                    let paused = self.control.as_ref().is_some_and(|c| c.is_paused());
                    if let TransferPhase::Transferring {
                        done: d,
                        total: t,
                        last_sample_at,
                        last_sample_bytes,
                        display_speed_mb,
                        display_eta_secs,
                        baseline_initialized,
                        ..
                    } = &mut self.phase
                    {
                        *d = done;
                        *t = total;
                        if !*baseline_initialized {
                            *baseline_initialized = true;
                            if done > 512 * 1024 {
                                *last_sample_at = Instant::now();
                                *last_sample_bytes = done;
                                *display_speed_mb = 0.0;
                                *display_eta_secs = 0.0;
                                continue;
                            }
                        }
                        if paused {
                            *last_sample_at = Instant::now();
                            *last_sample_bytes = done;
                        } else {
                            let elapsed = last_sample_at.elapsed().as_secs_f64();
                            if elapsed >= 0.5 {
                                let delta = done.saturating_sub(*last_sample_bytes) as f64;
                                let inst_mb = (delta / (1024.0 * 1024.0)) / elapsed;
                                *display_speed_mb = if *display_speed_mb > 0.01 {
                                    0.35 * inst_mb + 0.65 * *display_speed_mb
                                } else {
                                    inst_mb
                                };
                                *display_eta_secs = if *display_speed_mb > 0.01 && total > done {
                                    ((total - done) as f64 / (1024.0 * 1024.0)) / *display_speed_mb
                                } else {
                                    0.0
                                };
                                *last_sample_at = Instant::now();
                                *last_sample_bytes = done;
                            }
                        }
                    }
                }
                UiEvent::Finished { summary, is_sender } => {
                    self.diag.push(&format!(
                        "Transfer completed ({:.2} MB/s)",
                        summary.avg_mb_per_sec
                    ));
                    self.control = None;
                    self.phase = TransferPhase::Completed { summary, is_sender };
                }
                UiEvent::Error(msg) => {
                    self.diag.push(&format!("Error: {msg}"));
                    self.control = None;
                    if let Some(stop) = self.keepalive_stop.take() {
                        stop.store(true, Ordering::Relaxed);
                    }
                    self.phase = TransferPhase::Failed(msg);
                }
                UiEvent::UpdateChecked(state) => {
                    self.update_state = state;
                }
            }
        }
    }
}



impl eframe::App for PeralinkApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.poll_events();

        // Handle drag & drop of files when on Home or Send screen.
        let dropped = ui.ctx().input(|i| i.raw.dropped_files.clone());
        if let Some(first) = dropped.first() {
            let path = first.path();
            if path.is_file() {
                self.selected_file = Some(path.to_path_buf());
                self.screen = Screen::Send;
            }
        }

        if let Some((_, t)) = &self.status_toast {
            if t.elapsed() > Duration::from_secs(4) {
                self.status_toast = None;
            }
        }

        let panel_frame = egui::Frame::central_panel(ui.style())
            .inner_margin(egui::Margin::same(22));
        egui::CentralPanel::default().frame(panel_frame).show(ui, |ui| {
            self.render_root(ui);
        });
    }
}

fn install_system_fonts(ctx: &egui::Context) {
    #[cfg(target_os = "windows")]
    {
        let fonts_dir = std::env::var_os("WINDIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
            .join("Fonts");

        if let Ok(bytes) = std::fs::read(fonts_dir.join("segoeui.ttf")) {
            ctx.add_font(egui::epaint::text::FontInsert::new(
                "segoe_ui",
                egui::FontData::from_owned(bytes),
                vec![egui::epaint::text::InsertFontFamily {
                    family: egui::FontFamily::Proportional,
                    priority: egui::epaint::text::FontPriority::Highest,
                }],
            ));
        }

        if let Ok(bytes) = std::fs::read(fonts_dir.join("consola.ttf")) {
            ctx.add_font(egui::epaint::text::FontInsert::new(
                "consolas",
                egui::FontData::from_owned(bytes),
                vec![egui::epaint::text::InsertFontFamily {
                    family: egui::FontFamily::Monospace,
                    priority: egui::epaint::text::FontPriority::Highest,
                }],
            ));
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = ctx;
    }
}

pub fn apply_theme(ctx: &egui::Context, dark_mode: Option<bool>) {
    let is_dark = dark_mode.unwrap_or(true);
    let visuals = if is_dark {
        let mut v = egui::Visuals::dark();
        v.text_options.font_hinting = true;
        v.text_options.subpixel_binning = false;

        let bg = egui::Color32::from_rgb(7, 15, 29);
        let surface_well = egui::Color32::from_rgb(10, 22, 40);
        let surface_elevated = egui::Color32::from_rgb(17, 34, 61);
        let surface_hover = egui::Color32::from_rgb(24, 46, 82);
        let border = egui::Color32::from_rgba_unmultiplied(255, 255, 255, 31);
        let accent = egui::Color32::from_rgb(41, 121, 255);
        let text_primary = egui::Color32::from_rgb(232, 238, 248);
        let text_secondary = egui::Color32::from_rgb(214, 223, 236);

        v.panel_fill = bg;
        v.window_fill = bg;
        v.extreme_bg_color = surface_well;
        v.faint_bg_color = surface_well;

        v.widgets.noninteractive.bg_fill = surface_elevated;
        v.widgets.noninteractive.weak_bg_fill = surface_elevated;
        v.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, border);
        v.widgets.noninteractive.fg_stroke = egui::Stroke::new(1.0, text_secondary);
        v.widgets.noninteractive.corner_radius = egui::CornerRadius::same(12);

        v.widgets.inactive.bg_fill = surface_elevated;
        v.widgets.inactive.weak_bg_fill = surface_elevated;
        v.widgets.inactive.bg_stroke = egui::Stroke::new(1.0, border);
        v.widgets.inactive.fg_stroke = egui::Stroke::new(1.0, text_primary);
        v.widgets.inactive.corner_radius = egui::CornerRadius::same(10);

        v.widgets.hovered.bg_fill = surface_hover;
        v.widgets.hovered.weak_bg_fill = surface_hover;
        v.widgets.hovered.bg_stroke = egui::Stroke::new(1.0, accent);
        v.widgets.hovered.fg_stroke = egui::Stroke::new(1.0, text_primary);
        v.widgets.hovered.corner_radius = egui::CornerRadius::same(10);

        v.widgets.active.bg_fill = surface_hover;
        v.widgets.active.bg_stroke = egui::Stroke::new(1.0, accent);
        v.widgets.active.fg_stroke = egui::Stroke::new(1.0, text_primary);
        v.widgets.active.corner_radius = egui::CornerRadius::same(10);

        v.selection.bg_fill = accent;
        v.selection.stroke = egui::Stroke::new(1.0, text_primary);
        v
    } else {
        let mut v = egui::Visuals::light();
        v.text_options.font_hinting = true;
        v.text_options.subpixel_binning = false;

        let bg = egui::Color32::WHITE;
        let surface_ice = egui::Color32::from_rgb(245, 248, 255);
        let surface_hover = egui::Color32::from_rgb(235, 242, 255);
        let border = egui::Color32::from_rgb(226, 234, 248);
        let accent = egui::Color32::from_rgb(0, 87, 255);
        let deep_navy = egui::Color32::from_rgb(10, 22, 40);

        v.panel_fill = bg;
        v.window_fill = bg;
        v.extreme_bg_color = bg;
        v.faint_bg_color = surface_ice;

        v.widgets.noninteractive.bg_fill = surface_ice;
        v.widgets.noninteractive.weak_bg_fill = surface_ice;
        v.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, border);
        v.widgets.noninteractive.fg_stroke = egui::Stroke::new(1.0, deep_navy);
        v.widgets.noninteractive.corner_radius = egui::CornerRadius::same(12);

        v.widgets.inactive.bg_fill = surface_ice;
        v.widgets.inactive.weak_bg_fill = surface_ice;
        v.widgets.inactive.bg_stroke = egui::Stroke::new(1.0, border);
        v.widgets.inactive.fg_stroke = egui::Stroke::new(1.0, deep_navy);
        v.widgets.inactive.corner_radius = egui::CornerRadius::same(10);

        v.widgets.hovered.bg_fill = surface_hover;
        v.widgets.hovered.weak_bg_fill = surface_hover;
        v.widgets.hovered.bg_stroke = egui::Stroke::new(1.0, accent);
        v.widgets.hovered.fg_stroke = egui::Stroke::new(1.0, deep_navy);
        v.widgets.hovered.corner_radius = egui::CornerRadius::same(10);

        v.widgets.active.bg_fill = surface_hover;
        v.widgets.active.bg_stroke = egui::Stroke::new(1.0, accent);
        v.widgets.active.fg_stroke = egui::Stroke::new(1.0, deep_navy);
        v.widgets.active.corner_radius = egui::CornerRadius::same(10);

        v.selection.bg_fill = accent;
        v.selection.stroke = egui::Stroke::new(1.0, egui::Color32::WHITE);
        v
    };

    let theme = if is_dark {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    };
    ctx.set_theme(theme);
    ctx.set_visuals_of(theme, visuals);

    let mut style = (*ctx.style_of(theme)).clone();
    style.spacing.item_spacing = egui::vec2(8.0, 8.0);
    style.spacing.button_padding = egui::vec2(12.0, 8.0);
    style.text_styles.insert(
        egui::TextStyle::Heading,
        egui::FontId::proportional(22.0),
    );
    style.text_styles.insert(
        egui::TextStyle::Body,
        egui::FontId::proportional(15.0),
    );
    style.text_styles.insert(
        egui::TextStyle::Button,
        egui::FontId::proportional(14.0),
    );
    style.text_styles.insert(
        egui::TextStyle::Small,
        egui::FontId::proportional(13.0),
    );
    style.text_styles.insert(
        egui::TextStyle::Monospace,
        egui::FontId::monospace(14.0),
    );
    ctx.set_style_of(theme, style);
}

pub fn copy_clipboard(text: &str) -> bool {
    arboard::Clipboard::new()
        .and_then(|mut cb| cb.set_text(text.to_string()))
        .is_ok()
}

pub fn read_clipboard() -> Option<String> {
    arboard::Clipboard::new().ok().and_then(|mut cb| cb.get_text().ok())
}
