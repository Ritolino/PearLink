use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

pub const MANIFEST_VERSION: u8 = 1;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TransferManifest {
    pub version: u8,
    pub sanitized_name: String,
    pub total_size: u64,
    pub chunk_size: usize,
    pub quick_sig: String,
    pub chunks_done: u64,
}

pub fn manifest_path(final_path: &Path) -> PathBuf {
    let mut os = final_path.as_os_str().to_os_string();
    os.push(".part.manifest");
    PathBuf::from(os)
}

/// Computes a fast deterministic signature from file name, size, and head/tail 64 KiB
/// so resuming never mixes up two different files that happen to share a name.
pub fn compute_quick_sig(path: &Path, name: &str, total_size: u64) -> std::io::Result<String> {
    let mut file = fs::File::open(path)?;
    let mut hasher = Sha256::new();
    hasher.update(name.as_bytes());
    hasher.update(total_size.to_le_bytes());

    let mut buf = vec![0u8; 64 * 1024];
    let head_len = (total_size as usize).min(buf.len());
    if head_len > 0 {
        file.read_exact(&mut buf[..head_len])?;
        hasher.update(&buf[..head_len]);
    }
    if total_size > (64 * 1024) as u64 {
        let tail_start = total_size - (64 * 1024) as u64;
        file.seek(SeekFrom::Start(tail_start))?;
        file.read_exact(&mut buf)?;
        hasher.update(&buf);
    }
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(hex, "{b:02x}");
    }
    Ok(hex)
}

pub fn save_manifest(path: &Path, manifest: &TransferManifest) -> std::io::Result<()> {
    let json = serde_json::to_vec(manifest)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    fs::write(path, json)
}

pub async fn save_manifest_async(path: &Path, manifest: &TransferManifest) -> std::io::Result<()> {
    let json = serde_json::to_vec(manifest)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    tokio::fs::write(path, json).await
}

pub fn load_manifest(path: &Path) -> Option<TransferManifest> {
    let raw = fs::read(path).ok()?;
    let m: TransferManifest = serde_json::from_slice(&raw).ok()?;
    if m.version == MANIFEST_VERSION && m.chunk_size > 0 {
        Some(m)
    } else {
        None
    }
}

/// Inspects `out_dir` for a matching `.part` + `.part.manifest` for the incoming file
/// and validates the actual on-disk `.part` length against `chunks_done`.
pub fn find_resumable_dest(
    out_dir: &Path,
    sanitized_name: &str,
    total_size: u64,
    chunk_size: usize,
    quick_sig: &str,
) -> Option<(PathBuf, u64)> {
    let entries = fs::read_dir(out_dir).ok()?;
    for entry in entries.flatten() {
        let mpath = entry.path();
        let Some(fname) = mpath.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        let Some(base_name) = fname.strip_suffix(".part.manifest") else {
            continue;
        };
        let final_path = out_dir.join(base_name);
        let part = super::part_path(&final_path);
        let Some(m) = load_manifest(&mpath) else {
            continue;
        };
        if m.sanitized_name != sanitized_name
            || m.total_size != total_size
            || m.chunk_size != chunk_size
            || m.quick_sig != quick_sig
        {
            continue;
        }
        let Ok(meta) = fs::metadata(&part) else {
            continue;
        };
        let actual_chunks = meta.len() / (chunk_size as u64);
        let safe_chunks = m.chunks_done.min(actual_chunks);
        let safe_offset = safe_chunks.saturating_mul(chunk_size as u64);
        if safe_offset > 0 && safe_offset < total_size {
            return Some((final_path, safe_offset));
        }
    }
    None
}
