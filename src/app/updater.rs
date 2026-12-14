pub const GITHUB_REPO_URL: &str = "https://github.com/Ritolino/PearLink";
pub const GITHUB_RELEASES_URL: &str = "https://github.com/Ritolino/PearLink/releases/latest";

#[derive(Debug, Clone)]
pub enum UpdateCheckState {
    Idle,
    Checking,
    UpToDate(String),
    Available { version: String, url: String },
    Message(String),
}

/// Checks GitHub Releases API once on explicit user action.
/// Never called automatically.
pub fn check_github_latest_release(current_version: &str) -> UpdateCheckState {
    match fetch_latest_tag() {
        Ok(Some(tag)) => {
            let clean = tag.trim().trim_start_matches('v').to_string();
            if is_newer(&clean, current_version) {
                UpdateCheckState::Available {
                    version: tag,
                    url: GITHUB_RELEASES_URL.to_string(),
                }
            } else {
                UpdateCheckState::UpToDate(format!("v{current_version}"))
            }
        }
        Ok(None) => UpdateCheckState::Message(format!(
            "No releases published on GitHub yet (current: v{current_version})."
        )),
        Err(err) => UpdateCheckState::Message(err),
    }
}

fn is_newer(remote: &str, local: &str) -> bool {
    let parse = |s: &str| -> (u64, u64, u64) {
        let mut parts = s.split('.').map(|p| p.parse::<u64>().unwrap_or(0));
        (
            parts.next().unwrap_or(0),
            parts.next().unwrap_or(0),
            parts.next().unwrap_or(0),
        )
    };
    parse(remote) > parse(local)
}

#[cfg(target_os = "windows")]
fn fetch_latest_tag() -> Result<Option<String>, String> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Networking::WinHttp::{
        WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable,
        WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
        WINHTTP_ACCESS_TYPE_DEFAULT_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_QUERY_FLAG_NUMBER,
        WINHTTP_QUERY_STATUS_CODE,
    };

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    unsafe {
        let ua = wide("PearLink-Updater/1.0");
        let session = WinHttpOpen(
            ua.as_ptr(),
            WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
            null(),
            null(),
            0,
        );
        if session.is_null() {
            return Err("Unable to initialize network request.".to_string());
        }

        let host = wide("api.github.com");
        let conn = WinHttpConnect(session, host.as_ptr(), 443, 0);
        if conn.is_null() {
            WinHttpCloseHandle(session);
            return Err("Unable to connect to GitHub.".to_string());
        }

        let verb = wide("GET");
        let path = wide("/repos/Ritolino/PearLink/releases/latest");
        let req = WinHttpOpenRequest(
            conn,
            verb.as_ptr(),
            path.as_ptr(),
            null(),
            null(),
            null(),
            WINHTTP_FLAG_SECURE,
        );
        if req.is_null() {
            WinHttpCloseHandle(conn);
            WinHttpCloseHandle(session);
            return Err("Unable to create GitHub request.".to_string());
        }

        let headers = wide("Accept: application/vnd.github+json\r\n");
        let ok = WinHttpSendRequest(req, headers.as_ptr(), u32::MAX, null_mut(), 0, 0, 0) != 0
            && WinHttpReceiveResponse(req, null_mut()) != 0;
        if !ok {
            WinHttpCloseHandle(req);
            WinHttpCloseHandle(conn);
            WinHttpCloseHandle(session);
            return Err("Unable to reach GitHub. Check your internet connection.".to_string());
        }

        let mut status: u32 = 0;
        let mut status_len: u32 = std::mem::size_of::<u32>() as u32;
        WinHttpQueryHeaders(
            req,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            &mut status as *mut u32 as *mut _,
            &mut status_len,
            null_mut(),
        );

        if status == 404 {
            WinHttpCloseHandle(req);
            WinHttpCloseHandle(conn);
            WinHttpCloseHandle(session);
            return Ok(None);
        }
        if status != 200 {
            WinHttpCloseHandle(req);
            WinHttpCloseHandle(conn);
            WinHttpCloseHandle(session);
            return Err(format!("GitHub returned status {status}."));
        }

        let mut body = Vec::new();
        loop {
            let mut avail: u32 = 0;
            if WinHttpQueryDataAvailable(req, &mut avail) == 0 || avail == 0 {
                break;
            }
            let mut buf = vec![0u8; avail.min(16384) as usize];
            let mut read: u32 = 0;
            if WinHttpReadData(req, buf.as_mut_ptr() as *mut _, buf.len() as u32, &mut read) == 0
                || read == 0
            {
                break;
            }
            body.extend_from_slice(&buf[..read as usize]);
            if body.len() > 256 * 1024 {
                break;
            }
        }

        WinHttpCloseHandle(req);
        WinHttpCloseHandle(conn);
        WinHttpCloseHandle(session);

        let json: serde_json::Value =
            serde_json::from_slice(&body).map_err(|_| "Invalid GitHub response.".to_string())?;
        Ok(json
            .get("tag_name")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string()))
    }
}

#[cfg(not(target_os = "windows"))]
fn fetch_latest_tag() -> Result<Option<String>, String> {
    Err("Manual update check is currently supported on Windows.".to_string())
}
