use anyhow::{bail, Context, Result};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::net::{IpAddr, SocketAddr, ToSocketAddrs, UdpSocket};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::engine_str0m::{
    build_stun_binding_request, find_outbound_local_ip, parse_stun_binding_response,
};
use crate::report::format_utc_timestamp;

const PROBE_PREFIX: &str = "DLP1-";
const STUN_ENDPOINTS: &[&str] = &["stun.l.google.com:19302", "stun.cloudflare.com:3478"];
const PING_PAYLOAD: &[u8] = b"DROPLINK_PING";
const PONG_PAYLOAD: &[u8] = b"DROPLINK_PONG";

#[derive(Debug, Serialize, Deserialize)]
struct ProbePayload {
    v: u8,
    ep: String,
}

pub fn encode_probe(ep: SocketAddr) -> Result<String> {
    let payload = ProbePayload {
        v: 1,
        ep: ep.to_string(),
    };
    let json = serde_json::to_vec(&payload)?;
    Ok(format!("{PROBE_PREFIX}{}", URL_SAFE_NO_PAD.encode(json)))
}

pub fn decode_probe(raw: &str) -> Result<SocketAddr> {
    let clean: String = raw.chars().filter(|c| !c.is_whitespace()).collect();
    let body = clean
        .strip_prefix(PROBE_PREFIX)
        .context("Codice probe non valido (deve iniziare con DLP1-).")?;
    let json = URL_SAFE_NO_PAD
        .decode(body)
        .context("Codice probe corrotto o troncato.")?;
    let payload: ProbePayload =
        serde_json::from_slice(&json).context("Contenuto codice probe non valido.")?;
    if payload.v != 1 {
        bail!("Versione codice probe non supportata ({}).", payload.v);
    }
    let addr: SocketAddr = payload
        .ep
        .parse()
        .context("Indirizzo nel codice probe non valido.")?;
    Ok(addr)
}

fn discover_stun_endpoints(socket: &UdpSocket) -> (Vec<SocketAddr>, Option<SocketAddr>, &'static str) {
    let mut stun_addrs = Vec::new();
    for host in STUN_ENDPOINTS {
        if let Ok(iter) = host.to_socket_addrs() {
            for addr in iter {
                if addr.is_ipv4() {
                    stun_addrs.push(addr);
                    break;
                }
            }
        }
    }

    let _ = socket.set_read_timeout(Some(Duration::from_millis(800)));
    let mut mapped: Vec<SocketAddr> = Vec::new();
    let mut buf = [0u8; 512];

    for (idx, addr) in stun_addrs.iter().enumerate() {
        let mut tx_id = *b"DropProbe000";
        tx_id[11] = b'0' + (idx as u8);
        let req = build_stun_binding_request(tx_id);
        let _ = socket.send_to(&req, addr);
        let deadline = Instant::now() + Duration::from_millis(900);
        while Instant::now() < deadline {
            match socket.recv_from(&mut buf) {
                Ok((n, _)) => {
                    if let Some(m) = parse_stun_binding_response(&buf[..n], &tx_id) {
                        mapped.push(m);
                        break;
                    }
                }
                Err(_) => break,
            }
        }
    }
    let _ = socket.set_read_timeout(None);

    let nat_kind = if mapped.len() >= 2 {
        if mapped[0].port() == mapped[1].port() {
            "compatibile (porte STUN uguali)"
        } else {
            "simmetrico (porte STUN diverse)"
        }
    } else if mapped.len() == 1 {
        "parziale (risposto solo 1 STUN)"
    } else {
        "STUN non raggiungibile"
    };

    (stun_addrs, mapped.into_iter().next(), nat_kind)
}

