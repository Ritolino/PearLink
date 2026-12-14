mod code;
mod engine_quinn;
mod engine_str0m;
mod engine_wrs;
mod report;
mod sanitize;
mod transfer;
mod udp_probe;

use anyhow::{bail, Context, Result};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::Duration;

use crate::code::{decode_code, CodeKind};
use crate::engine_quinn::{create_quinn_answer, create_quinn_offer, init_quinn_crypto, ENGINE_QUINN};
use crate::engine_str0m::{create_str0m_answer, create_str0m_offer, init_crypto, ENGINE_STR0M};
use crate::engine_wrs::{create_answer_session, create_offer_session, LinkDiagnostics, ENGINE_ID};
use crate::report::{write_report, CandidateCounts, ReportData};
use crate::transfer::{format_size, run_receiver, run_sender, PeerSession, SendSource, TransferOutcome};

const SYNTHETIC_DEFAULT_BYTES: u64 = 1024 * 1024 * 1024; // 1 GiB

#[tokio::main]
async fn main() {
    init_crypto();
    init_quinn_crypto();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        let res = run_interactive().await;
        if let Err(err) = res {
            eprintln!("\nErrore: {err:#}");
        }
        wait_enter_to_exit();
    } else if let Err(err) = run_cli(&args).await {
        eprintln!("Errore: {err:#}");
        std::process::exit(1);
    }
}

fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."))
}

fn read_line_trimmed(prompt: &str) -> Result<String> {
    print!("{prompt}");
    io::stdout().flush()?;
    let mut line = String::new();
    io::stdin().read_line(&mut line)?;
    Ok(line.trim().to_string())
}

fn wait_enter_to_exit() {
    print!("\nPremi Invio per chiudere...");
    let _ = io::stdout().flush();
    let mut dummy = String::new();
    let _ = io::stdin().read_line(&mut dummy);
}

fn copy_to_clipboard(text: &str) -> bool {
    arboard::Clipboard::new()
        .and_then(|mut cb| cb.set_text(text.to_string()))
        .is_ok()
}

fn read_from_clipboard() -> Option<String> {
    arboard::Clipboard::new().ok().and_then(|mut cb| cb.get_text().ok())
}

fn read_code_from_clipboard_or_manual(
    expected_kind: CodeKind,
    clipboard_prompt: &str,
) -> Result<crate::code::SignalingPayload> {
    let _ = read_line_trimmed(clipboard_prompt)?;
    if let Some(clip) = read_from_clipboard() {
        match decode_code(&clip, expected_kind) {
            Ok(p) => return Ok(p),
            Err(e) => {
                println!("Negli appunti non c'e un codice valido ({e}).");
            }
        }
    } else {
        println!("Impossibile leggere dagli appunti.");
    }

    loop {
        let manual = read_line_trimmed("Incolla qui il codice e premi Invio: ")?;
        match decode_code(&manual, expected_kind) {
            Ok(p) => return Ok(p),
            Err(e) => println!("Codice non valido: {e}"),
        }
    }
}

async fn run_interactive() -> Result<()> {
    println!("================================================");
    println!(
        "  PearLink Spike v{} (Motore: {ENGINE_QUINN})",
        env!("CARGO_PKG_VERSION")
    );
    println!("================================================");
    println!("1) Invia");
    println!("2) Ricevi");
    println!("3) Test rete UDP puro (diagnostica veloce)");

    let choice = loop {
        let s = read_line_trimmed("Scegli (1, 2 o 3): ")?;
        match s.as_str() {
            "1" => break 1,
            "2" => break 2,
            "3" => break 3,
            _ => println!("Scrivi 1 per inviare, 2 per ricevere oppure 3 per il test rete."),
        }
    };

    let base_dir = exe_dir();
    if choice == 1 {
        interactive_send(&base_dir).await
    } else if choice == 2 {
        interactive_recv(&base_dir).await
    } else {
        udp_probe::run_interactive_probe(
            &base_dir,
            copy_to_clipboard,
            read_from_clipboard,
            read_line_trimmed,
        )
        .await
    }
}

