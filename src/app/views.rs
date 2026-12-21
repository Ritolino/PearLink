use super::updater::{UpdateCheckState, GITHUB_REPO_URL};
use super::{
    apply_theme, copy_clipboard, read_clipboard, PearLinkApp, Screen, ServerTestState,
    TransferPhase,
};
use crate::config::ConnectionMode;
use eframe::egui;
use std::path::Path;
use std::time::Duration;

const SUCCESS: egui::Color32 = egui::Color32::from_rgb(16, 185, 129);
const WARNING: egui::Color32 = egui::Color32::from_rgb(245, 158, 11);
const DANGER: egui::Color32 = egui::Color32::from_rgb(239, 68, 68);

fn accent_color(ui: &egui::Ui) -> egui::Color32 {
    if ui.visuals().dark_mode {
        egui::Color32::from_rgb(41, 121, 255)
    } else {
        egui::Color32::from_rgb(0, 87, 255)
    }
}

fn accent_soft(ui: &egui::Ui) -> egui::Color32 {
    if ui.visuals().dark_mode {
        egui::Color32::from_rgba_unmultiplied(41, 121, 255, 34)
    } else {
        egui::Color32::from_rgba_unmultiplied(0, 87, 255, 34)
    }
}

fn section_label(ui: &mut egui::Ui, text: &str) {
    ui.label(
        egui::RichText::new(text)
            .small()
            .strong()
            .color(ui.visuals().weak_text_color()),
    );
}

fn primary_button(ui: &mut egui::Ui, enabled: bool, label: &str) -> egui::Response {
    let accent = accent_color(ui);
    let btn = egui::Button::new(
        egui::RichText::new(label)
            .size(15.0)
            .strong()
            .color(egui::Color32::from_rgb(245, 248, 255)),
    )
    .fill(if enabled {
        accent
    } else {
        egui::Color32::from_rgb(65, 68, 92)
    })
    .stroke(egui::Stroke::NONE)
    .corner_radius(10.0);
    ui.add_enabled_ui(enabled, |ui| {
        ui.add_sized(egui::vec2(ui.available_width(), 42.0), btn)
    })
    .inner
}

fn card_frame(ui: &egui::Ui) -> egui::Frame {
    egui::Frame::group(ui.style())
        .fill(ui.visuals().widgets.noninteractive.bg_fill)
        .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
        .corner_radius(12.0)
        .inner_margin(egui::Margin::same(14))
}

