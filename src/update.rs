//! Updates from the project's GitHub Releases.
//!
//! A background thread asks GitHub for the latest release, and on request downloads its
//! `…-windows-x64.zip`, checks its SHA-256 (GitHub's asset digest, else the one in the
//! release notes), unpacks it and swaps the files next to `vexel.exe`. Windows won't
//! overwrite a running exe or a loaded DLL but will rename them, so those two are moved
//! aside as `*.old` first (put back if anything fails) and deleted by the next start.
//! The app then restarts itself with what was playing (see `Resume`).

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::library;

const REPO: &str = "RedDot-3ND7355/Vexel";
const ASSET_SUFFIX: &str = "-windows-x64.zip";
/// Files that are in use while Vexel runs (renamed aside instead of overwritten).
const DLL: &str = "libmpv-2.dll";

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    /// Release notes (GitHub markdown).
    pub notes: String,
    /// The release's web page.
    pub page: String,
    pub asset_url: String,
    pub size: u64,
    /// Lowercase hex.
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    Idle,
    Checking,
    UpToDate,
    Available(Release),
    Downloading { release: Release, done: u64, total: u64 },
    Installing(Release),
    /// Files swapped: restart to run the new version.
    Installed,
    Failed { release: Option<Release>, error: String },
}

enum Job {
    Check,
    Install(Release),
}

enum Msg {
    Checked(Result<Option<Release>, String>),
    Progress(u64, u64),
    Installed(Result<(), String>),
}

pub struct Updater {
    tx: Sender<Job>,
    rx: Receiver<Msg>,
    pub state: State,
    /// The exe's path as started (it gets renamed aside while updating).
    exe: Option<PathBuf>,
}

impl Updater {
    pub fn new(ctx: &eframe::egui::Context) -> Updater {
        let (tx, jobs) = channel();
        let (out, rx) = channel();
        let ctx = ctx.clone();
        let exe = std::env::current_exe().ok();
        let at = exe.clone();
        std::thread::Builder::new()
            .name("vexel-update".into())
            .spawn(move || {
                for job in jobs {
                    let msg = match job {
                        Job::Check => Msg::Checked(check()),
                        Job::Install(r) => {
                            let progress = |done, total| {
                                let _ = out.send(Msg::Progress(done, total));
                                ctx.request_repaint();
                            };
                            Msg::Installed(at.as_deref().ok_or_else(|| "Couldn't find Vexel's own folder".to_string()).and_then(|exe| install(&r, exe, progress)))
                        }
                    };
                    let _ = out.send(msg);
                    ctx.request_repaint();
                }
            })
            .expect("spawn update thread");
        Updater { tx, rx, state: State::Idle, exe }
    }

    /// Asks GitHub for the latest release (quietly: a failed check stays a failed check).
    pub fn check(&mut self) {
        if matches!(self.state, State::Idle | State::UpToDate | State::Failed { release: None, .. }) {
            self.state = State::Checking;
            let _ = self.tx.send(Job::Check);
        }
    }

    pub fn install(&mut self) {
        let release = match &self.state {
            State::Available(r) | State::Failed { release: Some(r), .. } => r.clone(),
            _ => return,
        };
        self.state = State::Downloading { total: release.size, release: release.clone(), done: 0 };
        let _ = self.tx.send(Job::Install(release));
    }

    /// The release on offer (also while it's downloading or failed to install).
    pub fn release(&self) -> Option<&Release> {
        match &self.state {
            State::Available(r) | State::Downloading { release: r, .. } | State::Installing(r) | State::Failed { release: Some(r), .. } => Some(r),
            _ => None,
        }
    }

    pub fn busy(&self) -> bool {
        matches!(self.state, State::Downloading { .. } | State::Installing(_) | State::Installed)
    }

    pub fn exe(&self) -> Option<&Path> {
        self.exe.as_deref()
    }

