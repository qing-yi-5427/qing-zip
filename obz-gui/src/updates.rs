//! Manual, read-only stable release lookup. Neither IPC nor release metadata
//! supplies a URL, a command line, or a filename to execute.
use semver::Version;
use serde::{Deserialize, Serialize};
use std::{
    ffi::c_void,
    ptr::{null, null_mut},
    sync::Mutex,
    time::{Duration, Instant},
};
use windows::{
    core::{w, PCWSTR},
    Win32::{
        Networking::WinHttp::*,
        UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
    },
};

const LIMIT: usize = 256 * 1024;
const NOTES_LIMIT: usize = 6000;
static CHECK: Mutex<()> = Mutex::new(());

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CheckError {
    Busy,
    Network,
    Timeout,
    RateLimit,
    Unavailable,
    InvalidResponse,
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    body: Option<String>,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
enum State {
    Update,
    Current,
    Ahead,
}

#[derive(Debug, Serialize)]
pub(crate) struct UpdateInfo {
    current: String,
    latest: String,
    state: State,
    notes: String,
}

fn compare(body: &[u8], current: &str) -> Result<UpdateInfo, CheckError> {
    use CheckError::InvalidResponse;
    if body.len() > LIMIT {
        return Err(InvalidResponse);
    }
    let release: Release = serde_json::from_slice(body).map_err(|_| InvalidResponse)?;
    if release.draft || release.prerelease {
        return Err(InvalidResponse);
    }
    compare_tag(
        &release.tag_name,
        current,
        release.body.as_deref().unwrap_or_default(),
    )
}

fn compare_tag(tag: &str, current: &str, notes: &str) -> Result<UpdateInfo, CheckError> {
    use CheckError::InvalidResponse;
    let tag = tag.strip_prefix('v').ok_or(InvalidResponse)?;
    let version = Version::parse(tag).map_err(|_| InvalidResponse)?;
    if !version.pre.is_empty() || !version.build.is_empty() {
        return Err(InvalidResponse);
    }
    let installed = Version::parse(current).map_err(|_| InvalidResponse)?;
    let state = match version.cmp_precedence(&installed) {
        std::cmp::Ordering::Greater => State::Update,
        std::cmp::Ordering::Equal => State::Current,
        std::cmp::Ordering::Less => State::Ahead,
    };
    let mut text = notes.trim().chars();
    let mut notes: String = text.by_ref().take(NOTES_LIMIT).collect();
    if text.next().is_some() {
        notes.push('…');
    }
    Ok(UpdateInfo {
        current: current.to_owned(),
        latest: tag.to_owned(),
        state,
        notes,
    })
}

// The public /releases/latest endpoint identifies the current release even
// when a shared network has exhausted the anonymous API quota. Inspect only
// its tag. Never visit or hand the returned Location to a browser.
fn page_version(location: &str, current: &str) -> Result<UpdateInfo, CheckError> {
    let tag = location
        .strip_prefix("https://github.com/qing-yi-5427/qing-zip/releases/tag/")
        .ok_or(CheckError::InvalidResponse)?;
    compare_tag(tag, current, "")
}

fn resolve(
    page: Result<UpdateInfo, CheckError>,
    api: impl FnOnce() -> Result<UpdateInfo, CheckError>,
) -> Result<UpdateInfo, CheckError> {
    let Ok(mut info) = page else {
        // A proxy may reject HEAD. Only the fixed API endpoint is tried.
        return api();
    };
    if info.state == State::Update {
        // The two endpoints can refresh at different times during a release.
        if let Ok(details) = api() {
            if details.latest == info.latest {
                info.notes = details.notes;
            }
        }
    }
    Ok(info)
}

struct Handle(*mut c_void);

impl Handle {
    fn new(handle: *mut c_void) -> Result<Self, CheckError> {
        if handle.is_null() {
            Err(CheckError::Network)
        } else {
            Ok(Self(handle))
        }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // Exactly one owner per synchronous WinHTTP handle, dropped child first.
        unsafe {
            let _ = WinHttpCloseHandle(self.0);
        }
    }
}

fn network_error(error: windows::core::Error) -> CheckError {
    if error.code() == windows::core::HRESULT::from_win32(ERROR_WINHTTP_TIMEOUT) {
        CheckError::Timeout
    } else {
        CheckError::Network
    }
}

fn validate_status(status: u32) -> Result<(), CheckError> {
    match status {
        200 => Ok(()),
        403 | 429 => Err(CheckError::RateLimit),
        404 | 500..=599 => Err(CheckError::Unavailable),
        _ => Err(CheckError::InvalidResponse),
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Source {
    Page,
    Api,
}

fn fetch(source: Source, current: &str, start: Instant) -> Result<UpdateInfo, CheckError> {
    let (host, method, path) = match source {
        Source::Page => (
            w!("github.com"),
            w!("HEAD"),
            w!("/qing-yi-5427/qing-zip/releases/latest"),
        ),
        Source::Api => (
            w!("api.github.com"),
            w!("GET"),
            w!("/repos/qing-yi-5427/qing-zip/releases/latest"),
        ),
    };
    // Synchronous on a blocking thread. No WebView network permission, access
    // token, cookies, automatic authentication, or server-directed redirects.
    unsafe {
        let session = Handle::new(WinHttpOpen(
            w!("qing-zip"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        ))?;
        WinHttpSetTimeouts(session.0, 3000, 4000, 4000, 5000).map_err(network_error)?;
        let server = Handle::new(WinHttpConnect(session.0, host, 443, 0))?;
        let request = Handle::new(WinHttpOpenRequest(
            server.0,
            method,
            path,
            PCWSTR::null(),
            PCWSTR::null(),
            null(),
            WINHTTP_FLAG_SECURE | WINHTTP_FLAG_REFRESH,
        ))?;
        let disable =
            WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_AUTHENTICATION;
        WinHttpSetOption(
            Some(request.0),
            WINHTTP_OPTION_DISABLE_FEATURE,
            Some(&disable.to_ne_bytes()),
        )
        .map_err(network_error)?;
        WinHttpSendRequest(request.0, None, None, 0, 0, 0).map_err(network_error)?;
        WinHttpReceiveResponse(request.0, null_mut()).map_err(network_error)?;
        let mut status = 0u32;
        let mut size = std::mem::size_of_val(&status) as u32;
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&raw mut status).cast()),
            &mut size,
            null_mut(),
        )
        .map_err(network_error)?;
        if source == Source::Page {
            if status != 302 {
                validate_status(status)?;
                return Err(CheckError::InvalidResponse);
            }
            let mut location = [0u16; 512];
            let mut bytes = std::mem::size_of_val(&location) as u32;
            WinHttpQueryHeaders(
                request.0,
                WINHTTP_QUERY_LOCATION,
                PCWSTR::null(),
                Some(location.as_mut_ptr().cast()),
                &mut bytes,
                null_mut(),
            )
            .map_err(|_| CheckError::InvalidResponse)?;
            let value = location
                .get(..bytes as usize / 2)
                .ok_or(CheckError::InvalidResponse)?;
            let url = String::from_utf16(value).map_err(|_| CheckError::InvalidResponse)?;
            return page_version(&url, current);
        }
        validate_status(status)?;
        let mut data = Vec::new();
        let mut block = [0u8; 8192];
        loop {
            if start.elapsed() > Duration::from_secs(15) {
                return Err(CheckError::Timeout);
            }
            let mut count = 0;
            WinHttpReadData(
                request.0,
                block.as_mut_ptr().cast(),
                block.len() as u32,
                &mut count,
            )
            .map_err(network_error)?;
            if count == 0 {
                return compare(&data, current);
            }
            if data.len() + count as usize > LIMIT {
                return Err(CheckError::InvalidResponse);
            }
            data.extend_from_slice(&block[..count as usize]);
        }
    }
}

#[tauri::command]
pub(crate) async fn check_for_updates() -> Result<UpdateInfo, CheckError> {
    tauri::async_runtime::spawn_blocking(|| {
        let _guard = CHECK.try_lock().map_err(|_| CheckError::Busy)?;
        let current = env!("CARGO_PKG_VERSION");
        let start = Instant::now();
        resolve(fetch(Source::Page, current, start), || {
            if start.elapsed() > Duration::from_secs(8) {
                return Err(CheckError::Timeout);
            }
            fetch(Source::Api, current, start)
        })
    })
    .await
    .map_err(|_| CheckError::Unavailable)?
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Page {
    Releases,
    Website,
}

#[tauri::command]
pub(crate) fn open_update_page(page: Page) -> Result<(), String> {
    let link = match page {
        Page::Releases => w!("https://github.com/qing-yi-5427/qing-zip/releases/latest"),
        Page::Website => w!("https://qingzip.qyvega.top/"),
    };
    let result = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            link,
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if result.0 as isize <= 32 {
        return Err("无法启动默认浏览器，请访问 https://qingzip.qyvega.top/ 。".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture(tag: &str) -> serde_json::Value {
        serde_json::json!({"tag_name":tag,"draft":false,"prerelease":false,
            "html_url":"https://example.invalid/", "body":"升级说明"})
    }

    #[test]
    fn public_page_preserves_the_result_without_using_an_api_quota_for_current_builds() {
        let url = "https://github.com/qing-yi-5427/qing-zip/releases/tag/v0.18.0";
        for current in ["0.18.0", "0.19.0"] {
            let info = resolve(page_version(url, current), || panic!("unneeded API call")).unwrap();
            assert_eq!(info.latest, "0.18.0");
        }
        for error in [
            CheckError::RateLimit,
            CheckError::Network,
            CheckError::Timeout,
        ] {
            let info = resolve(page_version(url, "0.17.0"), || Err(error)).unwrap();
            assert_eq!(info.state, State::Update);
            assert_eq!(info.latest, "0.18.0");
            assert!(info.notes.is_empty());
        }
    }

    #[test]
    fn only_our_canonical_tag_is_parsed_and_release_notes_must_match() {
        let url = "https://github.com/qing-yi-5427/qing-zip/releases/tag/v0.18.0";
        for wrong in [
            url.replace("github.com", "github.com.example.org"),
            url.replace("https:", "http:"),
            url.replace("qing-zip", "other-project"),
            format!("{url}?next=example"),
            format!("{url}/file"),
            format!("{url}-rc.1"),
        ] {
            assert_eq!(
                page_version(&wrong, "0.17.0").unwrap_err(),
                CheckError::InvalidResponse
            );
        }
        let api = || compare(fixture("v0.18.0").to_string().as_bytes(), "0.17.0");
        let current = || page_version(url, "0.17.0");
        assert_eq!(resolve(current(), api).unwrap().notes, "升级说明");
        assert_eq!(
            resolve(Err(CheckError::Network), api).unwrap().notes,
            "升级说明"
        );
        let stale = || compare(fixture("v0.17.0").to_string().as_bytes(), "0.17.0");
        assert!(resolve(current(), stale).unwrap().notes.is_empty());
        assert_eq!(
            resolve(Err(CheckError::Network), || Err(CheckError::RateLimit)).unwrap_err(),
            CheckError::RateLimit
        );
    }

    #[test]
    fn versions_are_numeric_and_only_stable_releases_are_offered() {
        for (latest, current, expected) in [
            ("v0.18.0", "0.9.12", State::Update),
            ("v1.0.0", "0.99.99", State::Update),
            ("v0.18.10", "0.18.9", State::Update),
            ("v0.18.0", "0.18.0-rc.1", State::Update),
            ("v0.18.0", "0.18.0+local", State::Current),
            ("v0.18.0", "0.18.0", State::Current),
            ("v0.17.0", "0.18.0", State::Ahead),
        ] {
            let result = compare(fixture(latest).to_string().as_bytes(), current).unwrap();
            assert_eq!(result.state, expected);
            assert_eq!(result.notes, "升级说明");
            assert_eq!(result.latest, &latest[1..]);
            assert_eq!(result.current, current);
        }
        for flag in ["prerelease", "draft"] {
            let mut v = fixture("v1.0.0");
            v[flag] = true.into();
            assert_eq!(
                compare(v.to_string().as_bytes(), "0.1.0").unwrap_err(),
                CheckError::InvalidResponse
            );
        }
    }

    #[test]
    fn no_metadata_url_redirect_or_malformed_version_can_be_used() {
        for tag in [
            "v1.0",
            "v1.0.0-beta",
            "v1.2.3+test",
            "v2.0.0?file=other",
            "v01.0.0",
            "1.0.0",
            "",
        ] {
            assert!(compare(fixture(tag).to_string().as_bytes(), "0.1.0").is_err());
        }
        for raw in [b"{}".as_slice(), b"not json", &vec![b' '; LIMIT + 1]] {
            assert!(compare(raw, "0.1.0").is_err());
        }
        assert!(serde_json::from_str::<Page>(r#""https://example.invalid/""#).is_err());
        assert!(serde_json::from_str::<Page>(r#""releases""#).is_ok());
        assert_eq!(validate_status(302), Err(CheckError::InvalidResponse));
        assert_eq!(validate_status(403), Err(CheckError::RateLimit));
        assert_eq!(validate_status(429), Err(CheckError::RateLimit));
        assert_eq!(validate_status(503), Err(CheckError::Unavailable));
    }

    #[test]
    fn notes_are_optional_and_bounded_at_character_boundaries() {
        let mut data = fixture("v1.2.3");
        data["body"] = serde_json::Value::Null;
        assert!(compare(data.to_string().as_bytes(), "0.1.0")
            .unwrap()
            .notes
            .is_empty());
        data["body"] = "好".repeat(NOTES_LIMIT + 1).into();
        let notes = compare(data.to_string().as_bytes(), "0.1.0").unwrap().notes;
        assert_eq!(notes.chars().count(), NOTES_LIMIT + 1);
        assert!(notes.ends_with('…'));
    }
}