impl PearLinkApp {
    pub(super) fn render_root(&mut self, ui: &mut egui::Ui) {
        self.render_header(ui);
        ui.add_space(10.0);

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                match self.screen {
                    Screen::Home => self.render_home(ui),
                    Screen::Send => self.render_send(ui),
                    Screen::Receive => self.render_receive(ui),
                    Screen::Settings => self.render_settings(ui),
                }

                if let Some((msg, _)) = &self.status_toast {
                    ui.add_space(12.0);
                    egui::Frame::NONE
                        .fill(accent_soft(ui))
                        .stroke(egui::Stroke::new(1.0, accent_color(ui)))
                        .corner_radius(10.0)
                        .inner_margin(egui::Margin::symmetric(12, 8))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(egui::RichText::new(msg).small().strong());
                        });
                }
            });
    }

    fn render_header(&mut self, ui: &mut egui::Ui) {
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), 42.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.image((self.logo_tex.id(), egui::vec2(36.0, 36.0)));
                ui.add_space(6.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.label(egui::RichText::new("PearLink").size(20.0).strong());
                    ui.label(
                        egui::RichText::new(format!(
                            "Version {} • Direct P2P",
                            env!("CARGO_PKG_VERSION")
                        ))
                        .weak()
                        .small(),
                    );
                });

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let on_home = self.screen == Screen::Home;
                    let btn_label = if on_home { "⚙ Settings" } else { "← Home" };
                    let pill = egui::Button::new(btn_label)
                        .fill(ui.visuals().widgets.inactive.bg_fill)
                        .corner_radius(8.0)
                        .min_size(egui::vec2(0.0, 32.0));

                    if ui.add(pill).clicked() {
                        if on_home {
                            self.screen = Screen::Settings;
                        } else {
                            let busy = matches!(self.phase, TransferPhase::Transferring { .. });
                            if !busy {
                                self.reset_session();
                                self.refresh_interrupted();
                            }
                            self.screen = Screen::Home;
                        }
                    }
                });
            },
        );
        ui.add_space(4.0);
        ui.separator();
    }

    fn render_home(&mut self, ui: &mut egui::Ui) {
        ui.add_space(6.0);
        let is_server = self.cfg.connection_mode == ConnectionMode::SelfHosted;

        let send_btn = egui::Button::new(
            egui::RichText::new("📤   Send a file")
                .size(17.0)
                .strong()
                .color(egui::Color32::from_rgb(245, 248, 255)),
        )
        .fill(accent_color(ui))
        .stroke(egui::Stroke::NONE)
        .corner_radius(12.0);

        if ui
            .add_sized(egui::vec2(ui.available_width(), 64.0), send_btn)
            .clicked()
        {
            if is_server {
                if let Some(path) = rfd::FileDialog::new().pick_file() {
                    self.reset_session();
                    self.selected_file = Some(path);
                    self.start_server_send(ui.ctx());
                }
            } else {
                self.reset_session();
                self.screen = Screen::Send;
            }
        }

        ui.add_space(10.0);

        if is_server {
            card_frame(ui).show(ui, |ui| {
                ui.set_width(ui.available_width());
                section_label(ui, "RECEIVE WITH 6-DIGIT CODE");
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let resp = ui.add_sized(
                        egui::vec2((ui.available_width() - 122.0).max(140.0), 36.0),
                        egui::TextEdit::singleline(&mut self.short_code_input)
                            .font(egui::FontId::monospace(16.0))
                            .align(egui::Align2::LEFT_CENTER)
                            .margin(egui::Margin::symmetric(10, 6))
                            .hint_text("482-915"),
                    );
                    let enter = resp.has_focus()
                        && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    let ready = self
                        .short_code_input
                        .chars()
                        .filter(|c| c.is_ascii_digit())
                        .count()
                        == 6;
                    let recv_btn = ui.add_enabled_ui(ready, |ui| {
                        ui.add_sized(
                            egui::vec2(114.0, 36.0),
                            egui::Button::new(egui::RichText::new("📥  Receive").strong()),
                        )
                    });
                    if recv_btn.inner.clicked() || (ready && enter) {
                        self.start_server_receive(ui.ctx());
                    }
                });
            });
        } else {
            let recv_btn = egui::Button::new(
                egui::RichText::new("📥   Receive a file").size(17.0).strong(),
            )
            .corner_radius(12.0);

            if ui
                .add_sized(egui::vec2(ui.available_width(), 64.0), recv_btn)
                .clicked()
            {
                self.reset_session();
                self.screen = Screen::Receive;
            }
        }

        ui.add_space(18.0);

        let drop_height = 148.0;
        let (rect, response) = ui.allocate_exact_size(
            egui::vec2(ui.available_width(), drop_height),
            egui::Sense::click(),
        );
        let is_hovering_file = ui.ctx().input(|i| !i.raw.hovered_files.is_empty());
        let is_hovered = ui.rect_contains_pointer(rect);
        let border_color = if is_hovering_file || is_hovered {
            accent_color(ui)
        } else {
            ui.visuals().widgets.noninteractive.bg_stroke.color
        };
        let fill_color = if is_hovering_file {
            accent_soft(ui)
        } else {
            ui.visuals().extreme_bg_color
        };

        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 12.0, fill_color);
        draw_dashed_rounded_rect(&painter, rect.shrink(1.5), 12.0, border_color);

        let mut child_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(rect)
                .layout(egui::Layout::top_down(egui::Align::Center)),
        );
        child_ui.add_space(34.0);
        child_ui.add(egui::Label::new(egui::RichText::new("📁").size(28.0)).selectable(false));
        child_ui.add_space(4.0);
        child_ui.add(
            egui::Label::new(egui::RichText::new("Drop a file here to send").strong())
                .selectable(false),
        );
        child_ui.add(
            egui::Label::new(
                egui::RichText::new("or click here to browse your PC")
                    .weak()
                    .small(),
            )
            .selectable(false),
        );

        if response.clicked() {
            if let Some(path) = rfd::FileDialog::new().pick_file() {
                self.reset_session();
                self.selected_file = Some(path);
                if is_server {
                    self.start_server_send(ui.ctx());
                } else {
                    self.screen = Screen::Send;
                }
            }
        }

        ui.add_space(18.0);

        if !self.interrupted.incoming.is_empty() || !self.interrupted.outgoing.is_empty() {
            self.render_interrupted_card(ui);
            ui.add_space(12.0);
        }

        card_frame(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let badge = if is_server {
                    "🔒 Direct P2P • Self-Hosted Signaling"
                } else {
                    "🔒 100% Direct P2P • Zero servers"
                };
                ui.label(
                    egui::RichText::new(badge)
                        .small()
                        .color(SUCCESS),
                );
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Display name:").weak().small());
                let nick_label = if self.cfg.nickname.trim().is_empty() {
                    "Not set"
                } else {
                    self.cfg.nickname.trim()
                };
                ui.label(egui::RichText::new(nick_label).small().strong());
            });
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Downloads folder:").weak().small());
                ui.label(
                    egui::RichText::new(self.cfg.download_dir.display().to_string()).small(),
                );
            });
        });
    }

    fn render_send(&mut self, ui: &mut egui::Ui) {
        ui.heading("Send a file");
        ui.add_space(8.0);

        match &self.phase {
            TransferPhase::Idle
            | TransferPhase::PreparingCode
            | TransferPhase::WaitingPeerCode
            | TransferPhase::WaitingShortCode { .. } => {
                section_label(ui, "FILE TO SEND");
                ui.add_space(4.0);
                card_frame(ui).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        if ui.button("Choose file...").clicked() {
                            if let Some(path) = rfd::FileDialog::new().pick_file() {
                                self.selected_file = Some(path);
                            }
                        }
                        if let Some(path) = &self.selected_file {
                            let name = path
                                .file_name()
                                .and_then(|s| s.to_str())
                                .unwrap_or("file");
                            let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
                            ui.label(
                                egui::RichText::new(format!("{name} ({})", format_bytes(size)))
                                    .strong(),
                            );
                        } else {
                            ui.label(
                                egui::RichText::new("No file selected (you can also drag & drop it here)")
                                    .weak(),
                            );
                        }
                    });
                });

                ui.add_space(14.0);

                if matches!(self.phase, TransferPhase::Idle) {
                    let can_start = self.selected_file.is_some();
                    if self.cfg.connection_mode == ConnectionMode::SelfHosted {
                        if primary_button(ui, can_start, "Generate 6-digit code").clicked() {
                            self.start_server_send(ui.ctx());
                        }
                    } else if primary_button(ui, can_start, "1. Create connection code").clicked() {
                        self.start_generate_offer(ui.ctx());
                    }
                } else if let TransferPhase::WaitingShortCode { code, expires_at } = &self.phase {
                    let code = code.clone();
                    let rem = expires_at
                        .saturating_duration_since(std::time::Instant::now())
                        .as_secs();
                    ui.ctx().request_repaint_after(Duration::from_secs(1));
                    card_frame(ui).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        section_label(ui, "SHARE THIS 6-DIGIT CODE WITH THE RECEIVER");
                        ui.add_space(8.0);
                        ui.vertical_centered(|ui| {
                            ui.label(
                                egui::RichText::new(&code)
                                    .monospace()
                                    .size(30.0)
                                    .strong()
                                    .color(accent_color(ui)),
                            );
                        });
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            if ui.button("📋 Copy code").clicked() {
                                copy_clipboard(&code);
                                self.toast("6-digit code copied to clipboard.");
                            }
                            ui.spinner();
                            ui.label(
                                egui::RichText::new(format!(
                                    "Waiting for receiver • Expires in {}m {:02}s",
                                    rem / 60,
                                    rem % 60
                                ))
                                .small()
                                .weak(),
                            );
                        });
                        ui.add_space(8.0);
                        if ui.button("✕ Cancel").clicked() {
                            self.reset_session();
                        }
                    });
                } else if matches!(self.phase, TransferPhase::PreparingCode) {
                    card_frame(ui).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label("Preparing connection code...");
                        });
                    });
                } else if matches!(self.phase, TransferPhase::WaitingPeerCode) {
                    section_label(ui, "1. SEND THIS CODE TO THE RECEIVER");
                    ui.add_space(4.0);
                    ui.add(
                        egui::TextEdit::multiline(&mut self.offer_code_display.as_str())
                            .desired_rows(3)
                            .desired_width(f32::INFINITY),
                    );
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        if ui.button("📋 Copy code").clicked() {
                            copy_clipboard(&self.offer_code_display);
                            self.toast("Connection code copied to clipboard.");
                        }
                        if ui.button("↻ Regenerate").clicked() {
                            self.start_generate_offer(ui.ctx());
                        }
                    });

                    ui.add_space(14.0);
                    section_label(ui, "2. PASTE THE RESPONSE CODE RECEIVED");
                    ui.add_space(4.0);
                    let resp = ui.add(
                        egui::TextEdit::multiline(&mut self.remote_code_input)
                            .desired_rows(3)
                            .desired_width(f32::INFINITY)
                            .hint_text("DLA1-..."),
                    );
                    let enter_submit = resp.has_focus()
                        && ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.shift);
                    ui.add_space(6.0);
                    if ui.button("📋 Paste from clipboard").clicked() {
                        if let Some(txt) = read_clipboard() {
                            self.remote_code_input = txt.trim().to_string();
                        }
                    }
                    ui.add_space(8.0);
                    let ready = !self.remote_code_input.trim().is_empty()
                        && self.selected_file.is_some();
                    if primary_button(ui, ready, "Connect and send").clicked()
                        || (ready && enter_submit)
                    {
                        self.remote_code_input = self.remote_code_input.trim().to_string();
                        self.start_connect_sender(ui.ctx());
                    }
                }
            }
            TransferPhase::Connecting => {
                card_frame(ui).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(egui::RichText::new("Establishing direct connection...").strong());
                    });
                    ui.add_space(8.0);
                    if ui.button("Cancel").clicked() {
                        self.reset_session();
                    }
                });
            }
            TransferPhase::Transferring { .. } => self.render_transferring(ui),
            TransferPhase::Completed { .. } => self.render_completed(ui),
            TransferPhase::Failed(err) => {
                let msg = err.clone();
                self.render_failed(ui, &msg);
            }
            TransferPhase::WaitingAccept { .. } => {}
        }
    }

    fn render_receive(&mut self, ui: &mut egui::Ui) {
        ui.heading("Receive a file");
        ui.add_space(8.0);

        match &self.phase {
            TransferPhase::Idle => {
                section_label(ui, "1. PASTE THE CONNECTION CODE FROM SENDER");
                ui.add_space(4.0);
                let resp = ui.add(
                    egui::TextEdit::multiline(&mut self.remote_code_input)
                        .desired_rows(3)
                        .desired_width(f32::INFINITY)
                        .hint_text("DLO1-..."),
                );
                let enter_submit = resp.has_focus()
                    && ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.shift);
                ui.add_space(6.0);
                if ui.button("📋 Paste from clipboard").clicked() {
                    if let Some(txt) = read_clipboard() {
                        self.remote_code_input = txt.trim().to_string();
                    }
                }
                ui.add_space(10.0);
                let ready = !self.remote_code_input.trim().is_empty();
                if primary_button(ui, ready, "Generate response code").clicked()
                    || (ready && enter_submit)
                {
                    self.remote_code_input = self.remote_code_input.trim().to_string();
                    self.start_generate_answer(ui.ctx());
                }
            }
            TransferPhase::PreparingCode => {
                card_frame(ui).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Preparing response code...");
                    });
                });
            }
            TransferPhase::WaitingPeerCode => {
                section_label(ui, "2. SEND THIS RESPONSE CODE TO THE SENDER");
                ui.add_space(4.0);
                ui.add(
                    egui::TextEdit::multiline(&mut self.answer_code_display.as_str())
                        .desired_rows(3)
                        .desired_width(f32::INFINITY),
                );
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("📋 Copy response").clicked() {
                        copy_clipboard(&self.answer_code_display);
                        self.toast("Response code copied to clipboard.");
                    }
                    ui.spinner();
                    ui.label("Waiting for sender to connect...");
                });
                ui.add_space(10.0);
                if ui.button("Cancel").clicked() {
                    self.reset_session();
                }
            }
            TransferPhase::Connecting => {
                card_frame(ui).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Establishing direct connection...");
                    });
                });
            }
            TransferPhase::WaitingAccept {
                offer,
                sas_code,
                conn_kind,
                decision_tx,
            } => {
                let offer = offer.clone();
                let sas_code = sas_code.clone();
                let conn_label = conn_kind.label().to_string();
                let decision_tx = decision_tx.clone();

                card_frame(ui).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(egui::RichText::new("Incoming file").strong().size(17.0));
                    ui.add_space(6.0);
                    ui.label(format!("Name: {}", offer.sanitized_name));
                    ui.label(format!("Size: {}", format_bytes(offer.size)));
                    if !offer.peer_nickname.trim().is_empty() {
                        ui.label(format!("From: {}", offer.peer_nickname));
                    }
                    if let Some(offset) = offer.resumable_offset {
                        ui.label(
                            egui::RichText::new(format!(
                                "Auto-resume available from {}",
                                format_bytes(offset)
                            ))
                            .color(accent_color(ui))
                            .strong(),
                        );
                    }
                    ui.add_space(6.0);
                    ui.label(format!("Connection: {conn_label}"));
                    ui.label(
                        egui::RichText::new(format!("Verification code (SAS): {sas_code}"))
                            .strong()
                            .color(SUCCESS),
                    );
                    ui.add_space(12.0);
                    if primary_button(ui, true, "✓ Accept & Save").clicked() {
                        let _ = decision_tx.send(true);
                    }
                    ui.add_space(6.0);
                    if ui
                        .add_sized(
                            egui::vec2(ui.available_width(), 34.0),
                            egui::Button::new("✕ Decline"),
                        )
                        .clicked()
                    {
                        let _ = decision_tx.send(false);
                    }
                });
            }
            TransferPhase::Transferring { .. } => self.render_transferring(ui),
            TransferPhase::Completed { .. } => self.render_completed(ui),
            TransferPhase::Failed(err) => {
                let msg = err.clone();
                self.render_failed(ui, &msg);
            }
            TransferPhase::WaitingShortCode { .. } => {}
        }
    }

    fn render_transferring(&mut self, ui: &mut egui::Ui) {
        let TransferPhase::Transferring {
            file_name,
            peer_nick,
            sas_code,
            conn_kind,
            done,
            total,
            display_speed_mb,
            display_eta_secs,
            baseline_initialized,
            is_sender,
            verifying_done,
            verifying_total,
            ..
        } = &self.phase
        else {
            return;
        };

        let file_name = file_name.clone();
        let peer_nick = peer_nick.clone();
        let sas_code = sas_code.clone();
        let conn_label = conn_kind.label().to_string();
        let done = *done;
        let total = *total;
        let speed_mb = *display_speed_mb;
        let eta_secs = *display_eta_secs;
        let is_verifying = verifying_total.is_some();
        let v_done = verifying_done.unwrap_or(0);
        let v_total = verifying_total.unwrap_or(0);
        let waiting_confirm = !is_verifying && *is_sender && !*baseline_initialized;
        let is_sender = *is_sender;
        let paused = self.control.as_ref().is_some_and(|c| c.is_paused());
        let remote_paused = self.control.as_ref().is_some_and(|c| c.is_remote_paused());
        let any_paused = paused || remote_paused;

        let frac = if is_verifying {
            if v_total > 0 {
                (v_done as f32 / v_total as f32).clamp(0.0, 1.0)
            } else {
                0.0
            }
        } else if total > 0 {
            (done as f32 / total as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };

        card_frame(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            let peer_display = if peer_nick.trim().is_empty() {
                "Anonymous"
            } else {
                peer_nick.trim()
            };
            let dir_label = if is_verifying {
                if is_sender {
                    format!("Verifying  →  {peer_display}")
                } else {
                    format!("Verifying  ←  {peer_display}")
                }
            } else if waiting_confirm {
                format!("Waiting for {peer_display}")
            } else if any_paused {
                if is_sender {
                    format!("Paused  →  {peer_display}")
                } else {
                    format!("Paused  ←  {peer_display}")
                }
            } else if is_sender {
                format!("Sending  →  {peer_display}")
            } else {
                format!("Receiving  ←  {peer_display}")
            };
            let status_color = if any_paused { WARNING } else { accent_color(ui) };

            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        ui.label(egui::RichText::new("●").size(10.0).color(status_color));
                        ui.label(egui::RichText::new(dir_label).strong().size(16.5));
                    });
                    ui.label(egui::RichText::new(&file_name).strong().size(14.0));
                });

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if is_verifying {
                ui.label(
                    egui::RichText::new(format!("Connection: {conn_label}  •  SAS: {sas_code}"))
                        .small()
                        .weak(),
                );
                ui.add_space(10.0);
                ui.add(
                    egui::ProgressBar::new(frac)
                        .desired_height(10.0)
                        .fill(accent_color(ui))
                        .animate(false),
                );
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.label(
                            egui::RichText::new("Verifying existing data before resume...")
                                .strong(),
                        );
                        ui.label(
                            egui::RichText::new(format!(
                                "{} / {}",
                                format_bytes(v_done),
                                format_bytes(v_total)
                            ))
                            .small()
                            .weak(),
                        );
                    });
                    if let Some(ctrl) = &self.control {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.scope(|ui| {
                                let vis = &mut ui.visuals_mut().widgets.hovered;
                                vis.bg_fill = DANGER;
                                vis.weak_bg_fill = DANGER;
                                vis.bg_stroke = egui::Stroke::new(1.0, DANGER);
                                vis.fg_stroke = egui::Stroke::new(1.0, egui::Color32::WHITE);

                                let cancel_btn = egui::Button::new("✕  Cancel")
                                    .corner_radius(8.0)
                                    .min_size(egui::vec2(0.0, 32.0));
                                if ui.add(cancel_btn).clicked() {
                                    ctrl.cancel();
                                }
                            });
                        });
                    }
                });
                return;
            }

            if waiting_confirm {
                        egui::Frame::NONE
                            .fill(egui::Color32::from_rgba_unmultiplied(16, 185, 129, 24))
                            .stroke(egui::Stroke::new(
                                1.0,
                                egui::Color32::from_rgba_unmultiplied(16, 185, 129, 90),
                            ))
                            .corner_radius(8.0)
                            .inner_margin(egui::Margin::symmetric(10, 5))
                            .show(ui, |ui| {
                                ui.label(
                                    egui::RichText::new(format!("SAS: {sas_code}"))
                                        .strong()
                                        .color(SUCCESS),
                                );
                            });
                    } else {
                        ui.label(
                            egui::RichText::new(format!("{:.0}%", frac * 100.0))
                                .size(22.0)
                                .strong()
                                .color(status_color),
                        );
                    }
                });
            });

            ui.add_space(6.0);

            if is_verifying {
                ui.label(
                    egui::RichText::new(format!("Connection: {conn_label}  •  SAS: {sas_code}"))
                        .small()
                        .weak(),
                );
                ui.add_space(10.0);
                ui.add(
                    egui::ProgressBar::new(frac)
                        .desired_height(10.0)
                        .fill(accent_color(ui))
                        .animate(false),
                );
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.label(
                            egui::RichText::new("Verifying existing data before resume...")
                                .strong(),
                        );
                        ui.label(
                            egui::RichText::new(format!(
                                "{} / {}",
                                format_bytes(v_done),
                                format_bytes(v_total)
                            ))
                            .small()
                            .weak(),
                        );
                    });
                    if let Some(ctrl) = &self.control {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.scope(|ui| {
                                let vis = &mut ui.visuals_mut().widgets.hovered;
                                vis.bg_fill = DANGER;
                                vis.weak_bg_fill = DANGER;
                                vis.bg_stroke = egui::Stroke::new(1.0, DANGER);
                                vis.fg_stroke = egui::Stroke::new(1.0, egui::Color32::WHITE);

                                let cancel_btn = egui::Button::new("✕  Cancel")
                                    .corner_radius(8.0)
                                    .min_size(egui::vec2(0.0, 32.0));
                                if ui.add(cancel_btn).clicked() {
                                    ctrl.cancel();
                                }
                            });
                        });
                    }
                });
                return;
            }

            if waiting_confirm {
                ui.label(
                    egui::RichText::new(format!("Connection: {conn_label}"))
                        .small()
                        .weak(),
                );
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Waiting for the receiver to accept...");

                    if let Some(ctrl) = &self.control {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.scope(|ui| {
                                let vis = &mut ui.visuals_mut().widgets.hovered;
                                vis.bg_fill = DANGER;
                                vis.weak_bg_fill = DANGER;
                                vis.bg_stroke = egui::Stroke::new(1.0, DANGER);
                                vis.fg_stroke = egui::Stroke::new(1.0, egui::Color32::WHITE);

                                let cancel_btn = egui::Button::new("✕  Cancel")
                                    .corner_radius(8.0)
                                    .min_size(egui::vec2(0.0, 32.0));
                                if ui.add(cancel_btn).clicked() {
                                    ctrl.cancel();
                                }
                            });
                        });
                    }
                });
                return;
            }

            ui.label(
                egui::RichText::new(format!("Connection: {conn_label}  •  SAS: {sas_code}"))
                    .small()
                    .weak(),
            );
            ui.add_space(10.0);

            ui.add(
                egui::ProgressBar::new(frac)
                    .desired_height(10.0)
                    .fill(status_color)
                    .animate(false),
            );
            ui.add_space(10.0);

            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    if paused {
                        ui.label(egui::RichText::new("Paused").strong().color(WARNING));
                    } else if remote_paused {
                        ui.label(
                            egui::RichText::new(format!(
                                "Paused by {peer_display} (only they can resume)"
                            ))
                            .strong()
                            .color(WARNING),
                        );
                    } else {
                        ui.label(
                            egui::RichText::new(format!(
                                "{:.2} MB/s  •  ETA {}",
                                speed_mb,
                                format_eta(eta_secs)
                            ))
                            .strong(),
                        );
                    }
                    ui.label(
                        egui::RichText::new(format!(
                            "{} / {}",
                            format_bytes(done),
                            format_bytes(total)
                        ))
                        .small()
                        .weak(),
                    );
                });

                if let Some(ctrl) = &self.control {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        // Cancel button on the far right (red hover)
                        ui.scope(|ui| {
                            let vis = &mut ui.visuals_mut().widgets.hovered;
                            vis.bg_fill = DANGER;
                            vis.weak_bg_fill = DANGER;
                            vis.bg_stroke = egui::Stroke::new(1.0, DANGER);
                            vis.fg_stroke = egui::Stroke::new(1.0, egui::Color32::WHITE);

                            let cancel_btn = egui::Button::new("✕  Cancel")
                                .corner_radius(8.0)
                                .min_size(egui::vec2(0.0, 32.0));
                            if ui.add(cancel_btn).clicked() {
                                ctrl.cancel();
                            }
                        });

                        // Pause / Resume button next to Cancel (amber hover)
                        ui.scope(|ui| {
                            let vis = &mut ui.visuals_mut().widgets.hovered;
                            vis.bg_fill = WARNING;
                            vis.weak_bg_fill = WARNING;
                            vis.bg_stroke = egui::Stroke::new(1.0, WARNING);
                            vis.fg_stroke = egui::Stroke::new(1.0, egui::Color32::WHITE);

                            let label = if paused { "▸  Resume" } else { "||  Pause" };
                            let pause_btn = egui::Button::new(label)
                                .corner_radius(8.0)
                                .min_size(egui::vec2(0.0, 32.0));
                            if ui.add_enabled(!remote_paused || paused, pause_btn).clicked() {
                                if paused {
                                    ctrl.resume();
                                } else {
                                    ctrl.pause();
                                }
                            }
                        });
                    });
                }
            });
        });
    }

    fn render_completed(&mut self, ui: &mut egui::Ui) {
        let TransferPhase::Completed { summary, is_sender } = &self.phase else {
            return;
        };
        let summary = summary.clone();
        let is_sender = *is_sender;

        card_frame(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            let title = if is_sender {
                "✓ Transfer sent"
            } else {
                "✓ Received & verified (SHA-256)"
            };
            ui.label(
                egui::RichText::new(title)
                    .strong()
                    .size(17.0)
                    .color(SUCCESS),
            );
            ui.add_space(6.0);
            ui.label(format!(
                "Size: {}  •  Duration: {:.2} s  •  Avg: {:.2} MB/s",
                format_bytes(summary.bytes_transferred),
                summary.duration_secs,
                summary.avg_mb_per_sec
            ));
            if summary.resumed_from > 0 {
                ui.label(format!(
                    "Resumed from: {}",
                    format_bytes(summary.resumed_from)
                ));
            }
            if let Some(path) = &summary.saved_path {
                ui.label(format!("Saved to: {}", path.display()));
            }
            ui.label(
                egui::RichText::new(format!("SHA-256: {}", summary.sha256_hex))
                    .small()
                    .weak(),
            );
            ui.add_space(12.0);
            if let Some(path) = &summary.saved_path {
                if ui.button("📂 Open folder").clicked() {
                    open_folder(path);
                }
                ui.add_space(6.0);
            }
            if primary_button(ui, true, "New transfer").clicked() {
                self.reset_session();
                self.screen = Screen::Home;
            }
        });
    }

    fn render_failed(&mut self, ui: &mut egui::Ui, err: &str) {
        card_frame(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                egui::RichText::new("Transfer failed")
                    .strong()
                    .size(16.0),
            );
            ui.add_space(4.0);
            ui.label(err);
            ui.add_space(12.0);
            if let Some(partial_path) = self.failed_partial_path.clone() {
                let del_btn = egui::Button::new(
                    egui::RichText::new("🗑 Delete partial file").color(DANGER),
                )
                .corner_radius(10.0)
                .min_size(egui::vec2(ui.available_width(), 34.0));
                if ui.add(del_btn).clicked() {
                    self.delete_partial(&partial_path);
                }
                ui.add_space(6.0);
            }
            if primary_button(ui, true, "Go back").clicked() {
                self.reset_session();
                if self.cfg.connection_mode == ConnectionMode::SelfHosted {
                    self.refresh_interrupted();
                    self.screen = Screen::Home;
                }
            }
        });
    }

    fn render_interrupted_card(&mut self, ui: &mut egui::Ui) {
        enum Entry {
            Incoming(crate::storage::manifest::PendingIncoming),
            Outgoing(crate::storage::manifest::InterruptedSend),
        }

        let mut combined: Vec<(u64, Entry)> = Vec::new();
        for item in &self.interrupted.incoming {
            combined.push((item.modified_unix, Entry::Incoming(item.clone())));
        }
        for item in &self.interrupted.outgoing {
            combined.push((item.updated_unix, Entry::Outgoing(item.clone())));
        }
        combined.sort_by(|a, b| b.0.cmp(&a.0));
        combined.truncate(crate::storage::manifest::MAX_INTERRUPTED_ITEMS);

        let mut resume_path: Option<String> = None;
        let mut remove_path: Option<String> = None;
        let mut delete_path: Option<String> = None;

        card_frame(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            section_label(ui, "INTERRUPTED TRANSFERS");
            ui.add_space(6.0);

            for (_, entry) in &combined {
                match entry {
                    Entry::Outgoing(item) => {
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.set_max_width((ui.available_width() - 126.0).max(120.0));
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(format!("📤 {}", item.file_name))
                                            .strong()
                                            .small(),
                                    )
                                    .truncate(),
                                );
                                let sub = if item.sent_bytes > 0 {
                                    format!(
                                        "Outgoing • {} / {}",
                                        format_bytes(item.sent_bytes),
                                        format_bytes(item.total_size)
                                    )
                                } else {
                                    format!("Outgoing • {}", format_bytes(item.total_size))
                                };
                                ui.label(egui::RichText::new(sub).weak().small());
                            });
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui
                                        .button("✕")
                                        .on_hover_text("Remove from list (keeps original file)")
                                        .clicked()
                                    {
                                        remove_path = Some(item.file_path.clone());
                                    }
                                    if ui.button("▶ Resume").clicked() {
                                        resume_path = Some(item.file_path.clone());
                                    }
                                },
                            );
                        });
                    }
                    Entry::Incoming(item) => {
                        let pct = if item.total_size > 0 {
                            ((item.downloaded_bytes as f64 / item.total_size as f64) * 100.0).round()
                                as u64
                        } else {
                            0
                        };
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.set_max_width((ui.available_width() - 92.0).max(120.0));
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(format!("📥 {}", item.sanitized_name))
                                            .strong()
                                            .small(),
                                    )
                                    .truncate(),
                                );
                                ui.label(
                                    egui::RichText::new(format!(
                                        "Partial • {} / {} ({pct}%)",
                                        format_bytes(item.downloaded_bytes),
                                        format_bytes(item.total_size)
                                    ))
                                    .weak()
                                    .small(),
                                );
                            });
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui
                                        .button(egui::RichText::new("🗑 Delete").color(DANGER))
                                        .on_hover_text("Delete partial file and free disk space")
                                        .clicked()
                                    {
                                        delete_path = Some(item.final_path.clone());
                                    }
                                },
                            );
                        });
                    }
                }
                ui.add_space(4.0);
            }
        });

        if let Some(p) = resume_path {
            self.resume_interrupted_send(ui.ctx(), &p);
        }
        if let Some(p) = remove_path {
            self.remove_interrupted_send(&p);
        }
        if let Some(p) = delete_path {
            self.delete_partial(&p);
        }
    }

    fn render_settings(&mut self, ui: &mut egui::Ui) {
        ui.heading("Settings");
        ui.add_space(10.0);

        let mut changed = false;

        section_label(ui, "LOCAL NICKNAME (OPTIONAL)");
        ui.add_space(4.0);
        card_frame(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            if ui
                .add_sized(
                    egui::vec2(ui.available_width(), 32.0),
                    egui::TextEdit::singleline(&mut self.cfg.nickname)
                        .align(egui::Align2::LEFT_CENTER)
                        .hint_text("e.g. Alex"),
                )
                .changed()
            {
                changed = true;
            }
        });

        ui.add_space(12.0);
        section_label(ui, "DEFAULT DOWNLOADS FOLDER");
        ui.add_space(4.0);
        card_frame(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                egui::RichText::new(self.cfg.download_dir.display().to_string()).small(),
            );
            ui.add_space(6.0);
            if ui
                .add_sized(
                    egui::vec2(ui.available_width(), 32.0),
                    egui::Button::new("Change folder..."),
                )
                .clicked()
            {
                if let Some(dir) = rfd::FileDialog::new()
                    .set_directory(&self.cfg.download_dir)
                    .pick_folder()
                {
                    self.cfg.download_dir = dir;
                    self.refresh_interrupted();
                    changed = true;
                }
            }
        });

        ui.add_space(12.0);
        section_label(ui, "THEME");
        ui.add_space(4.0);
        let theme_opts = [
            ("System", None),
            ("Light", Some(false)),
            ("Dark", Some(true)),
        ];
        if sliding_pill_selector(ui, "pearlink_theme_slider", &theme_opts, &mut self.cfg.dark_mode) {
            apply_theme(ui.ctx(), self.cfg.dark_mode);
            changed = true;
        }

        ui.add_space(12.0);
        section_label(ui, "CONNECTION MODE");
        ui.add_space(4.0);
        let conn_opts = [
            ("Direct 2-Code", ConnectionMode::Manual),
            ("Self-Hosted Server", ConnectionMode::SelfHosted),
        ];
        if sliding_pill_selector(
            ui,
            "pearlink_conn_mode_slider",
            &conn_opts,
            &mut self.cfg.connection_mode,
        ) {
            changed = true;
        }
        if self.cfg.connection_mode == ConnectionMode::SelfHosted {
            ui.add_space(6.0);
        }
        if self.cfg.connection_mode == ConnectionMode::SelfHosted {
            card_frame(ui).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(egui::RichText::new("Server URL:").small().weak());
                if ui
                    .add_sized(
                        egui::vec2(ui.available_width(), 30.0),
                        egui::TextEdit::singleline(&mut self.cfg.server_url)
                            .align(egui::Align2::LEFT_CENTER)
                            .hint_text("https://pearlink.example.com or ws://192.168.1.10:8787"),
                    )
                    .changed()
                {
                    self.server_test_state = ServerTestState::Idle;
                    changed = true;
                }

                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new("Access Token (optional):")
                        .small()
                        .weak(),
                );
                if ui
                    .add_sized(
                        egui::vec2(ui.available_width(), 30.0),
                        egui::TextEdit::singleline(&mut self.cfg.server_token)
                            .password(true)
                            .align(egui::Align2::LEFT_CENTER)
                            .hint_text("Pre-shared server token"),
                    )
                    .changed()
                {
                    self.server_test_state = ServerTestState::Idle;
                    changed = true;
                }

                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let testing = matches!(self.server_test_state, ServerTestState::Testing);
                    if ui
                        .add_enabled(!testing, egui::Button::new("Test connection"))
                        .clicked()
                    {
                        self.start_server_test(ui.ctx());
                    }
                    match &self.server_test_state {
                        ServerTestState::Idle => {}
                        ServerTestState::Testing => {
                            ui.spinner();
                            ui.label(egui::RichText::new("Testing...").small().weak());
                        }
                        ServerTestState::Ok(msg) => {
                            ui.label(egui::RichText::new(format!("✓ {msg}")).small().color(SUCCESS));
                        }
                        ServerTestState::Err(err) => {
                            ui.label(egui::RichText::new(err).small().color(DANGER));
                        }
                    }
                });

                ui.add_space(8.0);
                if toggle_switch_row(
                    ui,
                    "pearlink_auto_accept_switch",
                    "Auto-accept incoming files in Server mode",
                    Some("Starts saving immediately after 6-digit pairing without confirmation prompt."),
                    &mut self.cfg.auto_accept,
                ) {
                    changed = true;
                }
            });
        }

        ui.add_space(12.0);
        section_label(ui, "NETWORK & DIAGNOSTICS");
        ui.add_space(4.0);
        card_frame(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            if toggle_switch_row(
                ui,
                "pearlink_stun_switch",
                "Enable public STUN for direct Internet connections",
                None,
                &mut self.cfg.stun_enabled,
            ) {
                changed = true;
            }
            ui.add_space(8.0);
            ui.label(
                egui::RichText::new("STUN servers (comma-separated):")
                    .small()
                    .weak(),
            );
            if ui
                .add_sized(
                    egui::vec2(ui.available_width(), 30.0),
                    egui::TextEdit::singleline(&mut self.stun_servers_text)
                        .align(egui::Align2::LEFT_CENTER)
                        .hint_text("stun.l.google.com:19302, stun.cloudflare.com:3478"),
                )
                .lost_focus()
            {
                let parsed: Vec<String> = self
                    .stun_servers_text
                    .split(',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect();
                if !parsed.is_empty() {
                    self.cfg.stun_servers = parsed;
                    changed = true;
                }
            }

            ui.add_space(10.0);
            if toggle_switch_row(
                ui,
                "pearlink_transfer_logs_switch",
                "Save per-transfer diagnostic log",
                Some(
                    "Writes a redacted session log file at the end of every transfer. Off by default; no IPs, ports, or pairing codes are ever included.",
                ),
                &mut self.cfg.transfer_logs_enabled,
            ) {
                changed = true;
            }
            ui.add_space(6.0);
            ui.label(egui::RichText::new("Log folder:").small().weak());
            if ui
                .add_sized(
                    egui::vec2(ui.available_width(), 30.0),
                    egui::TextEdit::singleline(&mut self.log_dir_text)
                        .align(egui::Align2::LEFT_CENTER)
                        .hint_text("Path to folder where transfer logs are saved"),
                )
                .changed()
            {
                let trimmed = self.log_dir_text.trim();
                if !trimmed.is_empty() {
                    self.cfg.log_dir = std::path::PathBuf::from(trimmed);
                    changed = true;
                }
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.button("Browse...").clicked() {
                    if let Some(dir) = rfd::FileDialog::new()
                        .set_directory(&self.cfg.log_dir)
                        .pick_folder()
                    {
                        self.log_dir_text = dir.display().to_string();
                        self.cfg.log_dir = dir;
                        changed = true;
                    }
                }
                if ui.button("📂 Open folder").clicked() {
                    open_dir(&self.cfg.log_dir);
                }
            });

            ui.add_space(10.0);
            ui.separator();
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(format!("App data: {}", self.data_dir.display()))
                        .small()
                        .weak(),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let export_btn = egui::Button::new("📄  Export diagnostics")
                        .fill(ui.visuals().extreme_bg_color)
                        .corner_radius(8.0)
                        .min_size(egui::vec2(0.0, 30.0));
                    if ui.add(export_btn).clicked() {
                        if let Some(path) = rfd::FileDialog::new()
                            .set_file_name("pearlink-diagnostics.txt")
                            .save_file()
                        {
                            let content = self.diag.export_text();
                            if std::fs::write(&path, content).is_ok() {
                                self.toast("Diagnostics log saved.");
                            }
                        }
                    }
                });
            });
        });

        ui.add_space(12.0);
        section_label(ui, "ABOUT & UPDATES");
        ui.add_space(4.0);
        card_frame(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.label(
                        egui::RichText::new(format!("PearLink v{}", env!("CARGO_PKG_VERSION")))
                            .strong(),
                    );
                    ui.label(
                        egui::RichText::new("Direct P2P • MIT / Apache-2.0 • by Ritolino")
                            .small()
                            .weak(),
                    );
                });

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let checking = matches!(self.update_state, UpdateCheckState::Checking);
                    let check_btn = egui::Button::new("Check for updates")
                        .corner_radius(8.0)
                        .min_size(egui::vec2(0.0, 32.0));
                    if ui.add_enabled(!checking, check_btn).clicked() {
                        self.start_update_check(ui.ctx());
                    }

                    let gh_btn = egui::Button::new("GitHub")
                        .fill(ui.visuals().extreme_bg_color)
                        .corner_radius(8.0)
                        .min_size(egui::vec2(0.0, 32.0));
                    if ui.add(gh_btn).clicked() {
                        open_url(GITHUB_REPO_URL);
                    }
                });
            });
            match &self.update_state {
                UpdateCheckState::Idle => {}
                UpdateCheckState::Checking => {
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Checking GitHub for updates...");
                    });
                }
                UpdateCheckState::UpToDate(v) => {
                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new(format!("✓ Up to date ({v})"))
                            .small()
                            .color(SUCCESS),
                    );
                }
                UpdateCheckState::Available { version, url } => {
                    ui.add_space(6.0);
                    let url = url.clone();
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(format!("Update available: {version}"))
                                .small()
                                .strong()
                                .color(accent_color(ui)),
                        );
                        if ui.button("Open release page").clicked() {
                            open_url(&url);
                        }
                    });
                }
                UpdateCheckState::Message(msg) => {
                    ui.add_space(6.0);
                    ui.label(egui::RichText::new(msg).small().weak());
                }
            }
        });

        if changed {
            self.save_cfg();
        }
    }
}

