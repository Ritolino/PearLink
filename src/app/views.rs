use super::updater::{UpdateCheckState, GITHUB_REPO_URL};
use super::{apply_theme, copy_clipboard, read_clipboard, PearLinkApp, Screen, TransferPhase};
use eframe::egui;
use std::path::Path;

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
        ui.horizontal(|ui| {
            ui.image((self.logo_tex.id(), egui::vec2(38.0, 38.0)));
            ui.add_space(6.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.heading(egui::RichText::new("PearLink").strong());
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
                        let busy = matches!(
                            self.phase,
                            TransferPhase::Transferring { .. } | TransferPhase::Connecting
                        );
                        if !busy {
                            self.reset_session();
                        }
                        self.screen = Screen::Home;
                    }
                }
            });
        });
        ui.add_space(4.0);
        ui.separator();
    }

    fn render_home(&mut self, ui: &mut egui::Ui) {
        ui.add_space(6.0);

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
            self.reset_session();
            self.screen = Screen::Send;
        }

        ui.add_space(10.0);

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
                self.screen = Screen::Send;
            }
        }

        ui.add_space(18.0);

        card_frame(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("🔒 100% Direct P2P • Zero servers")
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
            TransferPhase::Idle | TransferPhase::PreparingCode | TransferPhase::WaitingPeerCode => {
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
                    if primary_button(ui, can_start, "1. Create connection code").clicked() {
                        self.start_generate_offer(ui.ctx());
                    }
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
        let waiting_confirm = *is_sender && !*baseline_initialized;
        let is_sender = *is_sender;
        let paused = self.control.as_ref().is_some_and(|c| c.is_paused());

        let frac = if total > 0 {
            (done as f32 / total as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };

        card_frame(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            let dir_label = if waiting_confirm {
                "Waiting for receiver confirmation"
            } else if paused {
                "Paused"
            } else if is_sender {
                "Sending"
            } else {
                "Receiving"
            };
            ui.label(egui::RichText::new(dir_label).strong().size(17.0));
            ui.add_space(4.0);
            ui.label(egui::RichText::new(&file_name).strong());
            if !peer_nick.trim().is_empty() {
                ui.label(format!("Peer: {peer_nick}"));
            }

            if waiting_confirm {
                ui.label(
                    egui::RichText::new(format!("Connection: {conn_label}"))
                        .small()
                        .weak(),
                );
                ui.label(
                    egui::RichText::new(format!("Verification code (SAS): {sas_code}"))
                        .strong()
                        .color(SUCCESS),
                );
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Waiting for the receiver to accept the transfer...");
                });
                ui.add_space(12.0);
                if let Some(ctrl) = &self.control {
                    ui.scope(|ui| {
                        let vis = &mut ui.visuals_mut().widgets.hovered;
                        vis.bg_fill = DANGER;
                        vis.weak_bg_fill = DANGER;
                        vis.bg_stroke = egui::Stroke::new(1.0, DANGER);
                        vis.fg_stroke = egui::Stroke::new(1.0, egui::Color32::WHITE);

                        if ui.button("✕  Cancel").clicked() {
                            ctrl.cancel();
                        }
                    });
                }
                return;
            }

            ui.label(
                egui::RichText::new(format!("Connection: {conn_label}  •  SAS: {sas_code}"))
                    .small()
                    .weak(),
            );
            ui.add_space(10.0);

            ui.horizontal(|ui| {
                ui.add_sized(
                    egui::vec2(44.0, 18.0),
                    egui::Label::new(
                        egui::RichText::new(format!("{:.0}%", frac * 100.0)).strong(),
                    )
                    .selectable(false),
                );
                ui.add(
                    egui::ProgressBar::new(frac)
                        .desired_height(10.0)
                        .fill(accent_color(ui))
                        .animate(false),
                );
            });
            ui.add_space(6.0);
            if paused {
                ui.label(format!(
                    "{} / {}  •  Paused",
                    format_bytes(done),
                    format_bytes(total)
                ));
            } else {
                ui.label(format!(
                    "{} / {}  •  {:.2} MB/s  •  ETA {}",
                    format_bytes(done),
                    format_bytes(total),
                    speed_mb,
                    format_eta(eta_secs)
                ));
            }
            ui.add_space(12.0);

            if let Some(ctrl) = &self.control {
                ui.horizontal(|ui| {
                    // Pause / Resume button with yellow/amber hover & clean monochrome icon
                    ui.scope(|ui| {
                        let vis = &mut ui.visuals_mut().widgets.hovered;
                        vis.bg_fill = WARNING;
                        vis.weak_bg_fill = WARNING;
                        vis.bg_stroke = egui::Stroke::new(1.0, WARNING);
                        vis.fg_stroke = egui::Stroke::new(1.0, egui::Color32::WHITE);

                        if paused {
                            if ui.button("▸  Resume").clicked() {
                                ctrl.resume();
                            }
                        } else if ui.button("||  Pause").clicked() {
                            ctrl.pause();
                        }
                    });

                    // Cancel button with red hover
                    ui.scope(|ui| {
                        let vis = &mut ui.visuals_mut().widgets.hovered;
                        vis.bg_fill = DANGER;
                        vis.weak_bg_fill = DANGER;
                        vis.bg_stroke = egui::Stroke::new(1.0, DANGER);
                        vis.fg_stroke = egui::Stroke::new(1.0, egui::Color32::WHITE);

                        if ui.button("✕  Cancel").clicked() {
                            ctrl.cancel();
                        }
                    });
                });
            }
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
            if primary_button(ui, true, "Go back").clicked() {
                self.reset_session();
            }
        });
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
                    changed = true;
                }
            }
        });

        ui.add_space(12.0);
        section_label(ui, "THEME");
        ui.add_space(4.0);
        let opts = [
            ("System", None),
            ("Light", Some(false)),
            ("Dark", Some(true)),
        ];
        let target_idx = opts
            .iter()
            .position(|(_, v)| *v == self.cfg.dark_mode)
            .unwrap_or(0);
        let anim_idx = ui.ctx().animate_value_with_time(
            ui.make_persistent_id("pearlink_theme_slider"),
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
                let col_w = total_w / 3.0;
                let pill_rect = egui::Rect::from_min_size(
                    egui::pos2(track_rect.left() + anim_idx * col_w, track_rect.top()),
                    egui::vec2(col_w, height),
                );
                ui.painter().rect_filled(pill_rect, 7.0, accent);

                for (idx, (label, val)) in opts.iter().enumerate() {
                    let cell_rect = egui::Rect::from_min_size(
                        egui::pos2(track_rect.left() + idx as f32 * col_w, track_rect.top()),
                        egui::vec2(col_w, height),
                    );
                    let resp = ui.interact(
                        cell_rect,
                        ui.scope_id().with(("theme_opt", idx)),
                        egui::Sense::click(),
                    );
                    let active = self.cfg.dark_mode == *val;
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
                    if resp.clicked() {
                        self.cfg.dark_mode = *val;
                        apply_theme(ui.ctx(), self.cfg.dark_mode);
                        changed = true;
                    }
                }
            });

        ui.add_space(12.0);
        section_label(ui, "NETWORK & DIAGNOSTICS");
        ui.add_space(4.0);
        card_frame(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            if ui
                .checkbox(
                    &mut self.cfg.stun_enabled,
                    "Enable public STUN for direct Internet connections",
                )
                .changed()
            {
                changed = true;
            }
            ui.label(
                egui::RichText::new("STUN servers (comma-separated):")
                    .small()
                    .weak(),
            );
            if ui
                .text_edit_singleline(&mut self.stun_servers_text)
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

            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button("Export redacted diagnostics log").clicked() {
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
            ui.label(
                egui::RichText::new(format!("App data: {}", self.data_dir.display()))
                    .small()
                    .weak(),
            );
        });

        ui.add_space(12.0);
        section_label(ui, "ABOUT & UPDATES");
        ui.add_space(4.0);
        card_frame(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                if ui.button("GitHub Repository").clicked() {
                    ui.ctx()
                        .open_url(egui::OpenUrl::new_tab(GITHUB_REPO_URL));
                }
                let checking = matches!(self.update_state, UpdateCheckState::Checking);
                if ui
                    .add_enabled(!checking, egui::Button::new("Check for updates"))
                    .clicked()
                {
                    self.start_update_check(ui.ctx());
                }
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
                            ui.ctx().open_url(egui::OpenUrl::new_tab(url));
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