    pub fn poll(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            self.state = match (msg, std::mem::replace(&mut self.state, State::Idle)) {
                (Msg::Checked(Ok(Some(r))), _) => State::Available(r),
                (Msg::Checked(Ok(None)), _) => State::UpToDate,
                (Msg::Checked(Err(error)), _) => State::Failed { release: None, error },
                (Msg::Progress(done, total), State::Downloading { release, .. }) => {
                    if done >= total { State::Installing(release) } else { State::Downloading { release, done, total } }
                }
                (Msg::Progress(..), s) => s,
                (Msg::Installed(Ok(())), _) => State::Installed,
                (Msg::Installed(Err(error)), s) => {
                    let release = match s {
                        State::Downloading { release, .. } | State::Installing(release) => Some(release),
                        _ => None,
                    };
                    State::Failed { release, error }
                }
            };
        }
    }
}

/// What to pick up again after restarting into the new version.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Resume {
    pub start: Option<f64>,
    pub paused: bool,
    pub fullscreen: bool,
}

impl Resume {
    /// From this run's arguments (`--updated-from=<pid> [file] --start-at=<s> --paused --fullscreen`).
    pub fn from_args() -> Resume {
        let args: Vec<String> = std::env::args().collect();
        Resume {
            start: args.iter().find_map(|a| a.strip_prefix("--start-at=")).and_then(|v| v.parse().ok()).filter(|v: &f64| v.is_finite() && *v >= 0.0),
            paused: args.iter().any(|a| a == "--paused"),
            fullscreen: args.iter().any(|a| a == "--fullscreen"),
        }
    }

    /// Arguments that restart Vexel (`me` = this process) on `file` the way it is now.
    pub fn args(&self, me: u32, file: Option<&str>) -> Vec<String> {
        let mut a = vec![format!("--updated-from={me}")];
        if let Some(f) = file {
            a.push(f.to_string());
            if let Some(s) = self.start {
                a.push(format!("--start-at={s:.3}"));
            }
            if self.paused {
                a.push("--paused".into());
            }
        }
        if self.fullscreen {
            a.push("--fullscreen".into());
        }
        a
    }
}

/// Started by an update: wait (a while) for the old Vexel to close, so it can save its
/// library and this one doesn't hand its file over to it. Then tidy up after the update.
pub fn after_restart() {
    let Some(pid) = std::env::args().find_map(|a| a.strip_prefix("--updated-from=").and_then(|v| v.parse::<u32>().ok())) else {
        cleanup(std::env::current_exe().ok().as_deref());
        return;
    };
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut std::ffi::c_void;
        fn WaitForSingleObject(handle: *mut std::ffi::c_void, ms: u32) -> u32;
        fn CloseHandle(handle: *mut std::ffi::c_void) -> i32;
    }
    const SYNCHRONIZE: u32 = 0x0010_0000;
    // SAFETY: plain Win32 calls on a handle we own and close.
    unsafe {
        let h = OpenProcess(SYNCHRONIZE, 0, pid);
        if !h.is_null() {
            WaitForSingleObject(h, 20_000);
            CloseHandle(h);
        }
    }
    cleanup(std::env::current_exe().ok().as_deref());
}

/// Deletes what an update left behind: the old exe / DLL and the download.
fn cleanup(exe: Option<&Path>) {
    if let Some(exe) = exe {
        if let (Some(dir), Some(name)) = (exe.parent(), exe.file_name()) {
            let _ = std::fs::remove_file(dir.join(format!("{}.old", name.to_string_lossy())));
            let _ = std::fs::remove_file(dir.join(format!("{DLL}.old")));
        }
    }
    if let Some(d) = staging_dir() {
        let _ = std::fs::remove_dir_all(d);
    }
}

fn staging_dir() -> Option<PathBuf> {
    library::data_dir().map(|d| d.join("update"))
}