fn draw_dashed_rounded_rect(
    painter: &egui::Painter,
    rect: egui::Rect,
    radius: f32,
    color: egui::Color32,
) {
    let stroke = egui::Stroke::new(1.5, color);
    let dash = 7.0;
    let gap = 5.0;
    let left = rect.left() + radius;
    let right = rect.right() - radius;
    let top = rect.top() + radius;
    let bottom = rect.bottom() - radius;

    let mut x = left;
    while x < right {
        let x2 = (x + dash).min(right);
        painter.line_segment([egui::pos2(x, rect.top()), egui::pos2(x2, rect.top())], stroke);
        painter.line_segment(
            [egui::pos2(x, rect.bottom()), egui::pos2(x2, rect.bottom())],
            stroke,
        );
        x += dash + gap;
    }

    let mut y = top;
    while y < bottom {
        let y2 = (y + dash).min(bottom);
        painter.line_segment([egui::pos2(rect.left(), y), egui::pos2(rect.left(), y2)], stroke);
        painter.line_segment(
            [egui::pos2(rect.right(), y), egui::pos2(rect.right(), y2)],
            stroke,
        );
        y += dash + gap;
    }

    let corners = [
        (egui::pos2(left, top), std::f32::consts::PI, std::f32::consts::FRAC_PI_2 * 3.0),
        (egui::pos2(right, top), std::f32::consts::FRAC_PI_2 * 3.0, std::f32::consts::TAU),
        (egui::pos2(right, bottom), 0.0, std::f32::consts::FRAC_PI_2),
        (egui::pos2(left, bottom), std::f32::consts::FRAC_PI_2, std::f32::consts::PI),
    ];
    for (center, a0, a1) in corners {
        let pts: Vec<egui::Pos2> = (0..=8)
            .map(|i| {
                let a = a0 + (a1 - a0) * (i as f32 / 8.0);
                egui::pos2(center.x + radius * a.cos(), center.y + radius * a.sin())
            })
            .collect();
        painter.add(egui::Shape::line(pts, stroke));
    }
}

