#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod background;
mod context_menu;
mod delegate_com;
mod dwm;
mod fs_engine;
mod i18n;
mod renderer;
mod shell_integration;
mod ui_components;
mod window;

use std::ffi::c_void;
use std::path::PathBuf;

use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::Ole::{OleInitialize, OleUninitialize};
use windows::Win32::System::Registry::{RegCloseKey, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER, KEY_READ};
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, FindWindowW, GetWindowThreadProcessId, PeekMessageW, SendMessageW,
    MSG, PM_REMOVE, WM_COPYDATA,
};

use crate::fs_engine::{parse_unc_host, Location};

pub const IPC_MAGIC_OPEN: usize = 0x5255_5354; // "RUST"
pub const IPC_MAGIC_QUIT: usize = 0x5155_4954; // "QUIT"

pub fn parse_open_args(args: &[String]) -> (Location, Option<PathBuf>) {
    if args.is_empty() {
        return (Location::Home, None);
    }

    let mut i = 0;
    while i < args.len() {
        let raw = args[i].trim_matches(|c| c == '\r' || c == '\n' || c == '"');
        if raw.is_empty() || raw.starts_with("--") {
            i += 1;
            continue;
        }
        let lower = raw.to_ascii_lowercase();
        if let Some(rest) = lower.strip_prefix("/select,") {
            let original = &raw[raw.len() - rest.len()..];
            let target = PathBuf::from(original.trim_matches(|c| c == '\r' || c == '\n' || c == '"'));
            if let Some(parent) = target.parent() {
                if parent.is_dir() {
                    return (Location::Directory(parent.to_path_buf()), Some(target));
                }
            }
            if target.is_dir() {
                return (Location::Directory(target), None);
            }
        } else if lower == "/select" && i + 1 < args.len() {
            let target = PathBuf::from(args[i + 1].trim_matches(|c| c == '\r' || c == '\n' || c == '"'));
            if let Some(parent) = target.parent() {
                if parent.is_dir() {
                    return (Location::Directory(parent.to_path_buf()), Some(target));
                }
            }
            if target.is_dir() {
                return (Location::Directory(target), None);
            }
            i += 1;
        } else if lower.contains("20d04fe0-3aea-1069-a2d8-08002b30309d") {
            return (Location::ThisPc, None);
        } else if lower.contains("f02c1a0d-be21-4350-88b0-7367fc96ef3c") {
            return (Location::Network, None);
        } else if lower.contains("e88865ea-0e1c-4e20-9aa6-edcd0212c87c") {
            return (Location::Gallery, None);
        } else if lower.contains("645ff040-5081-101b-9f08-00aa002f954e")
            || lower == "shell:recyclebinfolder"
            || lower == "recycle bin"
            || lower == "geri dönüşüm kutusu"
        {
            return (crate::fs_engine::recycle_bin_location(), None);
        } else if lower == "gallery" || lower == "galeri" {
            return (Location::Gallery, None);
        } else if lower == "network" || lower == "ağ" {
            return (Location::Network, None);
        } else if lower == "home" {
            return (Location::Home, None);
        } else if let Some(host) = parse_unc_host(raw) {
            return (Location::NetworkHost(host), None);
        } else if !raw.starts_with('/') {
            let mut pb = PathBuf::from(raw);
            if raw.len() == 2 && raw.ends_with(':') {
                pb = PathBuf::from(format!("{}\\", raw));
            }
            if pb.is_dir() {
                return (Location::Directory(pb), None);
            } else if pb.is_file() {
                if let Some(parent) = pb.parent() {
                    return (Location::Directory(parent.to_path_buf()), Some(pb));
                }
            }
        }
        i += 1;
    }

    (Location::Home, None)
}

fn try_forward_to_existing(magic: usize, payload: &str) -> bool {
    unsafe {
        let Ok(hwnd): Result<HWND, _> = FindWindowW(w!("WinRustExplorerWindow"), None) else {
            return false;
        };
        if hwnd.is_invalid() {
            return false;
        }
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid != 0 {
            let _ = AllowSetForegroundWindow(pid);
        }
        let bytes = payload.as_bytes();
        let cds = COPYDATASTRUCT {
            dwData: magic,
            cbData: bytes.len() as u32,
            lpData: if bytes.is_empty() {
                std::ptr::null_mut()
            } else {
                bytes.as_ptr() as *mut c_void
            },
        };
        let _ = SendMessageW(
            hwnd,
            WM_COPYDATA,
            None,
            Some(LPARAM(&cds as *const _ as isize)),
        );
        true
    }
}

fn is_default_explorer_active() -> bool {
    unsafe {
        let mut hkey = HKEY::default();
        let status = RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!("Software\\Classes\\CLSID\\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}\\shell\\opennewwindow\\command"),
            None,
            KEY_READ,
            &mut hkey,
        );
        if status.is_ok() {
            let _ = RegCloseKey(hkey);
            true
        } else {
            false
        }
    }
}

fn main() {
    // Clear Windows' W32PF_APPSTARTING (arrow+spinner) cursor on the very first line of main().
    unsafe {
        let mut msg = MSG::default();
        let _ = PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE);
    }

    let raw_args: Vec<String> = std::env::args().skip(1).collect();
    let is_quit = raw_args.iter().any(|a| a.eq_ignore_ascii_case("--quit"));
    let is_com_server = raw_args.iter().any(|a| {
        a.eq_ignore_ascii_case("--com-server")
            || a.eq_ignore_ascii_case("-embedding")
            || a.eq_ignore_ascii_case("/embedding")
    });
    let is_background = is_com_server
        || raw_args.iter().any(|a| a.eq_ignore_ascii_case("--background"));
    let is_new_window = raw_args.iter().any(|a| a.eq_ignore_ascii_case("--new-window"));

    if is_quit {
        let _ = try_forward_to_existing(IPC_MAGIC_QUIT, "");
        return;
    }

    if is_background {
        // If an instance is already alive (visible or standby), don't spawn a duplicate.
        let already = unsafe {
            FindWindowW(w!("WinRustExplorerWindow"), None)
                .map(|h| !h.is_invalid())
                .unwrap_or(false)
        };
        if already {
            return;
        }
    } else if !is_new_window {
        // Ultra-fast IPC handoff BEFORE OleInitialize / GPU / D3D11 init (~5-15 ms total).
        let joined = raw_args
            .iter()
            .filter(|a| !a.starts_with("--"))
            .cloned()
            .collect::<Vec<_>>()
            .join("\n");
        if try_forward_to_existing(IPC_MAGIC_OPEN, &joined) {
            return;
        }
    }

    unsafe {
        // Per-Monitor V2 DPI awareness ensures razor-sharp DirectWrite text & Shell icons at any scale.
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        // OLE STA initialization is required for Shell icons, IContextMenu, Clipboard, and Drag&Drop.
        let _ = OleInitialize(None);
    }

    dwm::set_app_dark_mode_menus(dwm::detect_system_theme().is_dark());
    i18n::init_from_system();
    if is_default_explorer_active() {
        unsafe {
            let _ = SetCurrentProcessExplicitAppUserModelID(w!("Microsoft.Windows.Explorer"));
        }
    }
    let (initial_loc, select_file) = parse_open_args(&raw_args);
    let result = window::run(initial_loc, select_file, is_background);

    unsafe {
        OleUninitialize();
    }

    if let Err(err) = result {
        eprintln!("Rustplorer error: {:?}", err);
    }
}