fn api_url() -> String {
    // Debug builds: `VEXEL_UPDATE_API=<url>` points at a test server instead.
    #[cfg(debug_assertions)]
    if let Ok(u) = std::env::var("VEXEL_UPDATE_API") {
        return u;
    }
    format!("https://api.github.com/repos/{REPO}/releases/latest")
}

fn agent(timeout: Option<Duration>) -> ureq::Agent {
    ureq::Agent::config_builder()
        .tls_config(ureq::tls::TlsConfig::builder().provider(ureq::tls::TlsProvider::NativeTls).root_certs(ureq::tls::RootCerts::PlatformVerifier).build())
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_global(timeout)
        .user_agent(concat!("Vexel/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

/// The latest release, if it's newer than this Vexel.
fn check() -> Result<Option<Release>, String> {
    let mut resp = agent(Some(Duration::from_secs(30)))
        .get(&api_url())
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| format!("Couldn't reach GitHub ({e})"))?;
    let text = resp.body_mut().read_to_string().map_err(|e| format!("Couldn't read GitHub's answer ({e})"))?;
    let release = parse_release(&text)?;
    Ok(release.filter(|r| newer(&r.version, env!("CARGO_PKG_VERSION"))))
}

/// A release from GitHub's JSON; None if it has no Windows download.
fn parse_release(json: &str) -> Result<Option<Release>, String> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|_| "GitHub answered something unexpected".to_string())?;
    if v["draft"].as_bool() == Some(true) || v["prerelease"].as_bool() == Some(true) {
        return Ok(None);
    }
    let tag = v["tag_name"].as_str().unwrap_or_default();
    let version = tag.trim_start_matches(['v', 'V']).to_string();
    if parse_version(&version).is_none() {
        return Ok(None);
    }
    let notes = v["body"].as_str().unwrap_or_default().replace("\r\n", "\n");
    let Some(asset) = v["assets"].as_array().into_iter().flatten().find(|a| a["name"].as_str().is_some_and(|n| n.ends_with(ASSET_SUFFIX))) else {
        return Ok(None);
    };
    let asset_url = asset["browser_download_url"].as_str().unwrap_or_default().to_string();
    #[cfg(not(debug_assertions))]
    if !asset_url.starts_with(&format!("https://github.com/{REPO}/releases/download/")) {
        return Err("The download isn't on Vexel's GitHub page".into());
    }
    let sha256 = asset["digest"]
        .as_str()
        .and_then(|d| d.strip_prefix("sha256:"))
        .map(str::to_string)
        .or_else(|| sha_in_notes(&notes))
        .filter(|h| h.len() == 64 && h.chars().all(|c| c.is_ascii_hexdigit()))
        .ok_or("The release has no checksum to verify the download with")?
        .to_ascii_lowercase();
    Ok(Some(Release {
        version,
        notes,
        page: v["html_url"].as_str().unwrap_or_default().to_string(),
        asset_url,
        size: asset["size"].as_u64().unwrap_or(0),
        sha256,
    }))
}

/// "SHA-256: `abc…`" in the release notes.
fn sha_in_notes(notes: &str) -> Option<String> {
    let at = notes.find("SHA-256")?;
    let hex: String = notes[at + 7..].chars().skip_while(|c| !c.is_ascii_hexdigit()).take_while(|c| c.is_ascii_hexdigit()).collect();
    (hex.len() == 64).then_some(hex)
}

fn parse_version(v: &str) -> Option<(u32, u32, u32)> {
    let mut it = v.split(['.', '-', '+']).map(|p| p.parse::<u32>().ok());
    Some((it.next()??, it.next()??, it.next().flatten().unwrap_or(0)))
}

fn newer(candidate: &str, current: &str) -> bool {
    matches!((parse_version(candidate), parse_version(current)), (Some(a), Some(b)) if a > b)
}