fn format_bytes(b: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let bf = b as f64;
    if bf >= GB {
        format!("{:.2} GB", bf / GB)
    } else if bf >= MB {
        format!("{:.2} MB", bf / MB)
    } else if bf >= KB {
        format!("{:.1} KB", bf / KB)
    } else {
        format!("{b} B")
    }
}

fn format_eta(secs: f64) -> String {
    if secs <= 0.5 {
        return "< 1s".to_string();
    }
    let s = secs.round() as u64;
    let m = s / 60;
    let h = m / 60;
    if h > 0 {
        format!("{}h {:02}m", h, m % 60)
    } else if m > 0 {
        format!("{}m {:02}s", m, s % 60)
    } else {
        format!("{s}s")
    }
}

fn open_folder(file_path: &Path) {
    let dir = file_path.parent().unwrap_or(file_path);
    #[cfg(target_os = "windows")]
    {
        let _ = std::process::Command::new("explorer").arg(dir).spawn();
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = dir;
    }
}

fn open_dir(dir: &Path) {
    let _ = std::fs::create_dir_all(dir);
    #[cfg(target_os = "windows")]
    {
        let _ = std::process::Command::new("explorer").arg(dir).spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(dir).spawn();
    }
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        let _ = std::process::Command::new("xdg-open").arg(dir).spawn();
    }
}

