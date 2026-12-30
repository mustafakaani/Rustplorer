use std::fs::{self, File};
use std::io::Read;
use std::os::windows::fs::MetadataExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{
    CloseHandle, HANDLE, HWND, LPARAM, WAIT_OBJECT_0, WPARAM,
};
use windows::Win32::Security::Cryptography::{
    BCryptCloseAlgorithmProvider, BCryptCreateHash, BCryptDestroyHash, BCryptFinishHash,
    BCryptHashData, BCryptOpenAlgorithmProvider, BCRYPT_ALG_HANDLE, BCRYPT_HASH_HANDLE,
    BCRYPT_MD5_ALGORITHM, BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS, BCRYPT_SHA1_ALGORITHM,
    BCRYPT_SHA256_ALGORITHM,
};
use windows::Win32::Storage::FileSystem::{
    FindCloseChangeNotification, FindFirstChangeNotificationW, FindNextChangeNotification,
    FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_READONLY, FILE_ATTRIBUTE_SYSTEM,
    FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE,
    FILE_NOTIFY_CHANGE_SIZE,
};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::System::Threading::{CreateEventW, SetEvent, WaitForMultipleObjects, INFINITE};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

use crate::dwm::ExplorerSettings;
use crate::fs_engine::{
    describe_file_type, discover_new_templates, enumerate_drives, enumerate_portable_devices,
    format_display_name, format_filetime, format_size, list_directory_with_budget, sort_entries,
    DriveInfo, FileEntry, FilterMode, NewTemplate, PortableDevice, SearchOptions, SortColumn,
    SortOrder,
};

pub const WM_DIR_CHANGED: u32 = WM_APP + 13;
pub const WM_ASYNC_SCAN_DONE: u32 = WM_APP + 14;
pub const WM_HASH_DONE: u32 = WM_APP + 15;
pub const WM_FOLDER_SIZE_DONE: u32 = WM_APP + 16;
pub const WM_STARTUP_EXTRAS_DONE: u32 = WM_APP + 17;
pub const WM_UPDATE_CHECK_DONE: u32 = WM_APP + 21;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Live filesystem watcher using Win32 `FindFirstChangeNotificationW`.
/// Coalesces rapid bursts and posts `WM_DIR_CHANGED` to `hwnd`.
pub struct DirWatcher {
    watched_dir: Option<PathBuf>,
    stop_event: Option<HANDLE>,
    thread: Option<JoinHandle<()>>,
}

impl DirWatcher {
    pub fn new() -> Self {
        Self {
            watched_dir: None,
            stop_event: None,
            thread: None,
        }
    }

    pub fn stop(&mut self) {
        if let Some(ev) = self.stop_event.take() {
            unsafe {
                let _ = SetEvent(ev);
            }
            if let Some(t) = self.thread.take() {
                let _ = t.join();
            }
            unsafe {
                let _ = CloseHandle(ev);
            }
        }
        self.watched_dir = None;
    }

    pub fn watch(&mut self, hwnd: HWND, dir: Option<PathBuf>) {
        if self.watched_dir == dir {
            return;
        }
        self.stop();

        let Some(target) = dir else {
            return;
        };
        if !target.is_dir() {
            return;
        }

        let stop_ev = match unsafe { CreateEventW(None, true, false, None) } {
            Ok(h) if !h.is_invalid() => h,
            _ => return,
        };
        let ev_addr = stop_ev.0 as usize;
        let hwnd_addr = hwnd.0 as usize;
        let target_clone = target.clone();

        let handle = thread::spawn(move || {
            let stop_h = HANDLE(ev_addr as *mut _);
            let target_hwnd = HWND(hwnd_addr as *mut _);
            let wide: Vec<u16> = target_clone
                .to_string_lossy()
                .encode_utf16()
                .chain(Some(0))
                .collect();
            let filter = FILE_NOTIFY_CHANGE_FILE_NAME
                | FILE_NOTIFY_CHANGE_DIR_NAME
                | FILE_NOTIFY_CHANGE_SIZE
                | FILE_NOTIFY_CHANGE_LAST_WRITE;
            let Ok(change_h) = (unsafe {
                FindFirstChangeNotificationW(PCWSTR(wide.as_ptr()), false, filter)
            }) else {
                return;
            };
            if change_h.is_invalid() {
                return;
            }

            let handles = [change_h, stop_h];
            loop {
                let wait = unsafe { WaitForMultipleObjects(&handles, false, INFINITE) };
                if wait == WAIT_OBJECT_0 {
                    // Coalesce rapid file write/copy bursts before notifying UI
                    thread::sleep(Duration::from_millis(180));
                    unsafe {
                        let _ = PostMessageW(Some(target_hwnd), WM_DIR_CHANGED, WPARAM(0), LPARAM(0));
                        if FindNextChangeNotification(change_h).is_err() {
                            break;
                        }
                    }
                } else {
                    break;
                }
            }
            unsafe {
                let _ = FindCloseChangeNotification(change_h);
            }
        });

        self.watched_dir = Some(target);
        self.stop_event = Some(stop_ev);
        self.thread = Some(handle);
    }
}

