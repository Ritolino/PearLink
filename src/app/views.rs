use super::{apply_theme, copy_clipboard, read_clipboard, DropLinkApp, Screen, TransferPhase};
use eframe::egui;
use std::path::Path;

const ACCENT: egui::Color32 = egui::Color32::from_rgb(10, 92, 232);
fn accent_soft() -> egui::Color32 {
    egui::Color32::from_rgba_unmultiplied(10, 92, 232, 34)
}
const SUCCESS: egui::Color32 = egui::Color32::from_rgb(52, 199, 89);

fn section_label(ui: &mut egui::Ui, text: &str) {
    ui.label(
        egui::RichText::new(text)
            .small()
            .strong()
            .color(ui.visuals().weak_text_color()),
    );
}

fn primary_button(ui: &mut egui::Ui, enabled: bool, label: &str) -> egui::Response {
    let btn = egui::Button::new(
        egui::RichText::new(label)
            .size(14.5)
            .strong()
            .color(egui::Color32::WHITE),
    )
    .fill(if enabled {
        ACCENT
    } else {
        egui::Color32::from_rgb(65, 68, 92)
    })
    .stroke(egui::Stroke::NONE)
    .corner_radius(10.0)
    .min_size(egui::vec2(ui.available_width(), 42.0));
    ui.add_enabled(enabled, btn)
}

fn card_frame(ui: &egui::Ui) -> egui::Frame {
    egui::Frame::group(ui.style())
        .fill(ui.visuals().widgets.noninteractive.bg_fill)
        .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
        .corner_radius(12.0)
        .inner_margin(egui::Margin::same(14))
}