fn open_url(url: &str) {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return;
    }
    #[cfg(target_os = "windows")]
    {
        let _ = std::process::Command::new("rundll32")
            .args(["url.dll,FileProtocolHandler", url])
            .spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(url).spawn();
    }
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        let _ = std::process::Command::new("xdg-open").arg(url).spawn();
    }
}

fn sliding_pill_selector<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    id_salt: &str,
    options: &[(&str, T)],
    current: &mut T,
) -> bool {
    let mut changed = false;
    let target_idx = options
        .iter()
        .position(|(_, v)| *v == *current)
        .unwrap_or(0);
    let anim_idx = ui.ctx().animate_value_with_time(
        ui.make_persistent_id(id_salt),
        target_idx as f32,
        0.18,
    );

    let accent = accent_color(ui);
    egui::Frame::NONE
        .fill(ui.visuals().extreme_bg_color)
        .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
        .corner_radius(10.0)
        .inner_margin(egui::Margin::same(4))
        .show(ui, |ui| {
            let total_w = ui.available_width();
            let height = 32.0;
            let (track_rect, _) = ui.allocate_exact_size(
                egui::vec2(total_w, height),
                egui::Sense::hover(),
            );
            let col_w = total_w / (options.len().max(1) as f32);
            let pill_rect = egui::Rect::from_min_size(
                egui::pos2(track_rect.left() + anim_idx * col_w, track_rect.top()),
                egui::vec2(col_w, height),
            );
            ui.painter().rect_filled(pill_rect, 7.0, accent);

            for (idx, (label, val)) in options.iter().enumerate() {
                let cell_rect = egui::Rect::from_min_size(
                    egui::pos2(track_rect.left() + idx as f32 * col_w, track_rect.top()),
                    egui::vec2(col_w, height),
                );
                let resp = ui.interact(
                    cell_rect,
                    ui.scope_id().with((id_salt, idx)),
                    egui::Sense::click(),
                );
                let active = *current == *val;
                let text_color = if active {
                    egui::Color32::from_rgb(245, 248, 255)
                } else if resp.hovered() {
                    ui.visuals().strong_text_color()
                } else {
                    ui.visuals().text_color()
                };
                ui.painter().text(
                    cell_rect.center(),
                    egui::Align2::CENTER_CENTER,
                    *label,
                    egui::FontId::proportional(14.0),
                    text_color,
                );
                if resp.clicked() && *current != *val {
                    *current = *val;
                    changed = true;
                }
            }
        });

    changed
}