/// Downloads, verifies, unpacks and swaps in `r` next to `exe`.
fn install(r: &Release, exe: &Path, progress: impl Fn(u64, u64)) -> Result<(), String> {
    let dir = exe.parent().ok_or("Couldn't find Vexel's own folder")?;
    // Can we write there at all? (Program Files needs admin: say so before downloading.)
    let probe = dir.join(".vexel-update-test");
    std::fs::write(&probe, b"").map_err(|_| format!("Vexel can't write to its folder ({}). Download the update from the release page instead.", dir.display()))?;
    let _ = std::fs::remove_file(&probe);

    let stage = staging_dir().ok_or("No place to download the update to")?;
    let _ = std::fs::remove_dir_all(&stage);
    std::fs::create_dir_all(&stage).map_err(|e| format!("Couldn't prepare the download ({e})"))?;
    let zip_path = stage.join("update.zip");
    download(r, &zip_path, &progress)?;
    let files = stage.join("files");
    unpack(&zip_path, &files)?;
    let exe_name = exe.file_name().ok_or("Couldn't find Vexel's own file")?;
    if !files.join("vexel.exe").is_file() || !files.join(DLL).is_file() {
        return Err("The download doesn't contain Vexel".into());
    }
    swap(&files, dir, &exe_name.to_string_lossy())?;
    let _ = std::fs::remove_file(&zip_path);
    Ok(())
}

fn download(r: &Release, to: &Path, progress: &impl Fn(u64, u64)) -> Result<(), String> {
    let mut resp = agent(None).get(&r.asset_url).call().map_err(|e| format!("The download failed ({e})"))?;
    let total = resp.body().content_length().unwrap_or(r.size).max(1);
    let mut reader = resp.body_mut().with_config().limit(1 << 30).reader();
    let mut file = std::fs::File::create(to).map_err(|e| format!("Couldn't save the download ({e})"))?;
    let mut hash = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    let mut done = 0u64;
    let mut last = std::time::Instant::now();
    loop {
        let n = reader.read(&mut buf).map_err(|e| format!("The download was interrupted ({e})"))?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
        file.write_all(&buf[..n]).map_err(|e| format!("Couldn't save the download ({e})"))?;
        done += n as u64;
        if last.elapsed() > Duration::from_millis(100) {
            progress(done.min(total - 1), total);
            last = std::time::Instant::now();
        }
    }
    file.flush().map_err(|e| format!("Couldn't save the download ({e})"))?;
    let got: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if got != r.sha256 {
        return Err("The download is damaged (its checksum doesn't match): nothing was changed".into());
    }
    progress(total, total);
    Ok(())
}

/// Unpacks the zip into `to`, dropping its top folder ("Vexel-1.2.3/").
fn unpack(zip_path: &Path, to: &Path) -> Result<(), String> {
    let bad = |e: &dyn std::fmt::Display| format!("Couldn't unpack the update ({e})");
    let file = std::fs::File::open(zip_path).map_err(|e| bad(&e))?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| bad(&e))?;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| bad(&e))?;
        // enclosed_name: no "..", no absolute paths.
        let Some(name) = entry.enclosed_name() else { continue };
        let rel: PathBuf = name.components().skip(1).collect();
        if rel.as_os_str().is_empty() {
            continue;
        }
        let out = to.join(&rel);
        if entry.is_dir() {
            std::fs::create_dir_all(&out).map_err(|e| bad(&e))?;
            continue;
        }
        if let Some(parent) = out.parent() {
            std::fs::create_dir_all(parent).map_err(|e| bad(&e))?;
        }
        let mut f = std::fs::File::create(&out).map_err(|e| bad(&e))?;
        std::io::copy(&mut entry, &mut f).map_err(|e| bad(&e))?;
    }
    Ok(())
}

