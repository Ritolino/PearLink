use anyhow::Result;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Default)]
pub struct CandidateCounts {
    pub host: usize,
    pub srflx: usize,
    pub prflx: usize,
    pub relay: usize,
}

impl CandidateCounts {
    pub fn from_sdp(sdp: &str) -> Self {
        let mut out = Self::default();
        for line in sdp.lines().map(str::trim) {
            if !line.starts_with("a=candidate:") {
                continue;
            }
            let tokens: Vec<&str> = line.split_whitespace().collect();
            for pair in tokens.windows(2) {
                if pair[0] == "typ" {
                    match pair[1] {
                        "host" => out.host += 1,
                        "srflx" => out.srflx += 1,
                        "prflx" => out.prflx += 1,
                        "relay" => out.relay += 1,
                        _ => {}
                    }
                    break;
                }
            }
        }
        out
    }

    pub fn format_summary(&self) -> String {
        format!(
            "host={}, srflx={}, relay={}{}",
            self.host,
            self.srflx,
            self.relay,
            if self.prflx > 0 {
                format!(", prflx={}", self.prflx)
            } else {
                String::new()
            }
        )
    }
}

#[derive(Debug, Clone)]
pub struct ReportData {
    pub role: &'static str, // "invio" | "ricezione"
    pub engine: String,
    pub ice_gather_secs: Option<f64>,
    pub offer_len: Option<usize>,
    pub answer_len: Option<usize>,
    pub local_candidates: CandidateCounts,
    pub remote_candidates: CandidateCounts,
    pub selected_pair_type: String,
    pub ice_final_state: String,
    pub error: Option<String>,
    pub transfer_kind: String,
    pub total_bytes: u64,
    pub duration_secs: Option<f64>,
    pub avg_mb_per_sec: Option<f64>,
    pub hash_status: String,
}

pub fn process_metrics() -> (f64, f64) {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};

    let handle = unsafe { GetCurrentProcess() };
    let mut mem = PROCESS_MEMORY_COUNTERS::default();
    mem.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
    let peak_mb = unsafe {
        if K32GetProcessMemoryInfo(handle, &mut mem, mem.cb) != 0 {
            mem.PeakWorkingSetSize as f64 / (1024.0 * 1024.0)
        } else {
            0.0
        }
    };

    let mut creation = FILETIME::default();
    let mut exit = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    let cpu_secs = unsafe {
        if GetProcessTimes(handle, &mut creation, &mut exit, &mut kernel, &mut user) != 0 {
            let k = ((kernel.dwHighDateTime as u64) << 32) | (kernel.dwLowDateTime as u64);
            let u = ((user.dwHighDateTime as u64) << 32) | (user.dwLowDateTime as u64);
            (k + u) as f64 / 10_000_000.0
        } else {
            0.0
        }
    };

    (peak_mb, cpu_secs)
}

pub(crate) fn format_utc_timestamp() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    // Civil date from unix days (Howard Hinnant algorithm) - no external chrono crate needed.
    let days = (secs / 86_400) as i64;
    let sod = secs % 86_400;
    let hh = sod / 3_600;
    let mm = (sod % 3_600) / 60;
    let ss = sod % 60;

    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + if m <= 2 { 1 } else { 0 };

    format!("{year:04}{m:02}{d:02}-{hh:02}{mm:02}{ss:02}")
}

pub fn write_report(dir: &Path, data: &ReportData) -> Result<PathBuf> {
    let (peak_ram_mb, cpu_secs) = process_metrics();
    let exe_size_mb = std::env::current_exe()
        .ok()
        .and_then(|p| std::fs::metadata(p).ok())
        .map(|m| m.len() as f64 / (1024.0 * 1024.0))
        .unwrap_or(0.0);

    let ts = format_utc_timestamp();
    let filename = format!("report-{}-{ts}.txt", data.role);
    let path = dir.join(filename);

    let mut out = String::new();
    writeln!(out, "DropLink Spike Report")?;
    writeln!(out, "Versione spike: {}", env!("CARGO_PKG_VERSION"))?;
    writeln!(out, "Motore: {}", data.engine)?;
    writeln!(out, "Ruolo: {}", data.role)?;
    writeln!(
        out,
        "Tempo raccolta ICE: {}",
        data.ice_gather_secs
            .map(|s| format!("{s:.2} s"))
            .unwrap_or_else(|| "n/d".to_string())
    )?;
    writeln!(
        out,
        "Lunghezza codice connessione: {}",
        data.offer_len
            .map(|n| format!("{n} caratteri"))
            .unwrap_or_else(|| "n/d".to_string())
    )?;
    writeln!(
        out,
        "Lunghezza codice risposta: {}",
        data.answer_len
            .map(|n| format!("{n} caratteri"))
            .unwrap_or_else(|| "n/d".to_string())
    )?;
    writeln!(out, "Candidati locali: {}", data.local_candidates.format_summary())?;
    writeln!(out, "Candidati remoti: {}", data.remote_candidates.format_summary())?;
    writeln!(out, "Tipo coppia selezionata: {}", data.selected_pair_type)?;
    writeln!(out, "Stato finale ICE/connessione: {}", data.ice_final_state)?;
    writeln!(
        out,
        "Errore: {}",
        data.error.as_deref().unwrap_or("nessuno")
    )?;
    writeln!(out, "Test: {}", data.transfer_kind)?;
    writeln!(
        out,
        "Dimensione totale: {} byte ({:.2} MB)",
        data.total_bytes,
        data.total_bytes as f64 / (1024.0 * 1024.0)
    )?;
    writeln!(
        out,
        "Durata trasferimento: {}",
        data.duration_secs
            .map(|s| format!("{s:.2} s"))
            .unwrap_or_else(|| "n/d".to_string())
    )?;
    writeln!(
        out,
        "Velocita media: {}",
        data.avg_mb_per_sec
            .map(|v| format!("{v:.2} MB/s"))
            .unwrap_or_else(|| "n/d".to_string())
    )?;
    writeln!(out, "RAM di picco: {peak_ram_mb:.2} MB")?;
    writeln!(out, "Tempo CPU (kernel+user): {cpu_secs:.2} s")?;
    writeln!(out, "Dimensione exe: {exe_size_mb:.2} MB")?;
    writeln!(out, "Esito hash SHA-256: {}", data.hash_status)?;
    writeln!(out)?;
    writeln!(out, "Manda questo file all'altro su WhatsApp")?;

    std::fs::write(&path, out)?;
    Ok(path)
}