async fn interactive_send(base_dir: &Path) -> Result<()> {
    let source = loop {
        let raw = read_line_trimmed(
            "\nTrascina qui il file e premi Invio, oppure scrivi T per un test di velocita da 1 GB: ",
        )?;
        let cleaned = raw.trim_matches('"').trim();
        if cleaned.eq_ignore_ascii_case("T") {
            break SendSource::SyntheticBytes(SYNTHETIC_DEFAULT_BYTES);
        }
        let p = PathBuf::from(cleaned);
        if p.is_file() {
            break SendSource::File(p);
        }
        println!("File non trovato. Riprova trascinando il file o scrivendo T.");
    };

    let test_label = match &source {
        SendSource::SyntheticBytes(sz) => format!("sintetico ({})", format_size(*sz)),
        SendSource::File(_) => "file".to_string(),
    };
    let expected_bytes = match &source {
        SendSource::SyntheticBytes(sz) => *sz,
        SendSource::File(p) => std::fs::metadata(p).map(|m| m.len()).unwrap_or(0),
    };

    println!("\nPreparo il codice...");
    let waiter = create_quinn_offer(true).await?;
    let offer_len = waiter.offer_code.len();
    let gather_secs = waiter.ice_gather_secs;
    let keepalive_stop = waiter.start_keepalive();

    let copied = copy_to_clipboard(&waiter.offer_code);
    println!("\n--- CODICE DI CONNESSIONE ---");
    println!("{}", waiter.offer_code);
    println!("-----------------------------");
    if copied {
        println!(
            "Il codice e gia copiato: incollalo su WhatsApp al tuo amico.\nQuando ti manda il suo codice di risposta, copialo e premi Invio."
        );
    } else {
        println!(
            "Copia il codice qui sopra e invialo al tuo amico. Quando ti manda la risposta, copiala e premi Invio."
        );
    }

    let answer = read_code_from_clipboard_or_manual(
        CodeKind::Answer,
        "Premi Invio dopo aver copiato il codice di risposta: ",
    )?;
    keepalive_stop.store(true, Ordering::Relaxed);
    let answer_len = encode_len_approx(&answer.engine, &answer.sdp);

    if answer.engine != ENGINE_QUINN {
        bail!("Il tuo amico sta usando una versione vecchia ({}). Assicuratevi di usare entrambi lo stesso zip.", answer.engine);
    }

    println!("\nConnessione diretta in corso (attesa max 30 secondi)...");
    match waiter.connect_with_answer(&answer.sdp).await {
        Ok(s) => {
            let session = PeerSession::Quinn(s);
            let diag = session.diagnostics().await;
            print_connected_banner(&diag);
            let res = run_sender(&session, source).await;
            let final_diag = session.diagnostics().await;
            session.close().await;
            write_final_report(
                base_dir,
                ENGINE_QUINN,
                "invio",
                Some(&final_diag),
                Some(gather_secs),
                Some(offer_len),
                Some(answer_len),
                final_diag.local_candidates.clone(),
                final_diag.remote_candidates.clone(),
                &test_label,
                expected_bytes,
                &res,
            );
            res.map(|_| ())
        }
        Err(err) => {
            let err_msg = format!("{err:#}");
            let r: Result<TransferOutcome> = Err(anyhow::anyhow!(err_msg));
            write_final_report(
                base_dir,
                ENGINE_QUINN,
                "invio",
                None,
                Some(gather_secs),
                Some(offer_len),
                Some(answer_len),
                CandidateCounts::default(),
                CandidateCounts::default(),
                &test_label,
                expected_bytes,
                &r,
            );
            Err(err)
        }
    }
}