/// Copies every file from `from` into `dir`; the running exe (`exe_name`, shipped as
/// vexel.exe) and the loaded DLL are renamed to `*.old` first. All or nothing.
fn swap(from: &Path, dir: &Path, exe_name: &str) -> Result<(), String> {
    let mut list = Vec::new();
    collect(from, from, &mut list).map_err(|e| format!("Couldn't read the update ({e})"))?;
    let mut moved: Vec<(PathBuf, PathBuf)> = Vec::new(); // (target, its .old)
    let mut written: Vec<PathBuf> = Vec::new();
    let result = (|| -> std::io::Result<()> {
        for rel in &list {
            let name = if rel.as_os_str() == "vexel.exe" { PathBuf::from(exe_name) } else { rel.clone() };
            let target = dir.join(&name);
            if name.as_os_str() == exe_name || name.as_os_str() == DLL {
                if target.exists() {
                    let old = dir.join(format!("{}.old", name.to_string_lossy()));
                    let _ = std::fs::remove_file(&old);
                    std::fs::rename(&target, &old)?;
                    moved.push((target.clone(), old));
                }
            }
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::copy(from.join(rel), &target)?;
            written.push(target);
        }
        Ok(())
    })();
    if let Err(e) = result {
        // Put the running version back the way it was.
        for (target, old) in moved.iter().rev() {
            let _ = std::fs::remove_file(target);
            let _ = std::fs::rename(old, target);
        }
        return Err(format!("Couldn't replace Vexel's files ({e}): nothing was changed"));
    }
    Ok(())
}

fn collect(root: &Path, dir: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for e in std::fs::read_dir(dir)? {
        let p = e?.path();
        if p.is_dir() {
            collect(root, &p, out)?;
        } else if let Ok(rel) = p.strip_prefix(root) {
            out.push(rel.to_path_buf());
        }
    }
    // The exe and DLL first: if they can't be swapped, nothing else is touched.
    out.sort_by_key(|p| !(p.as_os_str() == "vexel.exe" || p.as_os_str() == DLL));
    Ok(())
}

