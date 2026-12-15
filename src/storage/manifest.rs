use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const MANIFEST_VERSION: u8 = 1;
pub const MAX_INTERRUPTED_ITEMS: usize = 3;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PendingIncoming {
    pub final_path: String,
    pub sanitized_name: String,
    pub downloaded_bytes: u64,
    pub total_size: u64,
    pub modified_unix: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct InterruptedSend {
    pub file_path: String,
    pub file_name: String,
    pub total_size: u64,
    pub sent_bytes: u64,
    pub updated_unix: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct InterruptedTransfers {
    pub incoming: Vec<PendingIncoming>,
    pub outgoing: Vec<InterruptedSend>,
}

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

pub fn current_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn list_pending_incoming(out_dir: &Path, limit: usize) -> Vec<PendingIncoming> {
    let Ok(entries) = fs::read_dir(out_dir) else {
        return Vec::new();
    };
    let mut items = Vec::new();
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
        let Ok(meta) = fs::metadata(&part) else {
            continue;
        };
        if meta.len() == 0 {
            continue;
        }
        let modified_unix = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let downloaded_bytes = meta.len().min(m.total_size);
        items.push(PendingIncoming {
            final_path: final_path.to_string_lossy().to_string(),
            sanitized_name: m.sanitized_name,
            downloaded_bytes,
            total_size: m.total_size,
            modified_unix,
        });
    }
    items.sort_by(|a, b| b.modified_unix.cmp(&a.modified_unix));
    items.truncate(limit);
    items
}

pub fn delete_pending_incoming(out_dir: &Path, final_path: &Path) -> std::io::Result<()> {
    let Some(file_name) = final_path.file_name() else {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "Invalid partial file path",
        ));
    };
    let safe_final = out_dir.join(file_name);
    for target in [super::part_path(&safe_final), manifest_path(&safe_final)] {
        match fs::remove_file(&target) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

fn interrupted_sends_path(data_dir: &Path) -> PathBuf {
    data_dir.join("interrupted_sends.json")
}

fn save_interrupted_sends(data_dir: &Path, list: &[InterruptedSend]) {
    if fs::create_dir_all(data_dir).is_err() {
        return;
    }
    if let Ok(json) = serde_json::to_vec_pretty(list) {
        let _ = fs::write(interrupted_sends_path(data_dir), json);
    }
}

pub fn load_interrupted_sends(data_dir: &Path) -> Vec<InterruptedSend> {
    let Ok(raw) = fs::read(interrupted_sends_path(data_dir)) else {
        return Vec::new();
    };
    let Ok(mut list) = serde_json::from_slice::<Vec<InterruptedSend>>(&raw) else {
        return Vec::new();
    };
    list.sort_by(|a, b| b.updated_unix.cmp(&a.updated_unix));
    list.truncate(MAX_INTERRUPTED_ITEMS);
    list
}

pub fn record_interrupted_send(data_dir: &Path, entry: InterruptedSend) {
    let mut list = load_interrupted_sends(data_dir);
    list.retain(|e| e.file_path != entry.file_path);
    list.push(entry);
    list.sort_by(|a, b| b.updated_unix.cmp(&a.updated_unix));
    list.truncate(MAX_INTERRUPTED_ITEMS);
    save_interrupted_sends(data_dir, &list);
}

pub fn remove_interrupted_send(data_dir: &Path, file_path: &str) -> bool {
    let mut list = load_interrupted_sends(data_dir);
    let before = list.len();
    list.retain(|e| e.file_path != file_path);
    if list.len() != before {
        save_interrupted_sends(data_dir, &list);
        true
    } else {
        false
    }
}

pub fn load_interrupted_transfers(data_dir: &Path, download_dir: &Path) -> InterruptedTransfers {
    InterruptedTransfers {
        incoming: list_pending_incoming(download_dir, MAX_INTERRUPTED_ITEMS),
        outgoing: load_interrupted_sends(data_dir),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn temp_test_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pearlink_{name}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn list_pending_incoming_orders_newest_and_ignores_orphans() {
        let dir = temp_test_dir("pending_list");

        // Orphan manifest without .part must be ignored
        let orphan_final = dir.join("orphan.bin");
        save_manifest(
            &manifest_path(&orphan_final),
            &TransferManifest {
                version: MANIFEST_VERSION,
                sanitized_name: "orphan.bin".to_string(),
                total_size: 1000,
                chunk_size: 256,
                quick_sig: "sig0".to_string(),
                chunks_done: 1,
            },
        )
        .unwrap();

        for idx in 1..=4u64 {
            let name = format!("file_{idx}.bin");
            let final_p = dir.join(&name);
            let part_p = crate::storage::part_path(&final_p);
            fs::write(&part_p, vec![1u8; (idx * 100) as usize]).unwrap();
            let file = fs::OpenOptions::new().write(true).open(&part_p).unwrap();
            let _ = file.set_modified(UNIX_EPOCH + Duration::from_secs(1_700_000_000 + idx * 10));
            save_manifest(
                &manifest_path(&final_p),
                &TransferManifest {
                    version: MANIFEST_VERSION,
                    sanitized_name: name,
                    total_size: 1000,
                    chunk_size: 256,
                    quick_sig: format!("sig{idx}"),
                    chunks_done: idx,
                },
            )
            .unwrap();
        }

        let listed = list_pending_incoming(&dir, MAX_INTERRUPTED_ITEMS);
        assert_eq!(listed.len(), 3);
        assert_eq!(listed[0].sanitized_name, "file_4.bin");
        assert_eq!(listed[1].sanitized_name, "file_3.bin");
        assert_eq!(listed[2].sanitized_name, "file_2.bin");
        assert_eq!(listed[0].downloaded_bytes, 400);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn delete_pending_incoming_removes_pair_and_blocks_traversal() {
        let root = temp_test_dir("pending_del");
        let out_dir = root.join("downloads");
        let outside_dir = root.join("outside");
        fs::create_dir_all(&out_dir).unwrap();
        fs::create_dir_all(&outside_dir).unwrap();

        let local_final = out_dir.join("video.mp4");
        fs::write(crate::storage::part_path(&local_final), b"partial").unwrap();
        save_manifest(
            &manifest_path(&local_final),
            &TransferManifest {
                version: MANIFEST_VERSION,
                sanitized_name: "video.mp4".to_string(),
                total_size: 100,
                chunk_size: 64,
                quick_sig: "sig".to_string(),
                chunks_done: 1,
            },
        )
        .unwrap();

        delete_pending_incoming(&out_dir, &local_final).unwrap();
        assert!(!crate::storage::part_path(&local_final).exists());
        assert!(!manifest_path(&local_final).exists());

        // Traversal attempt must not touch outside files
        let outside_file = outside_dir.join("secret.mp4");
        let outside_part = crate::storage::part_path(&outside_file);
        fs::write(&outside_part, b"keep").unwrap();
        let traversal = out_dir.join("../outside/secret.mp4");
        delete_pending_incoming(&out_dir, &traversal).unwrap();
        assert!(outside_part.exists());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn interrupted_sends_deduplicates_caps_at_three_and_removes() {
        let data_dir = temp_test_dir("interrupted_sends");
        for i in 1..=4u64 {
            record_interrupted_send(
                &data_dir,
                InterruptedSend {
                    file_path: format!("/tmp/f{i}.bin"),
                    file_name: format!("f{i}.bin"),
                    total_size: 1000,
                    sent_bytes: i * 100,
                    updated_unix: i * 10,
                },
            );
        }

        // Re-record f2 with newer timestamp: should deduplicate and move to top
        record_interrupted_send(
            &data_dir,
            InterruptedSend {
                file_path: "/tmp/f2.bin".to_string(),
                file_name: "f2.bin".to_string(),
                total_size: 1000,
                sent_bytes: 550,
                updated_unix: 99,
            },
        );

        let loaded = load_interrupted_sends(&data_dir);
        assert_eq!(loaded.len(), 3);
        assert_eq!(loaded[0].file_name, "f2.bin");
        assert_eq!(loaded[0].sent_bytes, 550);
        assert_eq!(loaded[1].file_name, "f4.bin");
        assert_eq!(loaded[2].file_name, "f3.bin");

        assert!(remove_interrupted_send(&data_dir, "/tmp/f4.bin"));
        assert!(!remove_interrupted_send(&data_dir, "/tmp/nonexistent.bin"));
        let after = load_interrupted_sends(&data_dir);
        assert_eq!(after.len(), 2);

        let _ = fs::remove_dir_all(&data_dir);
    }
}