impl Drop for DirWatcher {
    fn drop(&mut self) {
        self.stop();
    }
}

#[derive(Clone, Debug)]
pub struct FileHashes {
    pub path: PathBuf,
    pub md5: String,
    pub sha1: String,
    pub sha256: String,
}

struct BcryptHasher {
    alg: BCRYPT_ALG_HANDLE,
    hash: BCRYPT_HASH_HANDLE,
    digest_len: usize,
}

impl BcryptHasher {
    fn new(alg_id: PCWSTR, digest_len: usize) -> Option<Self> {
        unsafe {
            let mut alg = BCRYPT_ALG_HANDLE::default();
            if BCryptOpenAlgorithmProvider(
                &mut alg,
                alg_id,
                None,
                BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS(0),
            )
            .is_err()
            {
                return None;
            }
            let mut hash = BCRYPT_HASH_HANDLE::default();
            if BCryptCreateHash(alg, &mut hash, None, None, 0).is_err() {
                let _ = BCryptCloseAlgorithmProvider(alg, 0);
                return None;
            }
            Some(Self {
                alg,
                hash,
                digest_len,
            })
        }
    }

    fn update(&mut self, data: &[u8]) {
        unsafe {
            let _ = BCryptHashData(self.hash, data, 0);
        }
    }

    fn finish_hex(self) -> String {
        let mut out = vec![0u8; self.digest_len];
        unsafe {
            let _ = BCryptFinishHash(self.hash, &mut out, 0);
        }
        let mut s = String::with_capacity(self.digest_len * 2);
        for b in out {
            use std::fmt::Write;
            let _ = write!(&mut s, "{:02x}", b);
        }
        s
    }
}

impl Drop for BcryptHasher {
    fn drop(&mut self) {
        unsafe {
            let _ = BCryptDestroyHash(self.hash);
            let _ = BCryptCloseAlgorithmProvider(self.alg, 0);
        }
    }
}

/// Computes MD5, SHA-1, and SHA-256 in a single streaming pass on a background thread
/// using native Windows CNG (`bcrypt.dll`) — zero external crypto crates needed.
pub fn spawn_hash_calculation(hwnd: HWND, path: PathBuf) {
    let hwnd_addr = hwnd.0 as usize;
    thread::spawn(move || {
        let Ok(mut file) = File::open(&path) else {
            return;
        };
        let (Some(mut md5), Some(mut sha1), Some(mut sha256)) = (
            BcryptHasher::new(BCRYPT_MD5_ALGORITHM, 16),
            BcryptHasher::new(BCRYPT_SHA1_ALGORITHM, 20),
            BcryptHasher::new(BCRYPT_SHA256_ALGORITHM, 32),
        ) else {
            return;
        };
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            match file.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    md5.update(&buf[..n]);
                    sha1.update(&buf[..n]);
                    sha256.update(&buf[..n]);
                }
                Err(_) => return,
            }
        }
        let payload = Box::new(FileHashes {
            path,
            md5: md5.finish_hex(),
            sha1: sha1.finish_hex(),
            sha256: sha256.finish_hex(),
        });
        unsafe {
            let _ = PostMessageW(
                Some(HWND(hwnd_addr as *mut _)),
                WM_HASH_DONE,
                WPARAM(0),
                LPARAM(Box::into_raw(payload) as isize),
            );
        }
    });
}