pub async fn run_interactive_probe<F, G, H>(
    base_dir: &Path,
    copy_fn: F,
    read_clip_fn: G,
    prompt_fn: H,
) -> Result<()>
where
    F: Fn(&str) -> bool,
    G: Fn() -> Option<String>,
    H: Fn(&str) -> Result<String>,
{
    println!("\nPreparo il test rete UDP puro (STUN)...");
    let local_ip = find_outbound_local_ip().unwrap_or(IpAddr::V4([127, 0, 0, 1].into()));
    let socket = UdpSocket::bind(SocketAddr::new(local_ip, 0))
        .context("Impossibile aprire il socket UDP")?;

    let (stun_addrs, srflx_opt, nat_kind) = discover_stun_endpoints(&socket);
    let my_ep = srflx_opt.context("Nessuna risposta dai server STUN.")?;
    let my_code = encode_probe(my_ep)?;

    println!("Stato NAT locale: {nat_kind}");
    let copied = copy_fn(&my_code);
    println!("\n--- CODICE TEST RETE (DLP1) ---");
    println!("{my_code}");
    println!("-------------------------------");
    if copied {
        println!("Il tuo codice e gia copiato: mandalo al tuo amico su WhatsApp.");
    } else {
        println!("Copia il codice qui sopra e mandalo al tuo amico.");
    }

    // Keep NAT mapping alive while waiting for peer's DLP1 code.
    let stop_keep = Arc::new(AtomicBool::new(false));
    if let (Some(stun), Ok(ksock)) = (stun_addrs.first().copied(), socket.try_clone()) {
        let stop = stop_keep.clone();
        std::thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_secs(8));
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                let req = build_stun_binding_request(*b"DropKeepAliv");
                let _ = ksock.send_to(&req, stun);
            }
        });
    }

    let peer_ep = loop {
        let _ = prompt_fn("Quando hai copiato il codice del tuo amico, premi Invio: ")?;
        if let Some(clip) = read_clip_fn() {
            match decode_probe(&clip) {
                Ok(ep) => break ep,
                Err(e) => println!("Negli appunti non c'e un codice DLP1 valido ({e})."),
            }
        }
        let manual = prompt_fn("Incolla qui il codice DLP1 del tuo amico e premi Invio: ")?;
        match decode_probe(&manual) {
            Ok(ep) => break ep,
            Err(e) => println!("Codice non valido: {e}"),
        }
    };
    stop_keep.store(true, Ordering::Relaxed);

    println!("\nAvvio test UDP diretto (25 secondi)...");
    let _ = socket.set_read_timeout(Some(Duration::from_millis(100)));

    let start = Instant::now();
    let mut last_ping = Instant::now() - Duration::from_secs(1);
    let mut last_print = Instant::now() - Duration::from_secs(1);
    let mut tx_ok: u64 = 0;
    let mut tx_err: u64 = 0;
    let mut rx_ping: u64 = 0;
    let mut rx_pong: u64 = 0;
    let mut both_ok_since: Option<Instant> = None;
    let mut buf = [0u8; 512];

    loop {
        let elapsed = start.elapsed();
        if elapsed >= Duration::from_secs(25) {
            break;
        }
        if let Some(ok_t) = both_ok_since {
            if ok_t.elapsed() >= Duration::from_secs(2) {
                break;
            }
        }

        if last_ping.elapsed() >= Duration::from_millis(250) {
            match socket.send_to(PING_PAYLOAD, peer_ep) {
                Ok(_) => tx_ok += 1,
                Err(_) => tx_err += 1,
            }
            last_ping = Instant::now();
        }

        match socket.recv_from(&mut buf) {
            Ok((n, src)) => {
                if stun_addrs.contains(&src) {
                    continue;
                }
                let data = &buf[..n];
                if data == PING_PAYLOAD {
                    rx_ping += 1;
                    let _ = socket.send_to(PONG_PAYLOAD, src);
                } else if data == PONG_PAYLOAD {
                    rx_pong += 1;
                }
                if rx_ping > 0 && rx_pong > 0 && both_ok_since.is_none() {
                    both_ok_since = Some(Instant::now());
                }
            }
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(_) => {}
        }

        if last_print.elapsed() >= Duration::from_secs(1) {
            let s = elapsed.as_secs();
            print!(
                "\r[probe {s:2}s/25s] PING inviati: {tx_ok} (err: {tx_err}) | ricevuti: {} (ping:{rx_ping}, pong:{rx_pong})   ",
                rx_ping + rx_pong
            );
            let _ = std::io::stdout().flush();
            last_print = Instant::now();
        }
    }
    println!();

    let passed = rx_ping > 0 && rx_pong > 0;
    let verdict = if passed {
        "PASSA (UDP bidirezionale confermato)"
    } else if rx_ping + rx_pong > 0 {
        "PARZIALE (ricevuto solo in un verso)"
    } else {
        "BLOCCATO (0 pacchetti ricevuti dal peer)"
    };

    if passed {
        println!("\nSUCCESSO! I pacchetti UDP diretti passano tra i due PC!");
    } else {
        println!("\nEsito: {verdict}");
    }

    let report_path = base_dir.join(format!("report-probe-{}.txt", format_utc_timestamp()));
    let report = format!(
        "DropLink UDP Probe Report\nEsito: {verdict}\nNAT locale: {nat_kind}\nPING inviati ok: {tx_ok}\nErrori send_to: {tx_err}\nPING ricevuti: {rx_ping}\nPONG ricevuti: {rx_pong}\n\nManda questo file all'altro su WhatsApp\n"
    );
    if let Err(e) = std::fs::write(&report_path, report) {
        eprintln!("Avviso: impossibile salvare report probe: {e}");
    } else {
        println!("Report probe salvato in: {}", report_path.display());
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probe_code_roundtrip() {
        let ep: SocketAddr = "203.0.113.10:54321".parse().unwrap();
        let code = encode_probe(ep).unwrap();
        assert!(code.starts_with(PROBE_PREFIX));
        let spaced = format!("  {}\n{} ", &code[..8], &code[8..]);
        assert_eq!(decode_probe(&spaced).unwrap(), ep);
    }
}