async fn interactive_recv(base_dir: &Path) -> Result<()> {
    let offer = read_code_from_clipboard_or_manual(
        CodeKind::Offer,
        "\nCopia il codice di connessione ricevuto e premi Invio: ",
    )?;
    let offer_len = encode_len_approx(&offer.engine, &offer.sdp);

    if offer.engine != ENGINE_QUINN {
        bail!("Il tuo amico sta usando una versione vecchia ({}). Assicuratevi di usare entrambi lo stesso zip.", offer.engine);
    }

    println!("\nPreparo il codice di risposta...");
    let waiter = create_quinn_answer(&offer.sdp, true).await?;
    let answer_len = waiter.answer_code.len();
    let gather_secs = waiter.ice_gather_secs;

    let copied = copy_to_clipboard(&waiter.answer_code);
    println!("\n--- CODICE DI RISPOSTA ---");
    println!("{}", waiter.answer_code);
    println!("--------------------------");
    if copied {
        println!(
            "Il tuo codice di risposta e gia copiato negli appunti: incollalo al tuo amico in chat e invialo."
        );
    } else {
        println!("Copia il codice di risposta qui sopra e invialo al tuo amico.");
    }
    println!("In attesa che il tuo amico importi la risposta (max 30 secondi)...");

    let out_dir = base_dir.join("Ricevuti");
    match waiter.wait_connected().await {
        Ok(s) => {
            let session = PeerSession::Quinn(s);
            let diag = session.diagnostics().await;
            print_connected_banner(&diag);
            let res = run_receiver(&session, &out_dir, |name, size, _syn| {
                let ans = read_line_trimmed(&format!(
                    "\nIl tuo amico vuole inviarti {name} ({}). Accetti? (s/n): ",
                    format_size(size)
                ))?;
                Ok(ans.eq_ignore_ascii_case("s") || ans.eq_ignore_ascii_case("si"))
            })
            .await;
            let final_diag = session.diagnostics().await;
            session.close().await;
            write_final_report(
                base_dir,
                ENGINE_QUINN,
                "ricezione",
                Some(&final_diag),
                Some(gather_secs),
                Some(offer_len),
                Some(answer_len),
                final_diag.local_candidates.clone(),
                final_diag.remote_candidates.clone(),
                "sconosciuto",
                0,
                &res,
            );
            res.map(|_| ())
        }
        Err(err) => {
            let err_msg = format!("{err:#}");
            let r: Result<TransferOutcome> = Err(anyhow::anyhow!(err_msg));
            write_final_report(
                base_dir,
                ENGINE_QUINN,
                "ricezione",
                None,
                Some(gather_secs),
                Some(offer_len),
                Some(answer_len),
                CandidateCounts::default(),
                CandidateCounts::default(),
                "sconosciuto",
                0,
                &r,
            );
            Err(err)
        }
    }
}

fn encode_len_approx(engine: &str, sdp: &str) -> usize {
    crate::code::encode_code(engine, CodeKind::Offer, sdp)
        .map(|c| c.len())
        .unwrap_or(0)
}

fn print_connected_banner(diag: &LinkDiagnostics) {
    println!("\nConnesso!");
    println!("Tipo connessione: {}", diag.selected_pair_type);
    println!("Codice di verifica: {}", diag.sas_code);
    println!("Confrontate a voce questo codice: deve essere uguale su entrambi i PC.");
}

#[allow(clippy::too_many_arguments)]
fn write_final_report(
    dir: &Path,
    engine: &str,
    role: &'static str,
    diag: Option<&LinkDiagnostics>,
    ice_gather_secs: Option<f64>,
    offer_len: Option<usize>,
    answer_len: Option<usize>,
    local_candidates: CandidateCounts,
    remote_candidates: CandidateCounts,
    fallback_kind: &str,
    fallback_bytes: u64,
    outcome: &Result<TransferOutcome>,
) {
    let (transfer_kind, total_bytes, duration_secs, avg_mb_per_sec, hash_status, error) =
        match outcome {
            Ok(ok) => (
                ok.transfer_kind.clone(),
                ok.total_bytes,
                Some(ok.duration_secs),
                Some(ok.avg_mb_per_sec),
                ok.hash_status.clone(),
                None,
            ),
            Err(e) => (
                fallback_kind.to_string(),
                fallback_bytes,
                None,
                None,
                "NON COMPLETATO".to_string(),
                Some(format!("{e:#}")),
            ),
        };

    let data = ReportData {
        role,
        engine: engine.to_string(),
        ice_gather_secs,
        offer_len,
        answer_len,
        local_candidates,
        remote_candidates,
        selected_pair_type: diag
            .map(|d| d.selected_pair_type.clone())
            .unwrap_or_else(|| "nessuna".to_string()),
        ice_final_state: diag
            .map(|d| d.ice_final_state.clone())
            .unwrap_or_else(|| "Failed/Timeout".to_string()),
        error,
        transfer_kind,
        total_bytes,
        duration_secs,
        avg_mb_per_sec,
        hash_status,
    };

    match write_report(dir, &data) {
        Ok(path) => println!("Report salvato in: {}", path.display()),
        Err(e) => eprintln!("Avviso: impossibile salvare il report: {e}"),
    }
}