#[derive(Clone, Debug)]
pub struct FolderSizeInfo {
    pub path: PathBuf,
    pub total_bytes: u64,
    pub files: u64,
    pub folders: u64,
    pub truncated: bool,
}

/// Walks a directory iteratively on a background thread to compute total size and item counts.
pub fn spawn_folder_size(hwnd: HWND, path: PathBuf) {
    let hwnd_addr = hwnd.0 as usize;
    thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(4);
        let max_entries: u64 = 150_000;
        let mut stack = vec![path.clone()];
        let mut total_bytes = 0u64;
        let mut files = 0u64;
        let mut folders = 0u64;
        let mut seen = 0u64;
        let mut truncated = false;

        while let Some(dir) = stack.pop() {
            if Instant::now() > deadline || seen >= max_entries {
                truncated = true;
                break;
            }
            let Ok(rd) = fs::read_dir(&dir) else {
                continue;
            };
            for item in rd.flatten() {
                seen += 1;
                if seen >= max_entries || Instant::now() > deadline {
                    truncated = true;
                    break;
                }
                let Ok(meta) = item.metadata() else {
                    continue;
                };
                if meta.is_dir() {
                    folders += 1;
                    stack.push(item.path());
                } else {
                    files += 1;
                    total_bytes = total_bytes.saturating_add(meta.file_size());
                }
            }
        }

        let payload = Box::new(FolderSizeInfo {
            path,
            total_bytes,
            files,
            folders,
            truncated,
        });
        unsafe {
            let _ = PostMessageW(
                Some(HWND(hwnd_addr as *mut _)),
                WM_FOLDER_SIZE_DONE,
                WPARAM(0),
                LPARAM(Box::into_raw(payload) as isize),
            );
        }
    });
}

pub struct AsyncScanResult {
    pub generation: u64,
    pub entries: Vec<FileEntry>,
    pub used_everything: bool,
}

fn find_everything_cli() -> Option<PathBuf> {
    let direct = [
        PathBuf::from(r"C:\Program Files\Everything\es.exe"),
        PathBuf::from(r"C:\Program Files (x86)\Everything\es.exe"),
    ];
    for p in direct {
        if p.is_file() {
            return Some(p);
        }
    }
    if let Some(paths) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&paths) {
            let cand = dir.join("es.exe");
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    None
}

fn try_everything_search(
    dir: &Path,
    query: &str,
    settings: ExplorerSettings,
    max_items: usize,
) -> Option<Vec<FileEntry>> {
    let trimmed = query.trim();
    if trimmed.is_empty()
        || trimmed.contains("ext:")
        || trimmed.contains("kind:")
        || trimmed.contains("tür:")
        || trimmed.contains("tur:")
    {
        return None;
    }
    let es = find_everything_cli()?;
    let output = Command::new(es)
        .args(["-n", &max_items.to_string(), "-path"])
        .arg(dir)
        .arg(trimmed)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let mut entries = Vec::new();
    for line in text.lines() {
        let p = PathBuf::from(line.trim());
        if p.as_os_str().is_empty() {
            continue;
        }
        let Ok(meta) = fs::metadata(&p) else {
            continue;
        };
        let attrs = meta.file_attributes();
        let is_hidden = (attrs & FILE_ATTRIBUTE_HIDDEN.0) != 0;
        let is_system = (attrs & FILE_ATTRIBUTE_SYSTEM.0) != 0;
        if is_hidden && is_system && !settings.show_super_hidden {
            continue;
        }
        if is_hidden && !settings.show_hidden {
            continue;
        }
        let is_dir = meta.is_dir();
        let raw_name = p
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_string();
        let (type_name, raw_icon_key, extension) = describe_file_type(&raw_name, is_dir);
        let icon_key = if raw_icon_key.starts_with("__PATH__:") {
            format!("__PATH__:{}", p.to_string_lossy())
        } else {
            raw_icon_key
        };
        let size = if is_dir { 0 } else { meta.file_size() };
        let rel_folder = p
            .parent()
            .map(|pr| pr.to_string_lossy().to_string())
            .unwrap_or_default();
        entries.push(FileEntry {
            name: format_display_name(&raw_name, is_dir, settings.hide_file_ext),
            path: p,
            is_dir,
            size,
            modified_ft: meta.last_write_time(),
            modified_str: format_filetime(meta.last_write_time()),
            created_ft: meta.creation_time(),
            created_str: format_filetime(meta.creation_time()),
            extension,
            type_name,
            size_str: if is_dir { String::new() } else { format_size(size) },
            icon_key,
            rel_folder,
            shell_pidl: None,
            is_hidden: is_hidden || is_system,
            is_readonly: (attrs & FILE_ATTRIBUTE_READONLY.0) != 0,
        });
    }
    Some(entries)
}

