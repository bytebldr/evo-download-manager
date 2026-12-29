mod check;
mod install;
mod launch;

pub use check::check_for_updates;
pub use install::install_update;
pub use launch::{launch_installer_detached, launch_installer_windows, open_installer_folder};

use std::io::Write;
use std::path::PathBuf;

static LATEST_INSTALLER_PATH: std::sync::RwLock<Option<PathBuf>> = std::sync::RwLock::new(None);

pub fn set_latest_installer_path(path: PathBuf) {
    if let Ok(mut lock) = LATEST_INSTALLER_PATH.write() {
        *lock = Some(path);
    }
}

pub fn get_latest_installer_path() -> Option<PathBuf> {
    if let Ok(lock) = LATEST_INSTALLER_PATH.read() {
        if let Some(ref p) = *lock {
            if p.exists() {
                return Some(p.clone());
            }
        }
    }
    None
}

pub fn get_update_dir() -> PathBuf {
    match std::env::var("LOCALAPPDATA") {
        Ok(dir) => PathBuf::from(dir).join("EDM").join("updates"),
        Err(_) => match std::env::var("APPDATA") {
            Ok(dir) => PathBuf::from(dir).join("EDM").join("updates"),
            Err(_) => std::env::temp_dir().join("EDM").join("updates"),
        },
    }
}

pub fn kill_zombie_update_processes() {
    append_update_log("Sweeping and terminating zombie update processes...");

    #[cfg(windows)]
    {
        if let Ok(terminated) =
            crate::os::terminate_processes_by_name(&["edm_update_installer.exe", "edm_setup.exe"])
        {
            for (name, pid) in terminated {
                append_update_log(&format!(
                    "Terminated zombie update process: {} (PID: {})",
                    name, pid
                ));
            }
        }

        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        let _ = std::process::Command::new("taskkill")
            .args([
                "/F",
                "/IM",
                "EDM_Update_Installer.exe",
                "/IM",
                "EDM_Setup.exe",
                "/T",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output();

        std::thread::sleep(std::time::Duration::from_millis(150));
    }
}

pub(super) fn append_update_log(message: &str) {
    let log_dir = match std::env::var("LOCALAPPDATA") {
        Ok(dir) => PathBuf::from(dir).join("EDM").join("logs"),
        Err(_) => match std::env::var("APPDATA") {
            Ok(dir) => PathBuf::from(dir).join("EDM").join("logs"),
            Err(_) => std::env::temp_dir().join("EDM").join("logs"),
        },
    };
    let _ = std::fs::create_dir_all(&log_dir);
    let log_file = log_dir.join("update.log");

    let timestamp = chrono::Local::now().format("%Y-%m-%d %H:%M:%S%.3f");
    let line = format!("[{}] {}\n", timestamp, message);

    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_file)
    {
        let _ = f.write_all(line.as_bytes());
    }
}

pub(super) fn build_update_client(
    user_agent: &str,
    timeout: std::time::Duration,
) -> Result<reqwest::Client, String> {
    let redirect_policy = reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() >= 10 {
            return attempt.error("Too many redirects");
        }
        if attempt.url().scheme() != "https" {
            return attempt.error("Blocked non-HTTPS update redirect");
        }
        if let Some(prev) = attempt.previous().last() {
            if let Err(err) =
                edm_core::security::validate_redirect_target(prev, attempt.url(), false)
            {
                return attempt.error(err);
            }
        }
        attempt.follow()
    });
    reqwest::Client::builder()
        .user_agent(user_agent)
        .timeout(timeout)
        .redirect(redirect_policy)
        .dns_resolver(std::sync::Arc::new(edm_core::security::SafeDnsResolver {
            allow_loopback: false,
        }))
        .build()
        .map_err(|e| format!("HTTP client error: {}", e))
}

pub(super) fn extract_version_from_release_url(url: &str) -> Option<String> {
    let rest =
        url.strip_prefix("https://github.com/bytebldr/evo-download-manager/releases/download/")?;
    let (tag, asset) = rest.split_once('/')?;
    if tag.is_empty() || asset.is_empty() {
        return None;
    }
    let clean = tag.trim_start_matches('v').trim_start_matches('V');
    parse_version(clean).map(|_| clean.to_string())
}

pub fn parse_version(v: &str) -> Option<(u64, u64, u64)> {
    let clean = v.trim().trim_start_matches('v').trim_start_matches('V');
    let mut parts = clean.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch = parts.next()?.split(['-', '+']).next()?.parse().ok()?;
    Some((major, minor, patch))
}

fn parse_prerelease(v: &str) -> Option<&str> {
    let clean = v.trim().trim_start_matches('v').trim_start_matches('V');
    let no_build = clean.split('+').next()?;
    let (_, pre) = no_build.split_once('-')?;
    if pre.is_empty() {
        None
    } else {
        Some(pre)
    }
}

fn split_ident_alpha_num(s: &str) -> (&str, Option<u64>) {
    let digit_idx = s
        .bytes()
        .rposition(|b| !b.is_ascii_digit())
        .map(|i| i + 1)
        .unwrap_or(0);
    let (alpha, digits) = s.split_at(digit_idx);
    if digits.is_empty() {
        (alpha, None)
    } else {
        (alpha, digits.parse::<u64>().ok())
    }
}

fn cmp_prerelease(a: Option<&str>, b: Option<&str>) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    match (a, b) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(pa), Some(pb)) => {
            let mut ia = pa.split('.');
            let mut ib = pb.split('.');
            loop {
                match (ia.next(), ib.next()) {
                    (None, None) => return Ordering::Equal,
                    (None, Some(_)) => return Ordering::Less,
                    (Some(_), None) => return Ordering::Greater,
                    (Some(sa), Some(sb)) => {
                        let (aa, na) = split_ident_alpha_num(sa);
                        let (ab, nb) = split_ident_alpha_num(sb);
                        let ord = aa.cmp(ab).then_with(|| match (na, nb) {
                            (Some(x), Some(y)) => x.cmp(&y),
                            (Some(_), None) => Ordering::Less,
                            (None, Some(_)) => Ordering::Greater,
                            (None, None) => Ordering::Equal,
                        });
                        if ord != Ordering::Equal {
                            return ord;
                        }
                    }
                }
            }
        }
    }
}

pub fn is_newer_version(latest: &str, current: &str) -> bool {
    match (parse_version(latest), parse_version(current)) {
        (Some(l), Some(c)) => {
            l.cmp(&c)
                .then_with(|| cmp_prerelease(parse_prerelease(latest), parse_prerelease(current)))
                == std::cmp::Ordering::Greater
        }
        _ => false,
    }
}

pub fn get_app_version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}