async fn run_cli(args: &[String]) -> Result<()> {
    match args[0].as_str() {
        "send" => cli_send(&args[1..]).await,
        "recv" => cli_recv(&args[1..]).await,
        other => bail!(
            "Comando '{other}' sconosciuto. Usa 'send ...' oppure 'recv ...', oppure avvia senza argomenti."
        ),
    }
}

async fn cli_send(args: &[String]) -> Result<()> {
    let mut file_arg: Option<PathBuf> = None;
    let mut synthetic_mb: Option<u64> = None;
    let mut offer_out: Option<PathBuf> = None;
    let mut answer_in: Option<PathBuf> = None;
    let mut report_dir: Option<PathBuf> = None;
    let mut engine = ENGINE_QUINN.to_string();
    let mut use_stun = true;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--synthetic-mb" => {
                i += 1;
                synthetic_mb = Some(args.get(i).context("Manca valore per --synthetic-mb")?.parse()?);
            }
            "--offer-out" => {
                i += 1;
                offer_out = Some(PathBuf::from(args.get(i).context("Manca --offer-out")?));
            }
            "--answer-in" => {
                i += 1;
                answer_in = Some(PathBuf::from(args.get(i).context("Manca --answer-in")?));
            }
            "--report-dir" => {
                i += 1;
                report_dir = Some(PathBuf::from(args.get(i).context("Manca --report-dir")?));
            }
            "--engine" => {
                i += 1;
                engine = args.get(i).context("Manca --engine")?.to_string();
            }
            "--no-stun" => use_stun = false,
            v if !v.starts_with('-') && file_arg.is_none() => {
                file_arg = Some(PathBuf::from(v));
            }
            other => bail!("Argomento non riconosciuto: {other}"),
        }
        i += 1;
    }

    let source = match (file_arg, synthetic_mb) {
        (Some(f), None) => SendSource::File(f),
        (None, Some(mb)) => SendSource::SyntheticBytes(mb * 1024 * 1024),
        _ => bail!("Specifica esattamente un file oppure --synthetic-mb N"),
    };
    let offer_out = offer_out.context("Obbligatorio --offer-out")?;
    let answer_in = answer_in.context("Obbligatorio --answer-in")?;
    let rdir = report_dir.unwrap_or_else(exe_dir);

    let test_label = match &source {
        SendSource::SyntheticBytes(sz) => format!("sintetico ({})", format_size(*sz)),
        SendSource::File(_) => "file".to_string(),
    };
    let expected_bytes = match &source {
        SendSource::SyntheticBytes(sz) => *sz,
        SendSource::File(p) => std::fs::metadata(p).map(|m| m.len()).unwrap_or(0),
    };

    if engine == ENGINE_QUINN {
        let waiter = create_quinn_offer(use_stun).await?;
        let offer_len = waiter.offer_code.len();
        let gather_secs = waiter.ice_gather_secs;
        if let Some(p) = offer_out.parent() {
            tokio::fs::create_dir_all(p).await?;
        }
        tokio::fs::write(&offer_out, &waiter.offer_code).await?;

        let raw_answer = wait_file_text(&answer_in, Duration::from_secs(60)).await?;
        let answer = decode_code(&raw_answer, CodeKind::Answer)?;
        let answer_len = raw_answer.trim().len();

        let session = PeerSession::Quinn(waiter.connect_with_answer(&answer.sdp).await?);
        let diag = session.diagnostics().await;
        print_connected_banner(&diag);
        let res = run_sender(&session, source).await;
        let final_diag = session.diagnostics().await;
        session.close().await;
        write_final_report(
            &rdir,
            ENGINE_QUINN,
            "invio",
            Some(&final_diag),
            Some(gather_secs),
            Some(offer_len),
            Some(answer_len),
            final_diag.local_candidates.clone(),
            final_diag.remote_candidates.clone(),
            &test_label,
            expected_bytes,
            &res,
        );
        res.map(|_| ())
    } else if engine == ENGINE_ID {
        let waiter = create_offer_session(use_stun).await?;
        let offer_len = waiter.offer_code.len();
        let gather_secs = waiter.ice_gather_secs;
        let local_cands = CandidateCounts::from_sdp(&waiter.local_sdp);
        if let Some(p) = offer_out.parent() {
            tokio::fs::create_dir_all(p).await?;
        }
        tokio::fs::write(&offer_out, &waiter.offer_code).await?;

        let raw_answer = wait_file_text(&answer_in, Duration::from_secs(60)).await?;
        let answer = decode_code(&raw_answer, CodeKind::Answer)?;
        let answer_len = raw_answer.trim().len();

        let session = PeerSession::Wrs(waiter.connect_with_answer(&answer.sdp).await?);
        let diag = session.diagnostics().await;
        print_connected_banner(&diag);
        let res = run_sender(&session, source).await;
        let final_diag = session.diagnostics().await;
        session.close().await;
        write_final_report(
            &rdir,
            ENGINE_ID,
            "invio",
            Some(&final_diag),
            Some(gather_secs),
            Some(offer_len),
            Some(answer_len),
            local_cands,
            CandidateCounts::from_sdp(&answer.sdp),
            &test_label,
            expected_bytes,
            &res,
        );
        res.map(|_| ())
    } else {
        let waiter = create_str0m_offer(use_stun).await?;
        let offer_len = waiter.offer_code.len();
        let gather_secs = waiter.ice_gather_secs;
        let local_cands = CandidateCounts::from_sdp(&waiter.local_sdp);
        if let Some(p) = offer_out.parent() {
            tokio::fs::create_dir_all(p).await?;
        }
        tokio::fs::write(&offer_out, &waiter.offer_code).await?;

        let raw_answer = wait_file_text(&answer_in, Duration::from_secs(60)).await?;
        let answer = decode_code(&raw_answer, CodeKind::Answer)?;
        let answer_len = raw_answer.trim().len();

        let session = PeerSession::Str0m(waiter.connect_with_answer(&answer.sdp).await?);
        let diag = session.diagnostics().await;
        print_connected_banner(&diag);
        let res = run_sender(&session, source).await;
        let final_diag = session.diagnostics().await;
        session.close().await;
        write_final_report(
            &rdir,
            ENGINE_STR0M,
            "invio",
            Some(&final_diag),
            Some(gather_secs),
            Some(offer_len),
            Some(answer_len),
            local_cands,
            CandidateCounts::from_sdp(&answer.sdp),
            &test_label,
            expected_bytes,
            &res,
        );
        res.map(|_| ())
    }
}