/// Runs deep search on a background thread (uses voidtools Everything `es.exe` when installed,
/// otherwise falls back to a generous 10-level / 3s pure-Rust scan so the UI never freezes).
#[allow(clippy::too_many_arguments)]
pub fn spawn_async_search(
    hwnd: HWND,
    generation: u64,
    dir: PathBuf,
    settings: ExplorerSettings,
    query: String,
    search_opts: SearchOptions,
    filter: FilterMode,
    sort_col: SortColumn,
    sort_order: SortOrder,
) {
    let hwnd_addr = hwnd.0 as usize;
    thread::spawn(move || {
        let mut used_everything = false;
        let mut entries = if search_opts.include_subfolders
            && !search_opts.include_system
            && filter == FilterMode::All
            && search_opts.kind == crate::fs_engine::SearchKind::All
            && search_opts.min_size == crate::fs_engine::SearchSize::Any
            && search_opts.date == crate::fs_engine::SearchDate::Any
        {
            if let Some(ev) = try_everything_search(&dir, &query, settings, 2000) {
                used_everything = true;
                sort_entries(&mut { ev.clone() }, sort_col, sort_order);
                ev
            } else {
                list_directory_with_budget(
                    &dir,
                    settings,
                    &query,
                    &search_opts,
                    filter,
                    sort_col,
                    sort_order,
                    10,
                    3000,
                    3000,
                )
            }
        } else {
            list_directory_with_budget(
                &dir,
                settings,
                &query,
                &search_opts,
                filter,
                sort_col,
                sort_order,
                10,
                3000,
                3000,
            )
        };
        if used_everything {
            sort_entries(&mut entries, sort_col, sort_order);
        }

        let payload = Box::new(AsyncScanResult {
            generation,
            entries,
            used_everything,
        });
        unsafe {
            let _ = PostMessageW(
                Some(HWND(hwnd_addr as *mut _)),
                WM_ASYNC_SCAN_DONE,
                WPARAM(0),
                LPARAM(Box::into_raw(payload) as isize),
            );
        }
    });
}

/// Heavy startup data loaded off the UI thread so the first frame renders instantaneously.
pub struct StartupExtras {
    pub drives: Vec<DriveInfo>,
    pub portable_devices: Vec<PortableDevice>,
    pub new_templates: Vec<NewTemplate>,
}

/// Scans drives, MTP portable devices, and `HKCR` `ShellNew` templates on a background thread,
/// posting `WM_STARTUP_EXTRAS_DONE` back to `hwnd`.
pub fn spawn_startup_extras(hwnd: HWND) {
    let hwnd_addr = hwnd.0 as usize;
    thread::spawn(move || unsafe {
        let co = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let drives = enumerate_drives();
        let portable_devices = enumerate_portable_devices();
        let new_templates = discover_new_templates();
        if co.is_ok() {
            CoUninitialize();
        }
        let payload = Box::new(StartupExtras {
            drives,
            portable_devices,
            new_templates,
        });
        let _ = PostMessageW(
            Some(HWND(hwnd_addr as *mut _)),
            WM_STARTUP_EXTRAS_DONE,
            WPARAM(0),
            LPARAM(Box::into_raw(payload) as isize),
        );
    });
}

/// Detects the active Git branch for `dir` by walking up to `.git/HEAD`.
pub fn detect_git_branch(dir: &Path) -> Option<String> {
    for anc in dir.ancestors().take(12) {
        let dot_git = anc.join(".git");
        let head_path = if dot_git.is_dir() {
            dot_git.join("HEAD")
        } else if dot_git.is_file() {
            let raw = fs::read_to_string(&dot_git).ok()?;
            let gitdir = raw.trim().strip_prefix("gitdir:")?.trim();
            let p = PathBuf::from(gitdir);
            if p.is_absolute() {
                p.join("HEAD")
            } else {
                anc.join(p).join("HEAD")
            }
        } else {
            continue;
        };
        if let Ok(head) = fs::read_to_string(head_path) {
            let trimmed = head.trim();
            if let Some(branch) = trimmed.strip_prefix("ref: refs/heads/") {
                return Some(branch.to_string());
            } else if trimmed.len() >= 7 && trimmed.chars().all(|c| c.is_ascii_hexdigit()) {
                return Some(trimmed[..7].to_string());
            }
        }
        return None;
    }
    None
}

