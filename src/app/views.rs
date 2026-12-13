use super::{apply_theme, copy_clipboard, read_clipboard, DropLinkApp, Screen, TransferPhase};
use eframe::egui;
use std::path::Path;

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
            egui::Frame::group(ui.style())
                .corner_radius(6.0)
                .show(ui, |ui| {
                    ui.label(egui::RichText::new(msg).small().strong());
                });
        }
    }

    fn render_header(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if self.screen != Screen::Home {
                if ui.button("← Home").clicked() {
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

            ui.heading(egui::RichText::new("DropLink").strong());
            ui.label(
                egui::RichText::new("P2P diretto")
                    .weak()
                    .small(),
            );

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let settings_active = self.screen == Screen::Settings;
                if ui
                    .selectable_label(settings_active, "⚙ Impostazioni")
                    .clicked()
                {
                    self.screen = if settings_active {
                        Screen::Home
                    } else {
                        Screen::Settings
                    };
                }
            });
        });
        ui.separator();
    }

    fn render_home(&mut self, ui: &mut egui::Ui) {
        ui.add_space(12.0);
        ui.label("Trasferimento diretto tra due computer, senza server o account.");
        ui.add_space(16.0);

        let btn_size = egui::vec2(ui.available_width(), 64.0);
        if ui
            .add_sized(
                btn_size,
                egui::Button::new(
                    egui::RichText::new("📤  Invia un file").size(18.0).strong(),
                ),
            )
            .clicked()
        {
            self.reset_session();
            self.screen = Screen::Send;
        }

        ui.add_space(10.0);

        if ui
            .add_sized(
                btn_size,
                egui::Button::new(
                    egui::RichText::new("📥  Ricevi un file").size(18.0).strong(),
                ),
            )
            .clicked()
        {
            self.reset_session();
            self.screen = Screen::Receive;
        }

        ui.add_space(20.0);
        egui::Frame::group(ui.style())
            .corner_radius(8.0)
            .inner_margin(egui::Margin::same(14))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.vertical_centered(|ui| {
                    ui.label(
                        egui::RichText::new("Trascina qui un file per iniziare subito l'invio")
                            .weak(),
                    );
                });
            });

        ui.add_space(16.0);
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Nome visibile:").weak().small());
            let nick_label = if self.cfg.nickname.trim().is_empty() {
                "Non impostato"
            } else {
                self.cfg.nickname.trim()
            };
            ui.label(egui::RichText::new(nick_label).small());
        });
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Cartella download:").weak().small());
            ui.label(
                egui::RichText::new(self.cfg.download_dir.display().to_string()).small(),
            );
        });
    }

    fn render_send(&mut self, ui: &mut egui::Ui) {
        ui.heading("Invia un file");
        ui.add_space(8.0);

        match &self.phase {
            TransferPhase::Idle | TransferPhase::PreparingCode | TransferPhase::WaitingPeerCode => {
                egui::Frame::group(ui.style())
                    .corner_radius(8.0)
                    .inner_margin(egui::Margin::same(10))
                    .show(ui, |ui| {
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
                                ui.label(format!("{name} ({})", format_bytes(size)));
                            } else {
                                ui.label(egui::RichText::new("Nessun file selezionato (puoi anche trascinarlo qui)").weak());
                            }
                        });
                    });

                ui.add_space(10.0);

                if matches!(self.phase, TransferPhase::Idle) {
                    let can_start = self.selected_file.is_some();
                    if ui
                        .add_enabled(
                            can_start,
                            egui::Button::new("1. Crea codice di connessione"),
                        )
                        .clicked()
                    {
                        self.start_generate_offer(ui.ctx());
                    }
                } else if matches!(self.phase, TransferPhase::PreparingCode) {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Preparazione codice di connessione...");
                    });
                } else if matches!(self.phase, TransferPhase::WaitingPeerCode) {
                    ui.label(egui::RichText::new("1. Manda questo codice al destinatario:").strong());
                    ui.add_space(4.0);
                    ui.add(
                        egui::TextEdit::multiline(&mut self.offer_code_display.as_str())
                            .desired_rows(3)
                            .desired_width(f32::INFINITY),
                    );
                    ui.horizontal(|ui| {
                        if ui.button("📋 Copia codice").clicked() {
                            copy_clipboard(&self.offer_code_display);
                            self.toast("Codice copiato negli appunti.");
                        }
                        if ui.button("Rigenera").clicked() {
                            self.start_generate_offer(ui.ctx());
                        }
                    });

                    ui.add_space(12.0);
                    ui.label(egui::RichText::new("2. Incolla qui il codice di risposta ricevuto:").strong());
                    ui.add_space(4.0);
                    ui.add(
                        egui::TextEdit::multiline(&mut self.remote_code_input)
                            .desired_rows(3)
                            .desired_width(f32::INFINITY)
                            .hint_text("DLA1-..."),
                    );
                    ui.horizontal(|ui| {
                        if ui.button("📋 Incolla dagli appunti").clicked() {
                            if let Some(txt) = read_clipboard() {
                                self.remote_code_input = txt.trim().to_string();
                            }
                        }
                        let ready = !self.remote_code_input.trim().is_empty()
                            && self.selected_file.is_some();
                        if ui
                            .add_enabled(ready, egui::Button::new("Connetti e invia"))
                            .clicked()
                        {
                            self.start_connect_sender(ui.ctx());
                        }
                    });
                }
            }
            TransferPhase::Connecting => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Connessione diretta in corso...");
                });
                if ui.button("Annulla").clicked() {
                    self.reset_session();
                }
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
                ui.label("1. Incolla il codice di connessione ricevuto dal mittente:");
                ui.add_space(4.0);
                ui.add(
                    egui::TextEdit::multiline(&mut self.remote_code_input)
                        .desired_rows(3)
                        .desired_width(f32::INFINITY)
                        .hint_text("DLO1-..."),
                );
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button("📋 Incolla dagli appunti").clicked() {
                        if let Some(txt) = read_clipboard() {
                            self.remote_code_input = txt.trim().to_string();
                        }
                    }
                    let ready = !self.remote_code_input.trim().is_empty();
                    if ui
                        .add_enabled(ready, egui::Button::new("Genera codice di risposta"))
                        .clicked()
                    {
                        self.start_generate_answer(ui.ctx());
                    }
                });
            }
            TransferPhase::PreparingCode => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Preparazione codice di risposta...");
                });
            }
            TransferPhase::WaitingPeerCode => {
                ui.label(egui::RichText::new("2. Manda questo codice di risposta al mittente:").strong());
                ui.add_space(4.0);
                ui.add(
                    egui::TextEdit::multiline(&mut self.answer_code_display.as_str())
                        .desired_rows(3)
                        .desired_width(f32::INFINITY),
                );
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button("📋 Copia risposta").clicked() {
                        copy_clipboard(&self.answer_code_display);
                        self.toast("Codice di risposta copiato negli appunti.");
                    }
                    ui.spinner();
                    ui.label("In attesa che il mittente avvii la connessione...");
                });
                ui.add_space(8.0);
                if ui.button("Annulla").clicked() {
                    self.reset_session();
                }
            }
            TransferPhase::Connecting => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Connessione diretta in corso...");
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

                egui::Frame::group(ui.style())
                    .corner_radius(8.0)
                    .inner_margin(egui::Margin::same(12))
                    .show(ui, |ui| {
                        ui.label(egui::RichText::new("File in arrivo").strong().size(16.0));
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
                                .strong(),
                            );
                        }
                        ui.add_space(6.0);
                        ui.label(format!("Connessione: {conn_label}"));
                        ui.label(
                            egui::RichText::new(format!("Codice verifica (SAS): {sas_code}"))
                                .strong(),
                        );
                        ui.add_space(10.0);
                        ui.horizontal(|ui| {
                            if ui.button("✓ Accetta e salva").clicked() {
                                let _ = decision_tx.send(true);
                            }
                            if ui.button("✕ Rifiuta").clicked() {
                                let _ = decision_tx.send(false);
                            }
                        });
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

        egui::Frame::group(ui.style())
            .corner_radius(8.0)
            .inner_margin(egui::Margin::same(12))
            .show(ui, |ui| {
                let dir_label = if is_sender {
                    "Invio in corso"
                } else {
                    "Ricezione in corso"
                };
                ui.label(egui::RichText::new(dir_label).strong().size(16.0));
                ui.label(format!("File: {file_name}"));
                if !peer_nick.trim().is_empty() {
                    ui.label(format!("Peer: {peer_nick}"));
                }
                ui.label(format!("Connessione: {conn_label}  |  SAS: {sas_code}"));
                ui.add_space(8.0);

                ui.add(
                    egui::ProgressBar::new(frac)
                        .show_percentage()
                        .animate(true),
                );
                ui.add_space(4.0);
                ui.label(format!(
                    "{} / {}  •  {:.2} MB/s  •  ETA {}",
                    format_bytes(done),
                    format_bytes(total),
                    speed_mb,
                    format_eta(eta_secs)
                ));
                ui.add_space(10.0);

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

        egui::Frame::group(ui.style())
            .corner_radius(8.0)
            .inner_margin(egui::Margin::same(12))
            .show(ui, |ui| {
                let title = if is_sender {
                    "✓ Invio completato"
                } else {
                    "✓ Ricezione completata e verificata (SHA-256)"
                };
                ui.label(egui::RichText::new(title).strong().size(16.0));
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
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if let Some(path) = &summary.saved_path {
                        if ui.button("📂 Apri cartella").clicked() {
                            open_folder(path);
                        }
                    }
                    if ui.button("Nuovo trasferimento").clicked() {
                        self.reset_session();
                        self.screen = Screen::Home;
                    }
                });
            });
    }

    fn render_failed(&mut self, ui: &mut egui::Ui, err: &str) {
        egui::Frame::group(ui.style())
            .corner_radius(8.0)
            .inner_margin(egui::Margin::same(12))
            .show(ui, |ui| {
                ui.label(egui::RichText::new("Trasferimento non completato").strong().size(16.0));
                ui.add_space(4.0);
                ui.label(err);
                ui.add_space(10.0);
                if ui.button("Torna indietro").clicked() {
                    self.reset_session();
                }
            });
    }

    fn render_settings(&mut self, ui: &mut egui::Ui) {
        ui.heading("Impostazioni");
        ui.add_space(8.0);

        let mut changed = false;

        ui.label("Nickname locale (opzionale):");
        if ui
            .text_edit_singleline(&mut self.cfg.nickname)
            .changed()
        {
            changed = true;
        }

        ui.add_space(10.0);
        ui.label("Cartella download predefinita:");
        ui.horizontal(|ui| {
            ui.label(self.cfg.download_dir.display().to_string());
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

        ui.add_space(10.0);
        ui.label("Tema interfaccia:");
        ui.horizontal(|ui| {
            if ui
                .selectable_label(self.cfg.dark_mode.is_none(), "Sistema")
                .clicked()
            {
                self.cfg.dark_mode = None;
                apply_theme(ui.ctx(), self.cfg.dark_mode);
                changed = true;
            }
            if ui
                .selectable_label(self.cfg.dark_mode == Some(false), "Chiaro")
                .clicked()
            {
                self.cfg.dark_mode = Some(false);
                apply_theme(ui.ctx(), self.cfg.dark_mode);
                changed = true;
            }
            if ui
                .selectable_label(self.cfg.dark_mode == Some(true), "Scuro")
                .clicked()
            {
                self.cfg.dark_mode = Some(true);
                apply_theme(ui.ctx(), self.cfg.dark_mode);
                changed = true;
            }
        });

        ui.add_space(10.0);
        if ui
            .checkbox(
                &mut self.cfg.stun_enabled,
                "Abilita STUN pubblico per connessioni Internet dirette",
            )
            .changed()
        {
            changed = true;
        }
        ui.label(egui::RichText::new("Server STUN (separati da virgola):").small().weak());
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

        if changed {
            self.save_cfg();
        }

        ui.add_space(14.0);
        ui.separator();
        ui.add_space(6.0);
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
            ui.label(
                egui::RichText::new(format!("Dati app: {}", self.data_dir.display()))
                    .small()
                    .weak(),
            );
        });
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