async fn cli_recv(args: &[String]) -> Result<()> {
    let mut offer_in: Option<PathBuf> = None;
    let mut answer_out: Option<PathBuf> = None;
    let mut out_dir: Option<PathBuf> = None;
    let mut report_dir: Option<PathBuf> = None;
    let mut auto_yes = false;
    let mut use_stun = true;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--offer-in" => {
                i += 1;
                offer_in = Some(PathBuf::from(args.get(i).context("Manca --offer-in")?));
            }
            "--answer-out" => {
                i += 1;
                answer_out = Some(PathBuf::from(args.get(i).context("Manca --answer-out")?));
            }
            "--out-dir" => {
                i += 1;
                out_dir = Some(PathBuf::from(args.get(i).context("Manca --out-dir")?));
            }
            "--report-dir" => {
                i += 1;
                report_dir = Some(PathBuf::from(args.get(i).context("Manca --report-dir")?));
            }
            "--yes" => auto_yes = true,
            "--no-stun" => use_stun = false,
            other => bail!("Argomento non riconosciuto: {other}"),
        }
        i += 1;
    }

    let offer_in = offer_in.context("Obbligatorio --offer-in")?;
    let answer_out = answer_out.context("Obbligatorio --answer-out")?;
    let out_dir = out_dir.unwrap_or_else(|| exe_dir().join("Ricevuti"));
    let rdir = report_dir.unwrap_or_else(exe_dir);

    let raw_offer = wait_file_text(&offer_in, Duration::from_secs(60)).await?;
    let offer = decode_code(&raw_offer, CodeKind::Offer)?;
    let offer_len = raw_offer.trim().len();

    if offer.engine == ENGINE_QUINN {
        let waiter = create_quinn_answer(&offer.sdp, use_stun).await?;
        let answer_len = waiter.answer_code.len();
        let gather_secs = waiter.ice_gather_secs;
        if let Some(p) = answer_out.parent() {
            tokio::fs::create_dir_all(p).await?;
        }
        tokio::fs::write(&answer_out, &waiter.answer_code).await?;

        let session = PeerSession::Quinn(waiter.wait_connected().await?);
        let diag = session.diagnostics().await;
        print_connected_banner(&diag);
        let res = run_receiver(&session, &out_dir, |name, size, _syn| {
            if auto_yes {
                return Ok(true);
            }
            let ans = read_line_trimmed(&format!(
                "\nIl tuo amico vuole inviarti {name} ({}). Accetti? (s/n): ",
                format_size(size)
            ))?;
            Ok(ans.eq_ignore_ascii_case("s") || ans.eq_ignore_ascii_case("si"))
        })
        .await;
        let final_diag = session.diagnostics().await;
        session.close().await;
        write_final_report(
            &rdir,
            ENGINE_QUINN,
            "ricezione",
            Some(&final_diag),
            Some(gather_secs),
            Some(offer_len),
            Some(answer_len),
            final_diag.local_candidates.clone(),
            final_diag.remote_candidates.clone(),
            "sconosciuto",
            0,
            &res,
        );
        res.map(|_| ())
    } else if offer.engine == ENGINE_ID {
        let waiter = create_answer_session(&offer.sdp, use_stun).await?;
        let answer_len = waiter.answer_code.len();
        let gather_secs = waiter.ice_gather_secs;
        let local_cands = CandidateCounts::from_sdp(&waiter.local_sdp);
        let remote_cands = CandidateCounts::from_sdp(&waiter.remote_sdp);
        if let Some(p) = answer_out.parent() {
            tokio::fs::create_dir_all(p).await?;
        }
        tokio::fs::write(&answer_out, &waiter.answer_code).await?;

        let session = PeerSession::Wrs(waiter.wait_connected().await?);
        let diag = session.diagnostics().await;
        print_connected_banner(&diag);
        let res = run_receiver(&session, &out_dir, |name, size, _syn| {
            if auto_yes {
                return Ok(true);
            }
            let ans = read_line_trimmed(&format!(
                "\nIl tuo amico vuole inviarti {name} ({}). Accetti? (s/n): ",
                format_size(size)
            ))?;
            Ok(ans.eq_ignore_ascii_case("s") || ans.eq_ignore_ascii_case("si"))
        })
        .await;
        let final_diag = session.diagnostics().await;
        session.close().await;
        write_final_report(
            &rdir,
            ENGINE_ID,
            "ricezione",
            Some(&final_diag),
            Some(gather_secs),
            Some(offer_len),
            Some(answer_len),
            local_cands,
            remote_cands,
            "sconosciuto",
            0,
            &res,
        );
        res.map(|_| ())
    } else {
        let waiter = create_str0m_answer(&offer.sdp, use_stun).await?;
        let answer_len = waiter.answer_code.len();
        let gather_secs = waiter.ice_gather_secs;
        let local_cands = CandidateCounts::from_sdp(&waiter.local_sdp);
        let remote_cands = CandidateCounts::from_sdp(&waiter.remote_sdp);
        if let Some(p) = answer_out.parent() {
            tokio::fs::create_dir_all(p).await?;
        }
        tokio::fs::write(&answer_out, &waiter.answer_code).await?;

        let session = PeerSession::Str0m(waiter.wait_connected().await?);
        let diag = session.diagnostics().await;
        print_connected_banner(&diag);
        let res = run_receiver(&session, &out_dir, |name, size, _syn| {
            if auto_yes {
                return Ok(true);
            }
            let ans = read_line_trimmed(&format!(
                "\nIl tuo amico vuole inviarti {name} ({}). Accetti? (s/n): ",
                format_size(size)
            ))?;
            Ok(ans.eq_ignore_ascii_case("s") || ans.eq_ignore_ascii_case("si"))
        })
        .await;
        let final_diag = session.diagnostics().await;
        session.close().await;
        write_final_report(
            &rdir,
            ENGINE_STR0M,
            "ricezione",
            Some(&final_diag),
            Some(gather_secs),
            Some(offer_len),
            Some(answer_len),
            local_cands,
            remote_cands,
            "sconosciuto",
            0,
            &res,
        );
        res.map(|_| ())
    }
}

async fn wait_file_text(path: &Path, max_wait: Duration) -> Result<String> {
    let deadline = tokio::time::Instant::now() + max_wait;
    loop {
        if let Ok(content) = tokio::fs::read_to_string(path).await {
            if !content.trim().is_empty() {
                return Ok(content);
            }
        }
        if tokio::time::Instant::now() >= deadline {
            bail!("Timeout in attesa del file {}", path.display());
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}