impl DropLinkApp {
    pub(super) fn render_root(&mut self, ui: &mut egui::Ui) {
        self.render_header(ui);
        ui.add_space(10.0);

        match self.screen {
            Screen::Home => self.render_home(ui),
            Screen::Send => self.render_send(ui),
            Screen::Receive => self.render_receive(ui),
            Screen::Settings => self.render_settings(ui),
        }

        if let Some((msg, _)) = &self.status_toast {
            ui.add_space(12.0);
            egui::Frame::NONE
                .fill(accent_soft())
                .stroke(egui::Stroke::new(1.0, ACCENT))
                .corner_radius(10.0)
                .inner_margin(egui::Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(egui::RichText::new(msg).small().strong());
                });
        }
    }

    fn render_header(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if self.screen != Screen::Home {
                let back = egui::Button::new("← Home")
                    .corner_radius(8.0)
                    .min_size(egui::vec2(0.0, 30.0));
                if ui.add(back).clicked() {
                    let busy = matches!(
                        self.phase,
                        TransferPhase::Transferring { .. } | TransferPhase::Connecting
                    );
                    if !busy {
                        self.reset_session();
                    }
                    self.screen = Screen::Home;
                }
                ui.add_space(6.0);
            }

            draw_droplink_badge(ui, 34.0);
            ui.add_space(4.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.heading(egui::RichText::new("DropLink").strong());
                ui.label(
                    egui::RichText::new(format!(
                        "Versione {} • P2P diretto",
                        env!("CARGO_PKG_VERSION")
                    ))
                    .weak()
                    .small(),
                );
            });

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let settings_active = self.screen == Screen::Settings;
                let pill = egui::Button::new(
                    egui::RichText::new("⚙ Impostazioni").color(if settings_active {
                        egui::Color32::WHITE
                    } else {
                        ui.visuals().text_color()
                    }),
                )
                .fill(if settings_active {
                    ACCENT
                } else {
                    ui.visuals().widgets.inactive.bg_fill
                })
                .corner_radius(8.0)
                .min_size(egui::vec2(0.0, 32.0));

                if ui.add(pill).clicked() {
                    self.screen = if settings_active {
                        Screen::Home
                    } else {
                        Screen::Settings
                    };
                }
            });
        });
        ui.add_space(4.0);
        ui.separator();
    }

    fn render_home(&mut self, ui: &mut egui::Ui) {
        ui.add_space(6.0);

        // Primary action: Invia un file (Indigo accent card)
        let send_btn = egui::Button::new(
            egui::RichText::new("📤   Invia un file\n")
                .size(16.5)
                .strong()
                .color(egui::Color32::WHITE),
        )
        .fill(ACCENT)
        .stroke(egui::Stroke::NONE)
        .corner_radius(12.0)
        .min_size(egui::vec2(ui.available_width(), 64.0));

        if ui.add(send_btn).clicked() {
            self.reset_session();
            self.screen = Screen::Send;
        }

        ui.add_space(10.0);

        // Secondary action: Ricevi un file (Elevated squircle card)
        let recv_btn = egui::Button::new(
            egui::RichText::new("📥   Ricevi un file").size(16.5).strong(),
        )
        .corner_radius(12.0)
        .min_size(egui::vec2(ui.available_width(), 64.0));

        if ui.add(recv_btn).clicked() {
            self.reset_session();
            self.screen = Screen::Receive;
        }

        ui.add_space(18.0);

        // Dashed Drop Zone (Whisper Studio style)
        let drop_height = 148.0;
        let (rect, response) = ui.allocate_exact_size(
            egui::vec2(ui.available_width(), drop_height),
            egui::Sense::click(),
        );
        let is_hovering_file = ui.ctx().input(|i| !i.raw.hovered_files.is_empty());
        let border_color = if is_hovering_file || response.hovered() {
            ACCENT
        } else {
            ui.visuals().widgets.noninteractive.bg_stroke.color
        };
        let fill_color = if is_hovering_file {
            accent_soft()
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
        child_ui.label(egui::RichText::new("📁").size(28.0));
        child_ui.add_space(4.0);
        child_ui.label(egui::RichText::new("Trascina qui un file per inviarlo").strong());
        child_ui.label(
            egui::RichText::new("oppure clicca qui per sceglierlo dal PC")
                .weak()
                .small(),
        );

        if response.clicked() {
            if let Some(path) = rfd::FileDialog::new().pick_file() {
                self.reset_session();
                self.selected_file = Some(path);
                self.screen = Screen::Send;
            }
        }

        ui.add_space(18.0);

        // Clean bottom info card
        card_frame(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("🔒 Trasferimento 100% diretto • Zero server")
                        .small()
                        .color(SUCCESS),
                );
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Nome visibile:").weak().small());
                let nick_label = if self.cfg.nickname.trim().is_empty() {
                    "Non impostato"
                } else {
                    self.cfg.nickname.trim()
                };
                ui.label(egui::RichText::new(nick_label).small().strong());
            });
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Cartella salvataggio:").weak().small());
                ui.label(
                    egui::RichText::new(self.cfg.download_dir.display().to_string()).small(),
                );
            });
        });
    }

    fn render_send(&mut self, ui: &mut egui::Ui) {
        ui.heading("Invia un file");
        ui.add_space(8.0);

        match &self.phase {
            TransferPhase::Idle | TransferPhase::PreparingCode | TransferPhase::WaitingPeerCode => {
                section_label(ui, "FILE DA INVIARE");
                ui.add_space(4.0);
                card_frame(ui).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        if ui.button("Scegli file...").clicked() {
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
                                egui::RichText::new("Nessun file selezionato (puoi trascinarlo qui)")
                                    .weak(),
                            );
                        }
                    });
                });

                ui.add_space(14.0);

                if matches!(self.phase, TransferPhase::Idle) {
                    let can_start = self.selected_file.is_some();
                    if primary_button(ui, can_start, "1. Crea codice di connessione").clicked() {
                        self.start_generate_offer(ui.ctx());
                    }
                } else if matches!(self.phase, TransferPhase::PreparingCode) {
                    card_frame(ui).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label("Preparazione codice di connessione...");
                        });
                    });
                } else if matches!(self.phase, TransferPhase::WaitingPeerCode) {
                    section_label(ui, "1. MANDA QUESTO CODICE AL DESTINATARIO");
                    ui.add_space(4.0);
                    ui.add(
                        egui::TextEdit::multiline(&mut self.offer_code_display.as_str())
                            .desired_rows(3)
                            .desired_width(f32::INFINITY),
                    );
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        if ui.button("📋 Copia codice").clicked() {
                            copy_clipboard(&self.offer_code_display);
                            self.toast("Codice copiato negli appunti.");
                        }
                        if ui.button("↻ Rigenera").clicked() {
                            self.start_generate_offer(ui.ctx());
                        }
                    });

                    ui.add_space(14.0);
                    section_label(ui, "2. INCOLLA IL CODICE DI RISPOSTA RICEVUTO");
                    ui.add_space(4.0);
                    ui.add(
                        egui::TextEdit::multiline(&mut self.remote_code_input)
                            .desired_rows(3)
                            .desired_width(f32::INFINITY)
                            .hint_text("DLA1-..."),
                    );
                    ui.add_space(6.0);
                    if ui.button("📋 Incolla dagli appunti").clicked() {
                        if let Some(txt) = read_clipboard() {
                            self.remote_code_input = txt.trim().to_string();
                        }
                    }
                    ui.add_space(8.0);
                    let ready = !self.remote_code_input.trim().is_empty()
                        && self.selected_file.is_some();
                    if primary_button(ui, ready, "Connetti e invia").clicked() {
                        self.start_connect_sender(ui.ctx());
                    }
                }
            }
            TransferPhase::Connecting => {
                card_frame(ui).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(egui::RichText::new("Connessione diretta in corso...").strong());
                    });
                    ui.add_space(8.0);
                    if ui.button("Annulla").clicked() {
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
        ui.heading("Ricevi un file");
        ui.add_space(8.0);

        match &self.phase {
            TransferPhase::Idle => {
                section_label(ui, "1. INCOLLA IL CODICE RICEVUTO DAL MITTENTE");
                ui.add_space(4.0);
                ui.add(
                    egui::TextEdit::multiline(&mut self.remote_code_input)
                        .desired_rows(3)
                        .desired_width(f32::INFINITY)
                        .hint_text("DLO1-..."),
                );
                ui.add_space(6.0);
                if ui.button("📋 Incolla dagli appunti").clicked() {
                    if let Some(txt) = read_clipboard() {
                        self.remote_code_input = txt.trim().to_string();
                    }
                }
                ui.add_space(10.0);
                let ready = !self.remote_code_input.trim().is_empty();
                if primary_button(ui, ready, "Genera codice di risposta").clicked() {
                    self.start_generate_answer(ui.ctx());
                }
            }
            TransferPhase::PreparingCode => {
                card_frame(ui).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Preparazione codice di risposta...");
                    });
                });
            }
            TransferPhase::WaitingPeerCode => {
                section_label(ui, "2. MANDA QUESTO CODICE DI RISPOSTA AL MITTENTE");
                ui.add_space(4.0);
                ui.add(
                    egui::TextEdit::multiline(&mut self.answer_code_display.as_str())
                        .desired_rows(3)
                        .desired_width(f32::INFINITY),
                );
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("📋 Copia risposta").clicked() {
                        copy_clipboard(&self.answer_code_display);
                        self.toast("Codice di risposta copiato negli appunti.");
                    }
                    ui.spinner();
                    ui.label("In attesa che il mittente avvii la connessione...");
                });
                ui.add_space(10.0);
                if ui.button("Annulla").clicked() {
                    self.reset_session();
                }
            }
            TransferPhase::Connecting => {
                card_frame(ui).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Connessione diretta in corso...");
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
                let conn_label = conn_kind.label_it().to_string();
                let decision_tx = decision_tx.clone();

                card_frame(ui).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(egui::RichText::new("File in arrivo").strong().size(17.0));
                    ui.add_space(6.0);
                    ui.label(format!("Nome: {}", offer.sanitized_name));
                    ui.label(format!("Dimensione: {}", format_bytes(offer.size)));
                    if !offer.peer_nickname.trim().is_empty() {
                        ui.label(format!("Da: {}", offer.peer_nickname));
                    }
                    if let Some(offset) = offer.resumable_offset {
                        ui.label(
                            egui::RichText::new(format!(
                                "Ripresa automatica disponibile da {}",
                                format_bytes(offset)
                            ))
                            .color(ACCENT)
                            .strong(),
                        );
                    }
                    ui.add_space(6.0);
                    ui.label(format!("Connessione: {conn_label}"));
                    ui.label(
                        egui::RichText::new(format!("Codice verifica (SAS): {sas_code}"))
                            .strong()
                            .color(SUCCESS),
                    );
                    ui.add_space(12.0);
                    if primary_button(ui, true, "✓ Accetta e salva").clicked() {
                        let _ = decision_tx.send(true);
                    }
                    ui.add_space(6.0);
                    if ui
                        .add_sized(
                            egui::vec2(ui.available_width(), 34.0),
                            egui::Button::new("✕ Rifiuta"),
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
            started_at,
            is_sender,
        } = &self.phase
        else {
            return;
        };

        let file_name = file_name.clone();
        let peer_nick = peer_nick.clone();
        let sas_code = sas_code.clone();
        let conn_label = conn_kind.label_it().to_string();
        let done = *done;
        let total = *total;
        let elapsed = started_at.elapsed().as_secs_f64().max(0.001);
        let is_sender = *is_sender;

        let frac = if total > 0 {
            (done as f32 / total as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let speed_mb = (done as f64 / (1024.0 * 1024.0)) / elapsed;
        let eta_secs = if speed_mb > 0.01 && total > done {
            ((total - done) as f64 / (1024.0 * 1024.0)) / speed_mb
        } else {
            0.0
        };

        card_frame(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            let dir_label = if is_sender {
                "Invio in corso"
            } else {
                "Ricezione in corso"
            };
            ui.label(egui::RichText::new(dir_label).strong().size(17.0));
            ui.add_space(4.0);
            ui.label(egui::RichText::new(&file_name).strong());
            if !peer_nick.trim().is_empty() {
                ui.label(format!("Peer: {peer_nick}"));
            }
            ui.label(
                egui::RichText::new(format!("Connessione: {conn_label}  •  SAS: {sas_code}"))
                    .small()
                    .weak(),
            );
            ui.add_space(10.0);

            ui.add(
                egui::ProgressBar::new(frac)
                    .desired_height(10.0)
                    .fill(ACCENT)
                    .show_percentage()
                    .animate(true),
            );
            ui.add_space(6.0);
            ui.label(format!(
                "{} / {}  •  {:.2} MB/s  •  ETA {}",
                format_bytes(done),
                format_bytes(total),
                speed_mb,
                format_eta(eta_secs)
            ));
            ui.add_space(12.0);

            if let Some(ctrl) = &self.control {
                let paused = ctrl.is_paused();
                ui.horizontal(|ui| {
                    if paused {
                        if ui.button("▶ Riprendi").clicked() {
                            ctrl.resume();
                        }
                    } else if ui.button("⏸ Pausa").clicked() {
                        ctrl.pause();
                    }
                    if ui.button("✕ Annulla").clicked() {
                        ctrl.cancel();
                    }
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
                "✓ Invio completato"
            } else {
                "✓ Ricezione completata e verificata (SHA-256)"
            };
            ui.label(
                egui::RichText::new(title)
                    .strong()
                    .size(17.0)
                    .color(SUCCESS),
            );
            ui.add_space(6.0);
            ui.label(format!(
                "Dimensione: {}  •  Durata: {:.2} s  •  Media: {:.2} MB/s",
                format_bytes(summary.bytes_transferred),
                summary.duration_secs,
                summary.avg_mb_per_sec
            ));
            if summary.resumed_from > 0 {
                ui.label(format!(
                    "Ripreso da: {}",
                    format_bytes(summary.resumed_from)
                ));
            }
            if let Some(path) = &summary.saved_path {
                ui.label(format!("Salvato in: {}", path.display()));
            }
            ui.label(
                egui::RichText::new(format!("SHA-256: {}", summary.sha256_hex))
                    .small()
                    .weak(),
            );
            ui.add_space(12.0);
            if let Some(path) = &summary.saved_path {
                if ui.button("📂 Apri cartella").clicked() {
                    open_folder(path);
                }
                ui.add_space(6.0);
            }
            if primary_button(ui, true, "Nuovo trasferimento").clicked() {
                self.reset_session();
                self.screen = Screen::Home;
            }
        });
    }

    fn render_failed(&mut self, ui: &mut egui::Ui, err: &str) {
        card_frame(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                egui::RichText::new("Trasferimento non completato")
                    .strong()
                    .size(16.0),
            );
            ui.add_space(4.0);
            ui.label(err);
            ui.add_space(12.0);
            if primary_button(ui, true, "Torna indietro").clicked() {
                self.reset_session();
            }
        });
    }

    fn render_settings(&mut self, ui: &mut egui::Ui) {
        ui.heading("Impostazioni");
        ui.add_space(10.0);

        let mut changed = false;

        section_label(ui, "PROFILO E DESTINAZIONE");
        ui.add_space(4.0);
        card_frame(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label("Nickname locale (opzionale):");
            if ui.text_edit_singleline(&mut self.cfg.nickname).changed() {
                changed = true;
            }

            ui.add_space(8.0);
            ui.label("Cartella download predefinita:");
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(self.cfg.download_dir.display().to_string()).small(),
                );
                if ui.button("Cambia...").clicked() {
                    if let Some(dir) = rfd::FileDialog::new()
                        .set_directory(&self.cfg.download_dir)
                        .pick_folder()
                    {
                        self.cfg.download_dir = dir;
                        changed = true;
                    }
                }
            });
        });

        ui.add_space(12.0);
        section_label(ui, "TEMA INTERFACCIA");
        ui.add_space(4.0);
        // Segmented squircle pill (Whisper Studio style)
        egui::Frame::NONE
            .fill(ui.visuals().extreme_bg_color)
            .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
            .corner_radius(10.0)
            .inner_margin(egui::Margin::same(4))
            .show(ui, |ui| {
                ui.columns(3, |cols| {
                    let opts = [
                        ("Sistema", None),
                        ("Chiaro", Some(false)),
                        ("Scuro", Some(true)),
                    ];
                    for (idx, (label, val)) in opts.iter().enumerate() {
                        let active = self.cfg.dark_mode == *val;
                        let btn = egui::Button::new(
                            egui::RichText::new(*label).strong().color(if active {
                                egui::Color32::WHITE
                            } else {
                                cols[idx].visuals().text_color()
                            }),
                        )
                        .fill(if active {
                            ACCENT
                        } else {
                            egui::Color32::TRANSPARENT
                        })
                        .stroke(egui::Stroke::NONE)
                        .corner_radius(7.0)
                        .min_size(egui::vec2(cols[idx].available_width(), 30.0));
                        if cols[idx].add(btn).clicked() {
                            self.cfg.dark_mode = *val;
                            apply_theme(cols[idx].ctx(), self.cfg.dark_mode);
                            changed = true;
                        }
                    }
                });
            });

        ui.add_space(12.0);
        section_label(ui, "RETE E DIAGNOSTICA");
        ui.add_space(4.0);
        card_frame(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            if ui
                .checkbox(
                    &mut self.cfg.stun_enabled,
                    "Abilita STUN pubblico per connessioni Internet dirette",
                )
                .changed()
            {
                changed = true;
            }
            ui.label(
                egui::RichText::new("Server STUN (separati da virgola):")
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
                if ui.button("Esporta log diagnostica (senza IP)").clicked() {
                    if let Some(path) = rfd::FileDialog::new()
                        .set_file_name("droplink-diagnostica.txt")
                        .save_file()
                    {
                        let content = self.diag.export_text();
                        if std::fs::write(&path, content).is_ok() {
                            self.toast("Log diagnostica salvato.");
                        }
                    }
                }
            });
            ui.label(
                egui::RichText::new(format!("Dati app: {}", self.data_dir.display()))
                    .small()
                    .weak(),
            );
        });

        if changed {
            self.save_cfg();
        }
    }
}

