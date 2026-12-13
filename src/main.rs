use droplink::config::{load_or_default, resolve_data_dir};
use droplink::diagnostics::redact_sensitive;
use droplink::network::{create_answer, create_offer, init_crypto};
use droplink::transfer::{receive_file, send_file};
use std::path::PathBuf;
use std::sync::atomic::Ordering;

#[tokio::main]
async fn main() {
    init_crypto();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        println!(
            "DropLink v{} — Core Fase 1 pronto (GUI in Fase 3).\nUso CLI di collaudo: droplink send <file> | droplink recv",
            env!("CARGO_PKG_VERSION")
        );
        return;
    }

    if let Err(err) = run(&args).await {
        eprintln!("Errore: {}", redact_sensitive(&err));
        std::process::exit(1);
    }
}

async fn run(args: &[String]) -> Result<(), String> {
    let data_dir = resolve_data_dir();
    let cfg = load_or_default(&data_dir);

    match args[0].as_str() {
        "send" => {
            let file = PathBuf::from(args.get(1).ok_or("Specifica un file da inviare")?);
            let offer = create_offer(cfg.stun_enabled, &cfg.stun_servers, &cfg.nickname)
                .await
                .map_err(|e| e.to_string())?;
            let keep = offer.start_nat_keepalive();
            println!("Codice di connessione:\n{}", offer.offer_code);
            println!("Incolla il codice di risposta e premi Invio:");
            let mut ans = String::new();
            std::io::stdin().read_line(&mut ans).map_err(|e| e.to_string())?;
            keep.store(true, Ordering::Relaxed);

            let mut link = offer
                .connect_with_answer(&ans)
                .await
                .map_err(|e| e.to_string())?;
            println!(
                "Connesso ({}) — Codice verifica: {}",
                link.connection_kind.label_it(),
                link.sas_code
            );
            let summary = send_file(
                &mut link,
                &file,
                cfg.normalized_chunk_size(),
                &cfg.nickname,
                |_, _| {},
            )
            .await
            .map_err(|e| e.to_string())?;
            link.close().await;
            println!(
                "Inviato in {:.2} s ({:.2} MB/s) — SHA-256 OK",
                summary.duration_secs, summary.avg_mb_per_sec
            );
            Ok(())
        }
        "recv" => {
            println!("Incolla il codice di connessione e premi Invio:");
            let mut off = String::new();
            std::io::stdin().read_line(&mut off).map_err(|e| e.to_string())?;
            let answer = create_answer(&off, cfg.stun_enabled, &cfg.stun_servers, &cfg.nickname)
                .await
                .map_err(|e| e.to_string())?;
            println!("Codice di risposta:\n{}", answer.answer_code);

            let mut link = answer.wait_connected().await.map_err(|e| e.to_string())?;
            println!(
                "Connesso ({}) — Codice verifica: {}",
                link.connection_kind.label_it(),
                link.sas_code
            );
            let summary = receive_file(&mut link, &cfg.download_dir, |_| true, |_, _| {})
                .await
                .map_err(|e| e.to_string())?;
            link.close().await;
            println!(
                "Ricevuto in {:.2} s ({:.2} MB/s) — SHA-256 OK",
                summary.duration_secs, summary.avg_mb_per_sec
            );
            Ok(())
        }
        _ => Err("Comando sconosciuto. Usa 'send <file>' oppure 'recv'.".to_string()),
    }
}
