use std::path::{Path, PathBuf};

const RESERVED_WINDOWS_NAMES: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

pub fn sanitize_filename(raw: &str) -> String {
    // Take basename across both Unix and Windows separators to block traversal.
    let base = raw
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .trim();

    let mut cleaned: String = base
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
                '_'
            } else {
                c
            }
        })
        .collect();

    cleaned = cleaned.trim_matches(|c: char| c == ' ' || c == '.').to_string();

    if cleaned.is_empty() || cleaned == "." || cleaned == ".." {
        return "file_ricevuto.bin".to_string();
    }

    let stem_upper = cleaned
        .split('.')
        .next()
        .unwrap_or("")
        .to_ascii_uppercase();
    if RESERVED_WINDOWS_NAMES.contains(&stem_upper.as_str()) {
        cleaned = format!("_{cleaned}");
    }

    if cleaned.len() > 180 {
        cleaned.truncate(180);
    }

    cleaned
}

pub fn unique_dest_path(dir: &Path, sanitized_name: &str) -> PathBuf {
    let candidate = dir.join(sanitized_name);
    if !candidate.exists() && !part_path(&candidate).exists() {
        return candidate;
    }

    let path = Path::new(sanitized_name);
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("file");
    let ext = path.extension().and_then(|s| s.to_str());

    for idx in 1u32..10_000 {
        let numbered = match ext {
            Some(e) if !e.is_empty() => format!("{stem} ({idx}).{e}"),
            _ => format!("{stem} ({idx})"),
        };
        let p = dir.join(&numbered);
        if !p.exists() && !part_path(&p).exists() {
            return p;
        }
    }

    dir.join(format!("{stem}_extra"))
}

pub fn part_path(final_path: &Path) -> PathBuf {
    let mut os = final_path.as_os_str().to_os_string();
    os.push(".part");
    PathBuf::from(os)
}

pub fn available_disk_bytes(dir: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;

    let mut wide: Vec<u16> = dir.as_os_str().encode_wide().collect();
    wide.push(0);
    let mut free_available: u64 = 0;
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &mut free_available,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    if ok != 0 {
        Some(free_available)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn blocks_path_traversal_and_invalid_chars() {
        assert_eq!(sanitize_filename("../../Windows/System32/cmd.exe"), "cmd.exe");
        assert_eq!(sanitize_filename(r"C:\evil\a<b>c:d?.txt"), "a_b_c_d_.txt");
        assert_eq!(sanitize_filename(".."), "file_ricevuto.bin");
    }

    #[test]
    fn escapes_reserved_windows_names() {
        assert_eq!(sanitize_filename("CON"), "_CON");
        assert_eq!(sanitize_filename("nul.txt"), "_nul.txt");
        assert_eq!(sanitize_filename("COM1.log"), "_COM1.log");
    }

    #[test]
    fn deduplicates_existing_files() {
        let dir = std::env::temp_dir().join(format!("droplink_sanitize_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let p0 = unique_dest_path(&dir, "prova.bin");
        assert_eq!(p0.file_name().unwrap().to_str().unwrap(), "prova.bin");
        fs::write(&p0, b"x").unwrap();

        let p1 = unique_dest_path(&dir, "prova.bin");
        assert_eq!(p1.file_name().unwrap().to_str().unwrap(), "prova (1).bin");
        fs::write(part_path(&p1), b"y").unwrap();

        let p2 = unique_dest_path(&dir, "prova.bin");
        assert_eq!(p2.file_name().unwrap().to_str().unwrap(), "prova (2).bin");

        let _ = fs::remove_dir_all(&dir);
    }
}