fn draw_droplink_badge(ui: &mut egui::Ui, size: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, size * 0.24, ACCENT);
    let w = egui::Stroke::new(1.6, egui::Color32::WHITE);
    let cx = rect.center().x;
    let cy = rect.center().y;
    let s = size / 34.0;

    // Left & right mini laptops
    p.rect_stroke(
        egui::Rect::from_min_max(
            egui::pos2(cx - 12.0 * s, cy - 5.5 * s),
            egui::pos2(cx - 4.5 * s, cy + 2.5 * s),
        ),
        1.5 * s,
        w,
        egui::StrokeKind::Middle,
    );
    p.line_segment(
        [
            egui::pos2(cx - 13.5 * s, cy + 5.0 * s),
            egui::pos2(cx - 3.5 * s, cy + 5.0 * s),
        ],
        w,
    );
    p.rect_stroke(
        egui::Rect::from_min_max(
            egui::pos2(cx + 4.5 * s, cy - 5.5 * s),
            egui::pos2(cx + 12.0 * s, cy + 2.5 * s),
        ),
        1.5 * s,
        w,
        egui::StrokeKind::Middle,
    );
    p.line_segment(
        [
            egui::pos2(cx + 3.5 * s, cy + 5.0 * s),
            egui::pos2(cx + 13.5 * s, cy + 5.0 * s),
        ],
        w,
    );

    // Bidirectional arrows between laptops
    let aw = egui::Stroke::new(1.5, egui::Color32::WHITE);
    p.line_segment(
        [
            egui::pos2(cx - 2.2 * s, cy - 2.5 * s),
            egui::pos2(cx + 2.2 * s, cy - 2.5 * s),
        ],
        aw,
    );
    p.line_segment(
        [
            egui::pos2(cx - 2.2 * s, cy + 1.5 * s),
            egui::pos2(cx + 2.2 * s, cy + 1.5 * s),
        ],
        aw,
    );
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

    // Top & bottom horizontal dashed segments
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

    // Left & right vertical dashed segments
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

    // Corner arcs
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