fn toggle_switch(ui: &mut egui::Ui, id_salt: &str, on: &mut bool) -> bool {
    let desired_size = egui::vec2(42.0, 22.0);
    let (rect, mut response) = ui.allocate_exact_size(desired_size, egui::Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::Switch, ui.is_enabled(), *on, "")
    });

    if ui.is_rect_visible(rect) {
        let how_on = ui
            .ctx()
            .animate_bool_responsive(ui.make_persistent_id(id_salt), *on);
        let radius = 0.5 * rect.height();
        let track_off = ui.visuals().extreme_bg_color;
        let track_on = accent_color(ui);
        let bg = egui::Color32::from_rgb(
            egui::lerp((track_off.r() as f32)..=(track_on.r() as f32), how_on) as u8,
            egui::lerp((track_off.g() as f32)..=(track_on.g() as f32), how_on) as u8,
            egui::lerp((track_off.b() as f32)..=(track_on.b() as f32), how_on) as u8,
        );
        ui.painter().rect_filled(rect, radius, bg);
        if !*on {
            ui.painter().rect_stroke(
                rect,
                radius,
                ui.visuals().widgets.noninteractive.bg_stroke,
                egui::StrokeKind::Inside,
            );
        }
        let circle_x = egui::lerp(
            (rect.left() + radius)..=(rect.right() - radius),
            how_on,
        );
        let center = egui::pos2(circle_x, rect.center().y);
        ui.painter().circle_filled(
            center,
            0.72 * radius,
            egui::Color32::from_rgb(245, 248, 255),
        );
    }

    response.changed()
}

fn toggle_switch_row(
    ui: &mut egui::Ui,
    id_salt: &str,
    label: &str,
    subtitle: Option<&str>,
    on: &mut bool,
) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.set_max_width((ui.available_width() - 56.0).max(120.0));
            ui.label(label);
            if let Some(sub) = subtitle {
                ui.label(egui::RichText::new(sub).small().weak());
            }
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if toggle_switch(ui, id_salt, on) {
                changed = true;
            }
        });
    });
    changed
}