/// Release notes as lines to show: (kind, text) with markdown markup removed. Stops at
/// the "Download" section (instructions for the zip, not news).
pub fn changelog(notes: &str) -> Vec<(Line, String)> {
    let mut out = Vec::new();
    for raw in notes.lines() {
        let l = raw.trim();
        if let Some(h) = l.strip_prefix("### ") {
            if h.trim().eq_ignore_ascii_case("download") {
                break;
            }
            out.push((Line::Heading, plain(h)));
        } else if l.starts_with("## ") || l.starts_with("# ") {
            continue; // "Vexel 1.2.3": already the dialog's title
        } else if let Some(b) = l.strip_prefix("- ").or_else(|| l.strip_prefix("* ")) {
            out.push((Line::Bullet, plain(b)));
        } else if !l.is_empty() {
            out.push((Line::Text, plain(l)));
        }
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Line {
    Heading,
    Bullet,
    Text,
}

/// Markdown inline markup → plain text: **bold**, `code`, [text](url).
fn plain(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('[') {
        out.push_str(&rest[..i]);
        let tail = &rest[i + 1..];
        match tail.find("](").and_then(|j| tail[j + 2..].find(')').map(|k| (j, j + 2 + k))) {
            Some((j, end)) => {
                out.push_str(&tail[..j]);
                rest = &tail[end + 1..];
            }
            None => {
                out.push('[');
                rest = tail;
            }
        }
    }
    out.push_str(rest);
    out.replace("**", "").replace('`', "")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert!(newer("1.1.3", "1.1.2"));
        assert!(newer("1.2.0", "1.1.9"));
        assert!(newer("2.0", "1.9.9"));
        assert!(!newer("1.1.2", "1.1.2"));
        assert!(!newer("1.1.1", "1.1.2"));
        assert!(!newer("nightly", "1.1.2"));
    }

    #[test]
    fn release_json() {
        let sha = "8128443e1d6b10bd245063fe004e7c3110703543b2066688f494aa057b143a39";
        let json = format!(
            r###"{{"tag_name":"v1.2.0","draft":false,"prerelease":false,"html_url":"https://github.com/{REPO}/releases/tag/v1.2.0",
            "body":"## Vexel 1.2.0\r\n\r\n### Fixes\r\n- **Bold** fix with `code` and [a link](https://x.y)\r\n\r\n### Download\r\nzip stuff\r\n\r\nSHA-256: `{sha}`",
            "assets":[{{"name":"Vexel-1.2.0-windows-x64.zip","size":52293236,"browser_download_url":"https://github.com/{REPO}/releases/download/v1.2.0/Vexel-1.2.0-windows-x64.zip"}}]}}"###
        );
        let r = parse_release(&json).unwrap().unwrap();
        assert_eq!(r.version, "1.2.0");
        assert_eq!(r.sha256, sha);
        assert_eq!(r.size, 52293236);
        let lines = changelog(&r.notes);
        assert_eq!(lines, vec![(Line::Heading, "Fixes".into()), (Line::Bullet, "Bold fix with code and a link".into())]);
        // GitHub's own digest wins over the notes.
        let with_digest = json.replace(r#""size":52293236"#, &format!(r#""size":52293236,"digest":"sha256:{}""#, "a".repeat(64)));
        assert_eq!(parse_release(&with_digest).unwrap().unwrap().sha256, "a".repeat(64));
        // No Windows zip: nothing to offer. Pre-releases: skipped.
        assert_eq!(parse_release(&json.replace("windows-x64", "linux")).unwrap(), None);
        assert_eq!(parse_release(&json.replace(r#""prerelease":false"#, r#""prerelease":true"#)).unwrap(), None);
    }

    /// Asks the real GitHub (network): `cargo test --release live_check -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn live_check() {
        let mut resp = agent(Some(Duration::from_secs(30))).get(&api_url()).call().expect("reach GitHub");
        let r = parse_release(&resp.body_mut().read_to_string().unwrap()).unwrap().expect("a Windows release");
        println!("latest {} · {} bytes · sha256 {} · {} changelog lines", r.version, r.size, r.sha256, changelog(&r.notes).len());
        println!("newer than this build: {:?}", check());
    }

    #[test]
    fn restart_args() {
        let r = Resume { start: Some(83.25), paused: true, fullscreen: true };
        assert_eq!(r.args(42, Some("C:\\v.mkv")), ["--updated-from=42", "C:\\v.mkv", "--start-at=83.250", "--paused", "--fullscreen"]);
        assert_eq!(Resume::default().args(7, None), ["--updated-from=7"]);
    }

    #[test]
    fn swap_all_or_nothing() {
        let base = std::env::temp_dir().join(format!("vexel-swap-test-{}", std::process::id()));
        let (from, dir) = (base.join("new"), base.join("app"));
        let _ = std::fs::remove_dir_all(&base);
        for d in [&from, &dir, &from.join("extension")] {
            std::fs::create_dir_all(d).unwrap();
        }
        for (f, t) in [("vexel.exe", "new exe"), (DLL, "new dll"), ("README.md", "new readme"), ("extension/manifest.json", "new ext")] {
            std::fs::write(from.join(f), t).unwrap();
        }
        std::fs::write(dir.join("Vexel.exe"), "old exe").unwrap();
        std::fs::write(dir.join(DLL), "old dll").unwrap();
        swap(&from, &dir, "Vexel.exe").unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("Vexel.exe")).unwrap(), "new exe");
        assert_eq!(std::fs::read_to_string(dir.join("Vexel.exe.old")).unwrap(), "old exe");
        assert_eq!(std::fs::read_to_string(dir.join(format!("{DLL}.old"))).unwrap(), "old dll");
        assert_eq!(std::fs::read_to_string(dir.join("extension/manifest.json")).unwrap(), "new ext");
        let _ = std::fs::remove_dir_all(&base);
    }
}