#[derive(Debug, Clone)]
pub enum UpdateCheckOutcome {
    Ready {
        version: String,
        staged_dir: PathBuf,
        manual: bool,
    },
    UpToDate {
        current: String,
        manual: bool,
    },
    Failed {
        manual: bool,
    },
}

fn parse_semver(s: &str) -> Option<(u32, u32, u32)> {
    let trimmed = s.trim().trim_start_matches(|c| c == 'v' || c == 'V');
    let mut parts = trimmed.split('.');
    let maj: u32 = parts.next()?.parse().ok()?;
    let min: u32 = parts.next().unwrap_or("0").parse().ok()?;
    let pat_raw = parts.next().unwrap_or("0");
    let pat_num: String = pat_raw.chars().take_while(|c| c.is_ascii_digit()).collect();
    let pat: u32 = pat_num.parse().unwrap_or(0);
    Some((maj, min, pat))
}

fn ps_escape_single(s: &str) -> String {
    s.replace('\'', "''")
}

/// Checks GitHub releases (`mustafakaani/Rustplorer`) in the background, downloads & extracts
/// any newer release ZIP into `%TEMP%\Rustplorer_update\staging`, and posts `WM_UPDATE_CHECK_DONE`.
pub fn spawn_update_check(hwnd: HWND, manual: bool) {
    let hwnd_addr = hwnd.0 as usize;
    thread::spawn(move || unsafe {
        if !manual {
            thread::sleep(Duration::from_secs(4));
        }

        let current_ver = env!("CARGO_PKG_VERSION");
        let query_script = "$ProgressPreference='SilentlyContinue'; [Net.ServicePointManager]::SecurityProtocol=[Net.SecurityProtocolType]::Tls12; $r=Invoke-RestMethod -Uri 'https://api.github.com/repos/mustafakaani/Rustplorer/releases/latest' -Headers @{'User-Agent'='Rustplorer'} -TimeoutSec 15; $a=$r.assets | Where-Object { $_.name -like '*.zip' } | Select-Object -First 1; if ($r.tag_name -and $a.browser_download_url) { Write-Output ('TAG|' + $r.tag_name); Write-Output ('URL|' + $a.browser_download_url) }";

        let out = Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-WindowStyle",
                "Hidden",
                "-Command",
                query_script,
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output();

        let outcome = match out {
            Ok(o) if o.status.success() => {
                let text = String::from_utf8_lossy(&o.stdout);
                let mut tag: Option<String> = None;
                let mut url: Option<String> = None;
                for line in text.lines() {
                    let l = line.trim();
                    if let Some(t) = l.strip_prefix("TAG|") {
                        tag = Some(t.trim().to_string());
                    } else if let Some(u) = l.strip_prefix("URL|") {
                        url = Some(u.trim().to_string());
                    }
                }
                match (tag, url) {
                    (Some(remote_tag), Some(dl_url)) => {
                        let remote_ver = parse_semver(&remote_tag);
                        let local_ver = parse_semver(current_ver);
                        let is_newer = matches!((remote_ver, local_ver), (Some(r), Some(l)) if r > l);
                        if !is_newer {
                            UpdateCheckOutcome::UpToDate {
                                current: current_ver.to_string(),
                                manual,
                            }
                        } else {
                            let base_dir = std::env::temp_dir().join("Rustplorer_update");
                            let zip_path = base_dir.join("update.zip");
                            let staged_dir = base_dir.join("staging");
                            let _ = fs::remove_dir_all(&base_dir);
                            let _ = fs::create_dir_all(&staged_dir);

                            let dl_script = format!(
                                "$ProgressPreference='SilentlyContinue'; [Net.ServicePointManager]::SecurityProtocol=[Net.SecurityProtocolType]::Tls12; Invoke-WebRequest -Uri '{}' -OutFile '{}' -Headers @{{'User-Agent'='Rustplorer'}} -TimeoutSec 60; Expand-Archive -Path '{}' -DestinationPath '{}' -Force",
                                ps_escape_single(&dl_url),
                                ps_escape_single(&zip_path.to_string_lossy()),
                                ps_escape_single(&zip_path.to_string_lossy()),
                                ps_escape_single(&staged_dir.to_string_lossy()),
                            );

                            let dl_res = Command::new("powershell.exe")
                                .args([
                                    "-NoProfile",
                                    "-NonInteractive",
                                    "-WindowStyle",
                                    "Hidden",
                                    "-Command",
                                    &dl_script,
                                ])
                                .creation_flags(CREATE_NO_WINDOW)
                                .output();

                            if matches!(dl_res, Ok(ref d) if d.status.success())
                                && staged_dir.join("Rustplorer.exe").is_file()
                            {
                                let clean_ver = remote_tag
                                    .trim()
                                    .trim_start_matches(|c| c == 'v' || c == 'V')
                                    .to_string();
                                UpdateCheckOutcome::Ready {
                                    version: clean_ver,
                                    staged_dir,
                                    manual,
                                }
                            } else {
                                UpdateCheckOutcome::Failed { manual }
                            }
                        }
                    }
                    _ => UpdateCheckOutcome::Failed { manual },
                }
            }
            _ => UpdateCheckOutcome::Failed { manual },
        };

        let payload = Box::new(outcome);
        let _ = PostMessageW(
            Some(HWND(hwnd_addr as *mut _)),
            WM_UPDATE_CHECK_DONE,
            WPARAM(0),
            LPARAM(Box::into_raw(payload) as isize),
        );
    });
}

/// Writes and launches a detached PowerShell script that waits for the current PID to exit,
/// replaces the installed files from `staged_dir`, and restarts `Rustplorer.exe`.
pub fn launch_staged_update_and_restart(
    staged_dir: &Path,
    open_visible: bool,
    reopen_arg: Option<&str>,
) -> bool {
    let Ok(exe_path) = std::env::current_exe() else {
        return false;
    };
    let Some(install_dir) = exe_path.parent() else {
        return false;
    };
    let pid = std::process::id();
    let base_dir = std::env::temp_dir().join("Rustplorer_update");
    let _ = fs::create_dir_all(&base_dir);
    let script_path = base_dir.join("apply_update.ps1");

    let start_line = if open_visible {
        if let Some(arg) = reopen_arg {
            format!(
                "Start-Process -FilePath '{}' -ArgumentList @('--just-updated', '{}')",
                ps_escape_single(&exe_path.to_string_lossy()),
                ps_escape_single(arg)
            )
        } else {
            format!(
                "Start-Process -FilePath '{}' -ArgumentList @('--just-updated')",
                ps_escape_single(&exe_path.to_string_lossy())
            )
        }
    } else {
        format!(
            "Start-Process -FilePath '{}' -ArgumentList @('--background')",
            ps_escape_single(&exe_path.to_string_lossy())
        )
    };

    let script = format!(
        "try {{ Wait-Process -Id {pid} -Timeout 12 -ErrorAction SilentlyContinue }} catch {{}}\r\n\
         Start-Sleep -Milliseconds 350\r\n\
         $staged = '{staged}'\r\n\
         $dest = '{dest}'\r\n\
         Copy-Item -Path (Join-Path $staged 'Rustplorer.exe') -Destination (Join-Path $dest 'Rustplorer.exe') -Force\r\n\
         {start_line}\r\n\
         Start-Sleep -Milliseconds 500\r\n\
         Remove-Item -Path '{base}' -Recurse -Force -ErrorAction SilentlyContinue\r\n",
        pid = pid,
        staged = ps_escape_single(&staged_dir.to_string_lossy()),
        dest = ps_escape_single(&install_dir.to_string_lossy()),
        start_line = start_line,
        base = ps_escape_single(&base_dir.to_string_lossy()),
    );

    if fs::write(&script_path, script).is_err() {
        return false;
    }

    Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-WindowStyle",
            "Hidden",
            "-File",
            &script_path.to_string_lossy(),
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .is_ok()
}
