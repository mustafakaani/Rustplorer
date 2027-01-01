use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::ptr;

use windows::core::{
    implement, w, Interface, HSTRING, PCSTR, PCWSTR, Ref, Result as WinResult, HRESULT,
};
use windows::ApplicationModel::DataTransfer::{
    DataRequestedEventArgs, DataTransferManager,
};
use windows::Foundation::TypedEventHandler;
use windows::Storage::{IStorageItem, StorageFile, StorageFolder};
use windows_collections::IIterable;
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
use windows::Win32::Foundation::{
    DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, E_FAIL, GENERIC_READ,
    HANDLE, HGLOBAL, HWND, NO_ERROR, POINTL, SIZE, S_OK,
};
use windows::Win32::Graphics::Gdi::{DeleteObject, HPALETTE};
use windows::Win32::NetworkManagement::WNet::{
    WNetConnectionDialog, WNetDisconnectDialog, RESOURCETYPE_DISK,
};
use windows::Win32::Graphics::Imaging::{
    GUID_WICPixelFormat32bppPBGRA, IWICBitmapSource, IWICImagingFactory,
    WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom,
    WICBitmapUseAlpha, WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL};
use windows::Win32::System::Com::{
    CoTaskMemFree, IDataObject, DVASPECT_CONTENT, FORMATETC, STGMEDIUM, TYMED_HGLOBAL,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GHND, GMEM_MOVEABLE};
use windows::Win32::System::Ole::{
    DoDragDrop, IDropSource, IDropSource_Impl, IDropTarget, IDropTarget_Impl, ReleaseStgMedium,
    CF_HDROP, CF_UNICODETEXT, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE,
    DROPEFFECT_NONE,
};
use windows::Win32::System::SystemServices::{MK_CONTROL, MK_LBUTTON, MK_SHIFT, MODIFIERKEYS_FLAGS};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    DragQueryFileW, ExtractIconExW, IContextMenu, IShellFolder, IShellItemImageFactory,
    SHBindToParent, SHChangeNotify, SHCreateItemFromParsingName, SHEmptyRecycleBinW,
    SHFileOperationW, SHFormatDrive, SHGetFileInfoW,
    SHGetStockIconInfo, SHOpenWithDialog, SHParseDisplayName, ShellExecuteExW,
    CMINVOKECOMMANDINFOEX, CMF_EXPLORE, CMF_NORMAL, DROPFILES, FOF_ALLOWUNDO,
    FOF_NOCONFIRMMKDIR, FOF_RENAMEONCOLLISION, FO_COPY, FO_DELETE, FO_MOVE, HDROP,
    OAIF_ALLOW_REGISTRATION, OAIF_EXEC, OPENASINFO, SEE_MASK_IDLIST, SEE_MASK_INVOKEIDLIST,
    SEE_MASK_UNICODE, SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHELLEXECUTEINFOW, SHFILEINFOW,
    SHFILEOPSTRUCTW, SHFMT_ID_DEFAULT,
    SHFMT_OPT, SHGFI_ICON, SHGFI_LARGEICON, SHGFI_SMALLICON,
    SHGFI_USEFILEATTRIBUTES, SHGSI_ICON, SHGSI_LARGEICON, SHGSI_SMALLICON, SHSTOCKICONINFO,
    SIID_DESKTOPPC, SIID_FOLDER, SIID_IMAGEFILES, SIID_MYNETWORK, SIID_RECYCLER,
    SIIGBF_BIGGERSIZEOK,
    SIIGBF_ICONONLY, SIIGBF_RESIZETOFIT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreatePopupMenu, DestroyIcon, DestroyMenu, PostMessageW, TrackPopupMenuEx, HICON,
    SW_SHOWNORMAL, TPM_LEFTALIGN, TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_APP,
};

/// Custom window message posted when files are dropped via OLE `IDropTarget`.
pub const WM_EXPLORER_DROP_FILES: u32 = WM_APP + 10;

/// Custom window message posted when background network discovery completes.
pub const WM_NETWORK_DISCOVERY_DONE: u32 = WM_APP + 12;

/// Custom window message posted continuously while files are dragged over the window.
pub const WM_EXPLORER_DRAG_OVER: u32 = WM_APP + 19;

/// Custom window message posted when a drag leaves the window or ends.
pub const WM_EXPLORER_DRAG_LEAVE: u32 = WM_APP + 20;

/// Payload transferred on `WM_EXPLORER_DRAG_OVER` (`lParam` = `Box::into_raw`).
#[derive(Debug, Clone, Copy)]
pub struct DragHoverPayload {
    pub screen_x: i32,
    pub screen_y: i32,
    pub is_move: bool,
}

/// Payload transferred on `WM_EXPLORER_DROP_FILES` (`lParam` = `Box::into_raw`).
pub struct DropPayload {
    pub paths: Vec<PathBuf>,
    pub screen_x: i32,
    pub screen_y: i32,
    pub is_move: bool,
}

fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn to_double_null_paths(paths: &[PathBuf]) -> Vec<u16> {
    let mut buf = Vec::new();
    for p in paths {
        buf.extend(p.to_string_lossy().encode_utf16());
        buf.push(0);
    }
    buf.push(0);
    buf
}

fn hicon_to_pbgra(hicon: HICON, wic: &IWICImagingFactory) -> Option<(u32, u32, Vec<u8>)> {
    if hicon.is_invalid() {
        return None;
    }
    unsafe {
        let bitmap_res = wic.CreateBitmapFromHICON(hicon);
        let _ = DestroyIcon(hicon);
        let wic_bmp = bitmap_res.ok()?;

        let converter = wic.CreateFormatConverter().ok()?;
        let source: IWICBitmapSource = wic_bmp.cast().ok()?;
        converter
            .Initialize(
                &source,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )
            .ok()?;

        let mut w = 0u32;
        let mut h = 0u32;
        converter.GetSize(&mut w, &mut h).ok()?;
        if w == 0 || h == 0 {
            return None;
        }
        let stride = w * 4;
        let mut pixels = vec![0u8; (stride * h) as usize];
        converter.CopyPixels(ptr::null(), stride, &mut pixels).ok()?;
        Some((w, h, pixels))
    }
}

/// Extracts a native Win32 Shell icon (or stock icon for Home/This PC/Network) as 32bpp PBGRA.
pub fn extract_shell_icon_pbgra(
    icon_key: &str,
    large: bool,
    wic: &IWICImagingFactory,
) -> Option<(u32, u32, Vec<u8>)> {
    unsafe {
        // Stock icons matching Windows 11 Explorer's native Home, Gallery, This PC, and Network icons
        if icon_key == "__THIS_PC__" || icon_key == "__NETWORK__" || icon_key == "__RECYCLE_BIN__"
        {
            let siid = match icon_key {
                "__THIS_PC__" => SIID_DESKTOPPC,
                "__RECYCLE_BIN__" => SIID_RECYCLER,
                _ => SIID_MYNETWORK,
            };
            let mut sii = SHSTOCKICONINFO {
                cbSize: std::mem::size_of::<SHSTOCKICONINFO>() as u32,
                ..Default::default()
            };
            let flag = SHGSI_ICON | if large { SHGSI_LARGEICON } else { SHGSI_SMALLICON };
            if SHGetStockIconInfo(siid, flag, &mut sii).is_ok() && !sii.hIcon.is_invalid() {
                return hicon_to_pbgra(sii.hIcon, wic);
            }
        } else if icon_key == "__GALLERY__" {
            // Exact Windows 11 Gallery CLSID {e88865ea-0e1c-4e20-9aa6-edcd0212c87c} DefaultIcon
            let mut h_lg = HICON::default();
            let mut h_sm = HICON::default();
            let extracted = ExtractIconExW(
                w!("shell32.dll"),
                -51586,
                if large { Some(&mut h_lg) } else { None },
                if large { None } else { Some(&mut h_sm) },
                1,
            );
            let chosen = if large { h_lg } else { h_sm };
            if extracted > 0 && !chosen.is_invalid() {
                return hicon_to_pbgra(chosen, wic);
            }
            let mut sii = SHSTOCKICONINFO {
                cbSize: std::mem::size_of::<SHSTOCKICONINFO>() as u32,
                ..Default::default()
            };
            let flag = SHGSI_ICON | if large { SHGSI_LARGEICON } else { SHGSI_SMALLICON };
            if SHGetStockIconInfo(SIID_IMAGEFILES, flag, &mut sii).is_ok() && !sii.hIcon.is_invalid() {
                return hicon_to_pbgra(sii.hIcon, wic);
            }
        } else if icon_key == "__HOME__" {
            let mut h_lg = HICON::default();
            let mut h_sm = HICON::default();
            let extracted = ExtractIconExW(
                w!("shell32.dll"),
                -51380,
                if large { Some(&mut h_lg) } else { None },
                if large { None } else { Some(&mut h_sm) },
                1,
            );
            let chosen = if large { h_lg } else { h_sm };
            if extracted > 0 && !chosen.is_invalid() {
                return hicon_to_pbgra(chosen, wic);
            }
            let mut sii = SHSTOCKICONINFO {
                cbSize: std::mem::size_of::<SHSTOCKICONINFO>() as u32,
                ..Default::default()
            };
            let flag = SHGSI_ICON | if large { SHGSI_LARGEICON } else { SHGSI_SMALLICON };
            if SHGetStockIconInfo(SIID_FOLDER, flag, &mut sii).is_ok() && !sii.hIcon.is_invalid() {
                return hicon_to_pbgra(sii.hIcon, wic);
            }
        }

        let mut sfi = SHFILEINFOW::default();
        let size_flag = if large {
            SHGFI_LARGEICON
        } else {
            SHGFI_SMALLICON
        };

        let (wide_path, attrs, flags) = if icon_key == "__DIR__" {
            (
                to_wide_null("folder"),
                FILE_ATTRIBUTE_DIRECTORY,
                SHGFI_ICON | size_flag | SHGFI_USEFILEATTRIBUTES,
            )
        } else if icon_key == "__FILE__" {
            (
                to_wide_null("file"),
                FILE_ATTRIBUTE_NORMAL,
                SHGFI_ICON | size_flag | SHGFI_USEFILEATTRIBUTES,
            )
        } else if let Some(real_path) = icon_key.strip_prefix("__PATH__:") {
            (
                to_wide_null(real_path),
                FILE_ATTRIBUTE_NORMAL,
                SHGFI_ICON | size_flag,
            )
        } else if let Some(drive_path) = icon_key.strip_prefix("__DRIVE__:") {
            (
                to_wide_null(drive_path),
                FILE_ATTRIBUTE_DIRECTORY,
                SHGFI_ICON | size_flag,
            )
        } else {
            let dummy = format!("file{}", icon_key);
            (
                to_wide_null(&dummy),
                FILE_ATTRIBUTE_NORMAL,
                SHGFI_ICON | size_flag | SHGFI_USEFILEATTRIBUTES,
            )
        };

        let res = SHGetFileInfoW(
            PCWSTR(wide_path.as_ptr()),
            attrs,
            Some(&mut sfi),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            flags,
        );
        if res == 0 || sfi.hIcon.is_invalid() {
            return None;
        }
        hicon_to_pbgra(sfi.hIcon, wic)
    }
}

/// Returns true for image extensions supported by our WIC thumbnail decoder.
pub fn is_thumbnail_image_ext(ext: &str) -> bool {
    matches!(
        ext,
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "ico" | "tiff" | "tif"
    )
}

/// Returns true for video extensions whose preview frame comes from `IShellItemImageFactory`.
#[allow(dead_code)]
pub fn is_video_ext(ext: &str) -> bool {
    matches!(
        ext,
        "mp4" | "mkv" | "avi" | "mov" | "webm" | "wmv" | "m4v" | "mpg" | "mpeg" | "flv" | "ts"
    )
}

/// Extracts a native Windows Shell thumbnail via `IShellItemImageFactory::GetImage`.
/// Returns real video frame previews, folder icons with peeking contents, custom `desktop.ini`
/// folder icons, and cached photo/PDF thumbnails.
pub fn extract_shell_thumbnail_pbgra(
    path: &Path,
    target_px: i32,
    wic: &IWICImagingFactory,
) -> Option<(u32, u32, Vec<u8>)> {
    let wide = to_wide_null(&path.to_string_lossy());
    let sz = target_px.max(16);
    unsafe {
        let factory: IShellItemImageFactory =
            SHCreateItemFromParsingName(PCWSTR(wide.as_ptr()), None).ok()?;
        let hbmp = factory
            .GetImage(
                SIZE { cx: sz, cy: sz },
                SIIGBF_RESIZETOFIT | SIIGBF_BIGGERSIZEOK,
            )
            .ok()?;
        if hbmp.is_invalid() {
            return None;
        }
        let bmp_res = wic.CreateBitmapFromHBITMAP(hbmp, HPALETTE::default(), WICBitmapUseAlpha);
        let _ = DeleteObject(hbmp.into());
        let wic_bmp = bmp_res.ok()?;

        let converter = wic.CreateFormatConverter().ok()?;
        let source: IWICBitmapSource = wic_bmp.cast().ok()?;
        converter
            .Initialize(
                &source,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )
            .ok()?;

        let mut dw = 0u32;
        let mut dh = 0u32;
        converter.GetSize(&mut dw, &mut dh).ok()?;
        if dw == 0 || dh == 0 {
            return None;
        }
        let stride = dw * 4;
        let mut pixels = vec![0u8; (stride * dh) as usize];
        converter.CopyPixels(ptr::null(), stride, &mut pixels).ok()?;
        Some((dw, dh, pixels))
    }
}

/// Decodes and scales a real image thumbnail into 32bpp PBGRA using WIC.
pub fn extract_image_thumbnail_pbgra(
    path: &Path,
    max_dim: u32,
    wic: &IWICImagingFactory,
) -> Option<(u32, u32, Vec<u8>)> {
    let wide = to_wide_null(&path.to_string_lossy());
    unsafe {
        let decoder = wic
            .CreateDecoderFromFilename(
                PCWSTR(wide.as_ptr()),
                None,
                GENERIC_READ,
                WICDecodeMetadataCacheOnDemand,
            )
            .ok()?;
        let frame = decoder.GetFrame(0).ok()?;
        let mut sw = 0u32;
        let mut sh = 0u32;
        frame.GetSize(&mut sw, &mut sh).ok()?;
        if sw == 0 || sh == 0 {
            return None;
        }

        let target_max = max_dim.max(16);
        let source: IWICBitmapSource = if sw > target_max || sh > target_max {
            let scale = (target_max as f32 / sw.max(sh) as f32).min(1.0);
            let dw = ((sw as f32 * scale).round() as u32).max(1);
            let dh = ((sh as f32 * scale).round() as u32).max(1);
            let scaler = wic.CreateBitmapScaler().ok()?;
            let frame_src: IWICBitmapSource = frame.cast().ok()?;
            scaler
                .Initialize(&frame_src, dw, dh, WICBitmapInterpolationModeFant)
                .ok()?;
            scaler.cast().ok()?
        } else {
            frame.cast().ok()?
        };

        let converter = wic.CreateFormatConverter().ok()?;
        converter
            .Initialize(
                &source,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )
            .ok()?;

        let mut dw = 0u32;
        let mut dh = 0u32;
        converter.GetSize(&mut dw, &mut dh).ok()?;
        if dw == 0 || dh == 0 {
            return None;
        }
        let stride = dw * 4;
        let mut pixels = vec![0u8; (stride * dh) as usize];
        converter.CopyPixels(ptr::null(), stride, &mut pixels).ok()?;
        Some((dw, dh, pixels))
    }
}

/// Launches the native Windows "Create Shortcut" wizard inside `dir`.
pub fn launch_new_shortcut_wizard(hwnd: HWND, dir: &Path) {
    let params = to_wide_null(&format!("appwiz.cpl,NewLinkHere {}", dir.to_string_lossy()));
    let mut sei = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        hwnd,
        lpVerb: w!("open"),
        lpFile: w!("rundll32.exe"),
        lpParameters: PCWSTR(params.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe {
        let _ = ShellExecuteExW(&mut sei);
    }
}

/// Opens the native Windows "Map Network Drive" dialog.
pub fn map_network_drive_dialog(hwnd: HWND) -> bool {
    unsafe { WNetConnectionDialog(hwnd, RESOURCETYPE_DISK.0) == NO_ERROR }
}

/// Opens the native Windows "Disconnect Network Drive" dialog.
pub fn disconnect_network_drive_dialog(hwnd: HWND) -> bool {
    unsafe { WNetDisconnectDialog(Some(hwnd), RESOURCETYPE_DISK.0) == NO_ERROR }
}

/// Launches the native Windows "Add Network Location" wizard.
pub fn add_network_location_wizard(hwnd: HWND) {
    let mut sei = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        hwnd,
        lpVerb: w!("open"),
        lpFile: w!("rundll32.exe"),
        lpParameters: w!("shwebsvc.dll,AddNetPlaceRunDll"),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe {
        let _ = ShellExecuteExW(&mut sei);
    }
}

/// Opens the classic Windows Network and Sharing Center.
pub fn open_network_and_sharing_center(hwnd: HWND) {
    let mut sei = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        hwnd,
        lpVerb: w!("open"),
        lpFile: w!("control.exe"),
        lpParameters: w!("/name Microsoft.NetworkAndSharingCenter"),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe {
        let _ = ShellExecuteExW(&mut sei);
    }
}

/// Opens Windows Advanced sharing settings (Network discovery / File and printer sharing).
pub fn open_advanced_sharing_settings(hwnd: HWND) {
    let mut sei = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        hwnd,
        lpVerb: w!("open"),
        lpFile: w!("control.exe"),
        lpParameters: w!("/name Microsoft.NetworkAndSharingCenter /page Advanced"),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe {
        let _ = ShellExecuteExW(&mut sei);
    }
}

/// Opens the native Windows Folder Options dialog.
pub fn open_folder_options(hwnd: HWND) {
    let mut sei = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        hwnd,
        lpVerb: w!("open"),
        lpFile: w!("rundll32.exe"),
        lpParameters: w!("shell32.dll,Options_RunDLL 0"),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe {
        let _ = ShellExecuteExW(&mut sei);
    }
}

/// Opens Windows Network & internet settings.
#[allow(dead_code)]
pub fn open_network_settings(hwnd: HWND) {
    let mut sei = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        hwnd,
        lpVerb: w!("open"),
        lpFile: w!("ms-settings:network-status"),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe {
        let _ = ShellExecuteExW(&mut sei);
    }
}

/// Opens Windows Computer Management (`compmgmt.msc`).
pub fn open_computer_management(hwnd: HWND) {
    let mut sei = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        hwnd,
        lpVerb: w!("open"),
        lpFile: w!("compmgmt.msc"),
        lpParameters: w!("/s"),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe {
        let _ = ShellExecuteExW(&mut sei);
    }
}

/// Opens Windows System > About settings (modern This PC Properties).
pub fn open_this_pc_properties(hwnd: HWND) {
    let mut sei = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        hwnd,
        lpVerb: w!("open"),
        lpFile: w!("ms-settings:about"),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe {
        let _ = ShellExecuteExW(&mut sei);
    }
}

/// Opens a file inside a Shell namespace (e.g. MTP/PTP phone) using its absolute `ITEMIDLIST`.
pub fn open_shell_pidl(hwnd: HWND, pidl_bytes: &[u8]) {
    if pidl_bytes.is_empty() {
        return;
    }
    let mut sei = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_IDLIST,
        hwnd,
        lpVerb: w!("open"),
        lpIDList: pidl_bytes.as_ptr() as *mut c_void,
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe {
        let _ = ShellExecuteExW(&mut sei);
    }
}

/// Opens a file or folder with its default Windows handler.
pub fn open_path(hwnd: HWND, path: &Path) {
    let wide = to_wide_null(&path.to_string_lossy());
    let mut sei = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: 0,
        hwnd,
        lpVerb: w!("open"),
        lpFile: PCWSTR(wide.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe {
        let _ = ShellExecuteExW(&mut sei);
    }
}

/// Returns true for file extensions that support "Run as administrator" (`runas` verb).
pub fn is_runas_ext(ext: &str) -> bool {
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "exe" | "bat" | "cmd" | "com" | "msi" | "msc" | "lnk"
    )
}

/// Launches an executable/script/shortcut elevated via UAC (`runas` verb).
pub fn run_as_administrator(hwnd: HWND, path: &Path) {
    let wide = to_wide_null(&path.to_string_lossy());
    let dir_wide = path.parent().map(|p| to_wide_null(&p.to_string_lossy()));
    let lp_dir = dir_wide
        .as_ref()
        .map(|d| PCWSTR(d.as_ptr()))
        .unwrap_or(PCWSTR::null());
    let mut sei = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: 0,
        hwnd,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(wide.as_ptr()),
        lpDirectory: lp_dir,
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe {
        let _ = ShellExecuteExW(&mut sei);
    }
}

/// Removes all HKCU Rustplorer default-handler registrations & autostart entry,
/// notifies Windows Shell, and reopens stock Windows 11 File Explorer.
pub fn restore_default_windows_explorer(reopen_arg: Option<&str>) {
    use windows::Win32::System::Registry::{
        RegCloseKey, RegDeleteTreeW, RegDeleteValueW, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER,
        KEY_SET_VALUE,
    };

    const KEYS: [&str; 9] = [
        "Software\\Classes\\Folder\\shell\\open",
        "Software\\Classes\\Folder\\shell\\explore",
        "Software\\Classes\\Folder\\shell\\opennewwindow",
        "Software\\Classes\\Folder\\shell\\opennewtab",
        "Software\\Classes\\Folder\\shell\\opennewprocess",
        "Software\\Classes\\Directory\\shell\\open",
        "Software\\Classes\\Directory\\shell\\opennewwindow",
        "Software\\Classes\\CLSID\\{8A4E6F10-7C2B-4F31-9B45-2E8C7D1A90F3}",
        "Software\\Classes\\CLSID\\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}",
    ];

    unsafe {
        for sub in KEYS {
            let wide = to_wide_null(sub);
            let _ = RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(wide.as_ptr()));
        }

        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run"),
            None,
            KEY_SET_VALUE,
            &mut hkey,
        )
        .is_ok()
        {
            let _ = RegDeleteValueW(hkey, w!("Rustplorer"));
            let _ = RegCloseKey(hkey);
        }

        SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
    }

    let mut cmd = std::process::Command::new("explorer.exe");
    if let Some(arg) = reopen_arg {
        cmd.arg(arg);
    }
    let _ = cmd.spawn();

    // Remove the self-installed copy in %LOCALAPPDATA%\Rustplorer\app after this process exits.
    if let Some(base) = std::env::var_os("LOCALAPPDATA") {
        let app_dir = PathBuf::from(base).join("Rustplorer").join("app");
        if app_dir.exists() {
            use std::os::windows::process::CommandExt;
            let pid = std::process::id();
            let escaped = app_dir.to_string_lossy().replace('\'', "''");
            let ps_cmd = format!(
                "try {{ Wait-Process -Id {} -Timeout 10 -ErrorAction SilentlyContinue }} catch {{}}; Start-Sleep -Milliseconds 350; Remove-Item -LiteralPath '{}' -Recurse -Force -ErrorAction SilentlyContinue",
                pid, escaped
            );
            let _ = std::process::Command::new("powershell.exe")
                .args([
                    "-NoProfile",
                    "-NonInteractive",
                    "-WindowStyle",
                    "Hidden",
                    "-Command",
                    &ps_cmd,
                ])
                .creation_flags(0x0800_0000)
                .spawn();
        }
    }
}

/// Opens the native Windows Properties dialog for a file or folder (`Alt+Enter`).
pub fn show_properties(hwnd: HWND, path: &Path) {
    let wide = to_wide_null(&path.to_string_lossy());
    let mut sei = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_INVOKEIDLIST,
        hwnd,
        lpVerb: w!("properties"),
        lpFile: PCWSTR(wide.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe {
        let _ = ShellExecuteExW(&mut sei);
    }
}

/// Deletes files to the Recycle Bin (`permanent == false`) or permanently (`Shift+Delete`).
pub fn delete_paths(hwnd: HWND, paths: &[PathBuf], permanent: bool) -> bool {
    if paths.is_empty() {
        return false;
    }
    let from = to_double_null_paths(paths);
    let mut flags: u16 = 0;
    if !permanent {
        flags |= FOF_ALLOWUNDO.0 as u16;
    }
    let mut op = SHFILEOPSTRUCTW {
        hwnd,
        wFunc: FO_DELETE,
        pFrom: PCWSTR(from.as_ptr()),
        pTo: PCWSTR::null(),
        fFlags: flags,
        ..Default::default()
    };
    unsafe { SHFileOperationW(&mut op) == 0 && !op.fAnyOperationsAborted.as_bool() }
}

/// Copies or moves files using the native Shell progress UI (`SHFileOperationW`).
/// Same-folder copies automatically pass `FOF_RENAMEONCOLLISION` to create `"Name - Copy"` without Skip/Replace dialogs.
pub fn copy_or_move_paths(hwnd: HWND, sources: &[PathBuf], dest_dir: &Path, is_move: bool) -> bool {
    if sources.is_empty() {
        return false;
    }

    let run_op = |srcs: &[PathBuf], rename_on_collision: bool| -> bool {
        let from = to_double_null_paths(srcs);
        let to = to_double_null_paths(&[dest_dir.to_path_buf()]);
        let mut flags = (FOF_ALLOWUNDO | FOF_NOCONFIRMMKDIR).0 as u16;
        if rename_on_collision {
            flags |= FOF_RENAMEONCOLLISION.0 as u16;
        }
        let mut op = SHFILEOPSTRUCTW {
            hwnd,
            wFunc: if is_move { FO_MOVE } else { FO_COPY },
            pFrom: PCWSTR(from.as_ptr()),
            pTo: PCWSTR(to.as_ptr()),
            fFlags: flags,
            ..Default::default()
        };
        unsafe { SHFileOperationW(&mut op) == 0 && !op.fAnyOperationsAborted.as_bool() }
    };

    if is_move {
        return run_op(sources, false);
    }

    let dest_norm = dest_dir
        .to_string_lossy()
        .trim_end_matches('\\')
        .to_ascii_lowercase();
    let mut same_dir = Vec::new();
    let mut other_dir = Vec::new();
    for src in sources {
        let parent_norm = src
            .parent()
            .map(|p| p.to_string_lossy().trim_end_matches('\\').to_ascii_lowercase())
            .unwrap_or_default();
        if !dest_norm.is_empty() && parent_norm == dest_norm {
            same_dir.push(src.clone());
        } else {
            other_dir.push(src.clone());
        }
    }

    let mut ok = true;
    if !same_dir.is_empty() {
        ok &= run_op(&same_dir, true);
    }
    if !other_dir.is_empty() {
        ok &= run_op(&other_dir, false);
    }
    ok
}

/// Places Unicode text onto the Windows clipboard (e.g., "Copy as path").
pub fn set_clipboard_text(hwnd: HWND, text: &str) -> bool {
    unsafe {
        if OpenClipboard(Some(hwnd)).is_err() {
            return false;
        }
        let _ = EmptyClipboard();
        let wide = to_wide_null(text);
        let bytes = wide.len() * std::mem::size_of::<u16>();
        let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE, bytes) else {
            let _ = CloseClipboard();
            return false;
        };
        let ptr = GlobalLock(hmem);
        if !ptr.is_null() {
            ptr::copy_nonoverlapping(wide.as_ptr(), ptr as *mut u16, wide.len());
            let _ = GlobalUnlock(hmem);
            let _ = SetClipboardData(CF_UNICODETEXT.0 as u32, Some(HANDLE(hmem.0)));
        }
        let _ = CloseClipboard();
        true
    }
}

/// Reads Unicode text from the Windows clipboard.
pub fn get_clipboard_text(hwnd: HWND) -> Option<String> {
    unsafe {
        if IsClipboardFormatAvailable(CF_UNICODETEXT.0 as u32).is_err() {
            return None;
        }
        if OpenClipboard(Some(hwnd)).is_err() {
            return None;
        }
        let result = (|| {
            let handle = GetClipboardData(CF_UNICODETEXT.0 as u32).ok()?;
            let hglobal = HGLOBAL(handle.0);
            let ptr = GlobalLock(hglobal) as *const u16;
            if ptr.is_null() {
                return None;
            }
            let mut len = 0usize;
            while *ptr.add(len) != 0 {
                len += 1;
            }
            let s = String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len));
            let _ = GlobalUnlock(hglobal);
            Some(s)
        })();
        let _ = CloseClipboard();
        result
    }
}

/// Places Explorer-compatible `CF_HDROP` + `"Preferred DropEffect"` onto the clipboard.
pub fn set_clipboard_files(hwnd: HWND, paths: &[PathBuf], is_cut: bool) -> bool {
    if paths.is_empty() {
        return false;
    }
    unsafe {
        if OpenClipboard(Some(hwnd)).is_err() {
            return false;
        }
        let _ = EmptyClipboard();

        let wide_list = to_double_null_paths(paths);
        let header_size = std::mem::size_of::<DROPFILES>();
        let data_bytes = wide_list.len() * std::mem::size_of::<u16>();

        if let Ok(hmem) = GlobalAlloc(GHND, header_size + data_bytes) {
            let ptr = GlobalLock(hmem) as *mut u8;
            if !ptr.is_null() {
                let df = DROPFILES {
                    pFiles: header_size as u32,
                    fWide: true.into(),
                    ..Default::default()
                };
                ptr::write(ptr as *mut DROPFILES, df);
                ptr::copy_nonoverlapping(
                    wide_list.as_ptr() as *const u8,
                    ptr.add(header_size),
                    data_bytes,
                );
                let _ = GlobalUnlock(hmem);
                let _ = SetClipboardData(CF_HDROP.0 as u32, Some(HANDLE(hmem.0)));
            }
        }

        let fmt_effect = RegisterClipboardFormatW(w!("Preferred DropEffect"));
        if fmt_effect != 0 {
            if let Ok(heff) = GlobalAlloc(GHND, std::mem::size_of::<u32>()) {
                let ptr = GlobalLock(heff) as *mut u32;
                if !ptr.is_null() {
                    *ptr = if is_cut {
                        DROPEFFECT_MOVE.0
                    } else {
                        DROPEFFECT_COPY.0
                    };
                    let _ = GlobalUnlock(heff);
                    let _ = SetClipboardData(fmt_effect, Some(HANDLE(heff.0)));
                }
            }
        }

        let _ = CloseClipboard();
        true
    }
}

pub fn has_clipboard_files() -> bool {
    unsafe { IsClipboardFormatAvailable(CF_HDROP.0 as u32).is_ok() }
}

/// Reads `CF_HDROP` + `"Preferred DropEffect"` from clipboard and pastes into `dest_dir`.
pub fn paste_clipboard_files(hwnd: HWND, dest_dir: &Path) -> bool {
    let mut files = Vec::new();
    let mut is_move = false;

    unsafe {
        if IsClipboardFormatAvailable(CF_HDROP.0 as u32).is_err() {
            return false;
        }
        if OpenClipboard(Some(hwnd)).is_err() {
            return false;
        }

        if let Ok(handle) = GetClipboardData(CF_HDROP.0 as u32) {
            let hdrop = HDROP(handle.0);
            let count = DragQueryFileW(hdrop, u32::MAX, None);
            for i in 0..count {
                let len = DragQueryFileW(hdrop, i, None);
                if len == 0 {
                    continue;
                }
                let mut buf = vec![0u16; (len + 1) as usize];
                DragQueryFileW(hdrop, i, Some(&mut buf));
                let s = String::from_utf16_lossy(&buf[..len as usize]);
                files.push(PathBuf::from(s));
            }
        }

        let fmt_effect = RegisterClipboardFormatW(w!("Preferred DropEffect"));
        if fmt_effect != 0 {
            if let Ok(heff) = GetClipboardData(fmt_effect) {
                let hglobal = HGLOBAL(heff.0);
                let ptr = GlobalLock(hglobal) as *const u32;
                if !ptr.is_null() {
                    let eff = *ptr;
                    is_move = (eff & DROPEFFECT_MOVE.0) != 0 && (eff & DROPEFFECT_COPY.0) == 0;
                    let _ = GlobalUnlock(hglobal);
                }
            }
        }

        let _ = CloseClipboard();
    }

    if files.is_empty() {
        return false;
    }
    copy_or_move_paths(hwnd, &files, dest_dir, is_move)
}

/// Invokes the native classic Win32 `IContextMenu` shell extensions ("Show more options" / `Shift+F10`).
/// Shows the native Win32 Shell `IContextMenu` directly from an absolute PIDL
/// (required for virtual folders like Recycle Bin and MTP/PTP devices).
pub fn show_native_shell_context_menu_pidl(
    hwnd: HWND,
    abs_pidl_bytes: &[u8],
    screen_x: i32,
    screen_y: i32,
) {
    if abs_pidl_bytes.is_empty() {
        return;
    }
    unsafe {
        let pidl = abs_pidl_bytes.as_ptr() as *const ITEMIDLIST;
        let mut child_pidl: *mut ITEMIDLIST = ptr::null_mut();
        let Ok(folder): WinResult<IShellFolder> = SHBindToParent(pidl, Some(&mut child_pidl)) else {
            return;
        };
        let children = [child_pidl as *const ITEMIDLIST];
        let Ok(cm): WinResult<IContextMenu> = folder.GetUIObjectOf(hwnd, &children, None) else {
            return;
        };
        let Ok(hmenu) = CreatePopupMenu() else {
            return;
        };
        let _ = cm.QueryContextMenu(hmenu, 0, 1, 0x7FFF, CMF_NORMAL | CMF_EXPLORE);
        let cmd = TrackPopupMenuEx(
            hmenu,
            (TPM_LEFTALIGN | TPM_RIGHTBUTTON | TPM_RETURNCMD).0,
            screen_x,
            screen_y,
            hwnd,
            None,
        );
        if cmd.0 > 0 {
            let id = (cmd.0 - 1) as usize;
            let ici = CMINVOKECOMMANDINFOEX {
                cbSize: std::mem::size_of::<CMINVOKECOMMANDINFOEX>() as u32,
                fMask: SEE_MASK_UNICODE,
                hwnd,
                lpVerb: PCSTR(id as *const u8),
                lpVerbW: PCWSTR(id as *const u16),
                nShow: SW_SHOWNORMAL.0,
                ..Default::default()
            };
            let _ = cm.InvokeCommand(&ici as *const CMINVOKECOMMANDINFOEX as *const _);
        }
        let _ = DestroyMenu(hmenu);
    }
}

/// Empties the Windows Recycle Bin with the standard confirmation dialog.
pub fn empty_recycle_bin(hwnd: HWND) {
    unsafe {
        let _ = SHEmptyRecycleBinW(Some(hwnd), None, 0);
    }
}

/// Invokes a shell verb (e.g. `"undelete"`, `"delete"`) on one or more virtual shell items
/// (such as Recycle Bin entries) belonging to the same parent `IShellFolder`.
pub fn invoke_shell_pidls_verb(hwnd: HWND, abs_pidls: &[Vec<u8>], verb_a: PCSTR, verb_w: PCWSTR) {
    let valid: Vec<&[u8]> = abs_pidls
        .iter()
        .map(|v| v.as_slice())
        .filter(|b| !b.is_empty())
        .collect();
    if valid.is_empty() {
        return;
    }
    unsafe {
        let mut child_first: *mut ITEMIDLIST = ptr::null_mut();
        let Ok(folder): WinResult<IShellFolder> =
            SHBindToParent(valid[0].as_ptr() as *const ITEMIDLIST, Some(&mut child_first))
        else {
            return;
        };
        let mut children: Vec<*const ITEMIDLIST> = Vec::with_capacity(valid.len());
        children.push(child_first as *const ITEMIDLIST);
        for bytes in &valid[1..] {
            let mut child: *mut ITEMIDLIST = ptr::null_mut();
            if SHBindToParent::<IShellFolder>(bytes.as_ptr() as *const ITEMIDLIST, Some(&mut child))
                .is_ok()
                && !child.is_null()
            {
                children.push(child as *const ITEMIDLIST);
            }
        }
        let Ok(cm): WinResult<IContextMenu> = folder.GetUIObjectOf(hwnd, &children, None) else {
            return;
        };
        let Ok(hmenu) = CreatePopupMenu() else {
            return;
        };
        let _ = cm.QueryContextMenu(hmenu, 0, 1, 0x7FFF, CMF_NORMAL);
        let ici = CMINVOKECOMMANDINFOEX {
            cbSize: std::mem::size_of::<CMINVOKECOMMANDINFOEX>() as u32,
            fMask: SEE_MASK_UNICODE,
            hwnd,
            lpVerb: verb_a,
            lpVerbW: verb_w,
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        let _ = cm.InvokeCommand(&ici as *const CMINVOKECOMMANDINFOEX as *const _);
        let _ = DestroyMenu(hmenu);
    }
}

/// Restores one or more Recycle Bin items to their original locations.
pub fn restore_recycle_bin_pidls(hwnd: HWND, abs_pidls: &[Vec<u8>]) {
    invoke_shell_pidls_verb(hwnd, abs_pidls, windows::core::s!("undelete"), w!("undelete"));
}

/// Permanently deletes one or more Recycle Bin items (with standard shell prompt).
pub fn delete_recycle_bin_pidls(hwnd: HWND, abs_pidls: &[Vec<u8>]) {
    invoke_shell_pidls_verb(hwnd, abs_pidls, windows::core::s!("delete"), w!("delete"));
}

/// Resolves the target path of a Windows `.lnk` shortcut using COM `IShellLinkW` + `IPersistFile`.
pub fn resolve_shortcut_target(lnk_path: &Path) -> Option<PathBuf> {
    use windows::Win32::System::Com::{
        CoCreateInstance, IPersistFile, CLSCTX_INPROC_SERVER, STGM_READ,
    };
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};

    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        let pf: IPersistFile = link.cast().ok()?;
        let wide = to_wide_null(&lnk_path.to_string_lossy());
        pf.Load(PCWSTR(wide.as_ptr()), STGM_READ).ok()?;
        let mut buf = [0u16; 1024];
        link.GetPath(&mut buf, ptr::null_mut(), 0).ok()?;
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let target = String::from_utf16_lossy(&buf[..len]);
        if target.is_empty() {
            None
        } else {
            Some(PathBuf::from(target))
        }
    }
}

pub fn show_native_shell_context_menu(hwnd: HWND, path: &Path, screen_x: i32, screen_y: i32) {
    unsafe {
        let wide = to_wide_null(&path.to_string_lossy());
        let mut pidl: *mut ITEMIDLIST = ptr::null_mut();
        if SHParseDisplayName(PCWSTR(wide.as_ptr()), None, &mut pidl, 0, None).is_err()
            || pidl.is_null()
        {
            return;
        }

        let mut child_pidl: *mut ITEMIDLIST = ptr::null_mut();
        let folder_res: WinResult<IShellFolder> =
            SHBindToParent(pidl, Some(&mut child_pidl));
        if let Ok(folder) = folder_res {
            let children = [child_pidl as *const ITEMIDLIST];
            let cm_res: WinResult<IContextMenu> =
                folder.GetUIObjectOf(hwnd, &children, None);
            if let Ok(cm) = cm_res {
                if let Ok(hmenu) = CreatePopupMenu() {
                    let _ = cm.QueryContextMenu(hmenu, 0, 1, 0x7FFF, CMF_NORMAL | CMF_EXPLORE);
                    let cmd = TrackPopupMenuEx(
                        hmenu,
                        (TPM_LEFTALIGN | TPM_RIGHTBUTTON | TPM_RETURNCMD).0,
                        screen_x,
                        screen_y,
                        hwnd,
                        None,
                    );
                    if cmd.0 > 0 {
                        let id = (cmd.0 - 1) as usize;
                        let ici = CMINVOKECOMMANDINFOEX {
                            cbSize: std::mem::size_of::<CMINVOKECOMMANDINFOEX>() as u32,
                            fMask: SEE_MASK_UNICODE,
                            hwnd,
                            lpVerb: PCSTR(id as *const u8),
                            lpVerbW: PCWSTR(id as *const u16),
                            nShow: SW_SHOWNORMAL.0,
                            ..Default::default()
                        };
                        let _ = cm.InvokeCommand(&ici as *const CMINVOKECOMMANDINFOEX as *const _);
                    }
                    let _ = DestroyMenu(hmenu);
                }
            }
        }

        CoTaskMemFree(Some(pidl as *const c_void));
    }
}

/// Extracts file paths from an OLE `IDataObject` containing `CF_HDROP`.
unsafe fn extract_hdrop_paths(data_obj: &IDataObject) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    let etc = FORMATETC {
        cfFormat: CF_HDROP.0,
        ptd: ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    };
    let Ok(mut medium): WinResult<STGMEDIUM> = data_obj.GetData(&etc) else {
        return paths;
    };
    let hglobal = medium.u.hGlobal;
    let hdrop = HDROP(hglobal.0);
    let count = DragQueryFileW(hdrop, u32::MAX, None);
    for i in 0..count {
        let len = DragQueryFileW(hdrop, i, None);
        if len == 0 {
            continue;
        }
        let mut buf = vec![0u16; (len + 1) as usize];
        DragQueryFileW(hdrop, i, Some(&mut buf));
        paths.push(PathBuf::from(String::from_utf16_lossy(&buf[..len as usize])));
    }
    ReleaseStgMedium(&mut medium);
    paths
}

/// Native OLE `IDropTarget` implementation accepting dragged files from Explorer or external apps.
#[implement(IDropTarget)]
pub struct ExplorerDropTarget {
    hwnd: HWND,
    has_files: std::cell::Cell<bool>,
    last_pt: std::cell::Cell<(i32, i32, bool)>,
}

impl ExplorerDropTarget {
    pub fn new(hwnd: HWND) -> Self {
        Self {
            hwnd,
            has_files: std::cell::Cell::new(false),
            last_pt: std::cell::Cell::new((i32::MIN, i32::MIN, false)),
        }
    }

    fn post_drag_over(&self, pt: &POINTL, is_move: bool) {
        let cur = (pt.x, pt.y, is_move);
        if self.last_pt.get() == cur {
            return;
        }
        self.last_pt.set(cur);
        let payload = Box::new(DragHoverPayload {
            screen_x: pt.x,
            screen_y: pt.y,
            is_move,
        });
        unsafe {
            let _ = PostMessageW(
                Some(self.hwnd),
                WM_EXPLORER_DRAG_OVER,
                windows::Win32::Foundation::WPARAM(0),
                windows::Win32::Foundation::LPARAM(Box::into_raw(payload) as isize),
            );
        }
    }

    fn post_drag_leave(&self) {
        self.last_pt.set((i32::MIN, i32::MIN, false));
        unsafe {
            let _ = PostMessageW(
                Some(self.hwnd),
                WM_EXPLORER_DRAG_LEAVE,
                windows::Win32::Foundation::WPARAM(0),
                windows::Win32::Foundation::LPARAM(0),
            );
        }
    }

    fn compute_effect(key_state: MODIFIERKEYS_FLAGS, allowed: DROPEFFECT) -> DROPEFFECT {
        let ctrl = (key_state.0 & MK_CONTROL.0) != 0;
        let shift = (key_state.0 & MK_SHIFT.0) != 0;
        let preferred = if ctrl && !shift {
            DROPEFFECT_COPY
        } else if shift && !ctrl {
            DROPEFFECT_MOVE
        } else if (allowed.0 & DROPEFFECT_MOVE.0) != 0 {
            DROPEFFECT_MOVE
        } else {
            DROPEFFECT_COPY
        };
        if (preferred.0 & allowed.0) != 0 {
            preferred
        } else {
            allowed
        }
    }
}

impl IDropTarget_Impl for ExplorerDropTarget_Impl {
    fn DragEnter(
        &self,
        pdataobj: Ref<IDataObject>,
        grfkeystate: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> WinResult<()> {
        unsafe {
            let ok = if let Some(obj) = pdataobj.as_ref() {
                let etc = FORMATETC {
                    cfFormat: CF_HDROP.0,
                    ptd: ptr::null_mut(),
                    dwAspect: DVASPECT_CONTENT.0,
                    lindex: -1,
                    tymed: TYMED_HGLOBAL.0 as u32,
                };
                obj.QueryGetData(&etc).is_ok()
            } else {
                false
            };
            self.has_files.set(ok);
            self.last_pt.set((i32::MIN, i32::MIN, false));
            let eff = if ok {
                ExplorerDropTarget::compute_effect(
                    grfkeystate,
                    if !pdweffect.is_null() {
                        *pdweffect
                    } else {
                        DROPEFFECT_COPY
                    },
                )
            } else {
                DROPEFFECT_NONE
            };
            if !pdweffect.is_null() {
                *pdweffect = eff;
            }
            if ok {
                self.post_drag_over(pt, eff == DROPEFFECT_MOVE);
            }
            Ok(())
        }
    }

    fn DragOver(
        &self,
        grfkeystate: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> WinResult<()> {
        unsafe {
            let ok = self.has_files.get();
            let eff = if ok {
                ExplorerDropTarget::compute_effect(
                    grfkeystate,
                    if !pdweffect.is_null() {
                        *pdweffect
                    } else {
                        DROPEFFECT_COPY
                    },
                )
            } else {
                DROPEFFECT_NONE
            };
            if !pdweffect.is_null() {
                *pdweffect = eff;
            }
            if ok {
                self.post_drag_over(pt, eff == DROPEFFECT_MOVE);
            }
            Ok(())
        }
    }

    fn DragLeave(&self) -> WinResult<()> {
        self.has_files.set(false);
        self.post_drag_leave();
        Ok(())
    }

    fn Drop(
        &self,
        pdataobj: Ref<IDataObject>,
        grfkeystate: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> WinResult<()> {
        unsafe {
            self.has_files.set(false);
            self.post_drag_leave();
            let Some(obj) = pdataobj.as_ref() else {
                if !pdweffect.is_null() {
                    *pdweffect = DROPEFFECT_NONE;
                }
                return Err(E_FAIL.into());
            };
            let paths = extract_hdrop_paths(obj);
            if paths.is_empty() {
                if !pdweffect.is_null() {
                    *pdweffect = DROPEFFECT_NONE;
                }
                return Ok(());
            }
            let effect = ExplorerDropTarget::compute_effect(
                grfkeystate,
                if !pdweffect.is_null() {
                    *pdweffect
                } else {
                    DROPEFFECT_COPY
                },
            );
            if !pdweffect.is_null() {
                *pdweffect = effect;
            }
            let is_move = effect == DROPEFFECT_MOVE;
            let payload = Box::new(DropPayload {
                paths,
                screen_x: pt.x,
                screen_y: pt.y,
                is_move,
            });
            let _ = PostMessageW(
                Some(self.hwnd),
                WM_EXPLORER_DROP_FILES,
                windows::Win32::Foundation::WPARAM(0),
                windows::Win32::Foundation::LPARAM(Box::into_raw(payload) as isize),
            );
            Ok(())
        }
    }
}

/// Native OLE `IDropSource` implementation for dragging files out to other folders or apps.
#[implement(IDropSource)]
pub struct ExplorerDropSource;

impl IDropSource_Impl for ExplorerDropSource_Impl {
    fn QueryContinueDrag(
        &self,
        fescapepressed: windows::core::BOOL,
        grfkeystate: MODIFIERKEYS_FLAGS,
    ) -> HRESULT {
        if fescapepressed.as_bool() {
            DRAGDROP_S_CANCEL
        } else if (grfkeystate.0 & MK_LBUTTON.0) == 0 {
            DRAGDROP_S_DROP
        } else {
            S_OK
        }
    }

    fn GiveFeedback(&self, _dweffect: DROPEFFECT) -> HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

/// Extracts a high-resolution Shell icon (`SIIGBF_ICONONLY`) — e.g. crisp folder or custom
/// `desktop.ini` folder icons for the Details pane preview.
pub fn extract_shell_icon_only_pbgra(
    path: &Path,
    target_px: i32,
    wic: &IWICImagingFactory,
) -> Option<(u32, u32, Vec<u8>)> {
    let wide = to_wide_null(&path.to_string_lossy());
    let sz = target_px.max(16);
    unsafe {
        let factory: IShellItemImageFactory =
            SHCreateItemFromParsingName(PCWSTR(wide.as_ptr()), None).ok()?;
        let hbmp = factory
            .GetImage(
                SIZE { cx: sz, cy: sz },
                SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK,
            )
            .ok()?;
        if hbmp.is_invalid() {
            return None;
        }
        let bmp_res = wic.CreateBitmapFromHBITMAP(hbmp, HPALETTE::default(), WICBitmapUseAlpha);
        let _ = DeleteObject(hbmp.into());
        let wic_bmp = bmp_res.ok()?;

        let converter = wic.CreateFormatConverter().ok()?;
        let source: IWICBitmapSource = wic_bmp.cast().ok()?;
        converter
            .Initialize(
                &source,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )
            .ok()?;

        let (mut w, mut h) = (0u32, 0u32);
        converter.GetSize(&mut w, &mut h).ok()?;
        if w == 0 || h == 0 {
            return None;
        }
        let stride = w * 4;
        let mut pixels = vec![0u8; (stride * h) as usize];
        converter.CopyPixels(ptr::null(), stride, &mut pixels).ok()?;
        Some((w, h, pixels))
    }
}

#[allow(non_snake_case)]
mod share_interop {
    use std::ffi::c_void;
    use windows::core::{interface, GUID, HRESULT, IUnknown, IUnknown_Vtbl};
    use windows::Win32::Foundation::HWND;

    #[interface("3a3dcd6c-3eab-43dc-bcde-45671ce800c8")]
    pub unsafe trait IDataTransferManagerInterop: IUnknown {
        fn GetForWindow(
            &self,
            app_window: HWND,
            riid: *const GUID,
            data_transfer_manager: *mut *mut c_void,
        ) -> HRESULT;
        fn ShowShareUIForWindow(&self, app_window: HWND) -> HRESULT;
    }

    pub unsafe fn get_for_window(
        interop: &IDataTransferManagerInterop,
        hwnd: HWND,
        riid: *const GUID,
        out: *mut *mut c_void,
    ) -> HRESULT {
        interop.GetForWindow(hwnd, riid, out)
    }

    pub unsafe fn show_share_ui_for_window(
        interop: &IDataTransferManagerInterop,
        hwnd: HWND,
    ) -> HRESULT {
        interop.ShowShareUIForWindow(hwnd)
    }
}
use share_interop::{get_for_window, show_share_ui_for_window, IDataTransferManagerInterop};

/// Opens the native Windows 11 Share flyout for the selected files/folders via
/// `IDataTransferManagerInterop`.
pub fn share_paths(hwnd: HWND, paths: &[PathBuf]) -> bool {
    if paths.is_empty() {
        return false;
    }

    // Resolve WinRT IStorageItem objects on a short MTA worker thread so calling `.get()`
    // never stalls the main STA window message loop.
    let owned_paths: Vec<PathBuf> = paths.to_vec();
    let raw_items: Vec<usize> = std::thread::spawn(move || {
        let mut items = Vec::new();
        unsafe {
            let co = CoInitializeEx(None, COINIT_MULTITHREADED);
            for p in &owned_paths {
                let hstr = HSTRING::from(p.to_string_lossy().as_ref());
                if p.is_dir() {
                    if let Ok(op) = StorageFolder::GetFolderFromPathAsync(&hstr) {
                        if let Ok(folder) = op.join() {
                            if let Ok(item) = folder.cast::<IStorageItem>() {
                                items.push(item.into_raw() as usize);
                            }
                        }
                    }
                } else if p.is_file() {
                    if let Ok(op) = StorageFile::GetFileFromPathAsync(&hstr) {
                        if let Ok(file) = op.join() {
                            if let Ok(item) = file.cast::<IStorageItem>() {
                                items.push(item.into_raw() as usize);
                            }
                        }
                    }
                }
            }
            if co.is_ok() {
                CoUninitialize();
            }
        }
        items
    })
    .join()
    .unwrap_or_default();

    let title = if paths.len() == 1 {
        paths[0]
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("Share")
            .to_string()
    } else {
        format!("{} items", paths.len())
    };
    let text_fallback = paths
        .iter()
        .map(|p| p.to_string_lossy().to_string())
        .collect::<Vec<_>>()
        .join("\r\n");

    let Ok(interop) = windows::core::factory::<DataTransferManager, IDataTransferManagerInterop>()
    else {
        for addr in raw_items {
            unsafe {
                let _ = IStorageItem::from_raw(addr as *mut c_void);
            }
        }
        return false;
    };
    let mut dtm_raw: *mut c_void = ptr::null_mut();
    let hr = unsafe { get_for_window(&interop, hwnd, &DataTransferManager::IID, &mut dtm_raw) };
    if hr.is_err() || dtm_raw.is_null() {
        for addr in raw_items {
            unsafe {
                let _ = IStorageItem::from_raw(addr as *mut c_void);
            }
        }
        return false;
    }
    let dtm: DataTransferManager = unsafe { DataTransferManager::from_raw(dtm_raw) };

    let token_cell = std::sync::Arc::new(std::sync::atomic::AtomicI64::new(0));
    let token_in_handler = token_cell.clone();
    let items_holder = std::sync::Arc::new(std::sync::Mutex::new(raw_items));
    let items_in_handler = items_holder.clone();

    let handler = TypedEventHandler::<DataTransferManager, DataRequestedEventArgs>::new(
        move |sender_opt, args_opt| {
            if let Some(args) = args_opt.as_ref() {
                if let Ok(req) = args.Request() {
                    if let Ok(data) = req.Data() {
                        if let Ok(props) = data.Properties() {
                            let _ = props.SetTitle(&HSTRING::from(title.as_str()));
                            let _ = props.SetDescription(&HSTRING::from("Rustplorer"));
                        }
                        let raw_vec = items_in_handler
                            .lock()
                            .map(|mut g| std::mem::take(&mut *g))
                            .unwrap_or_default();
                        let storage_items: Vec<Option<IStorageItem>> = raw_vec
                            .into_iter()
                            .map(|addr| Some(unsafe { IStorageItem::from_raw(addr as *mut c_void) }))
                            .collect();
                        if !storage_items.is_empty() {
                            let iter = IIterable::<IStorageItem>::from(storage_items);
                            let _ = data.SetStorageItemsReadOnly(&iter);
                        } else {
                            let _ = data.SetText(&HSTRING::from(text_fallback.as_str()));
                        }
                    }
                }
            }
            let tok = token_in_handler.swap(0, std::sync::atomic::Ordering::Relaxed);
            if tok != 0 {
                if let Some(sender) = sender_opt.as_ref() {
                    let _ = sender.RemoveDataRequested(tok);
                }
            }
            Ok(())
        },
    );

    let Ok(tok) = dtm.DataRequested(&handler) else {
        if let Ok(mut g) = items_holder.lock() {
            for addr in g.drain(..) {
                unsafe {
                    let _ = IStorageItem::from_raw(addr as *mut c_void);
                }
            }
        }
        return false;
    };
    token_cell.store(tok, std::sync::atomic::Ordering::Relaxed);

    let shown = unsafe { show_share_ui_for_window(&interop, hwnd) }.is_ok();
    if !shown {
        let cur_tok = token_cell.swap(0, std::sync::atomic::Ordering::Relaxed);
        if cur_tok != 0 {
            let _ = dtm.RemoveDataRequested(cur_tok);
        }
        if let Ok(mut g) = items_holder.lock() {
            for addr in g.drain(..) {
                unsafe {
                    let _ = IStorageItem::from_raw(addr as *mut c_void);
                }
            }
        }
    }
    shown
}

/// Opens Windows' native "Open with..." dialog for `path`.
pub fn open_with_dialog(hwnd: HWND, path: &Path) {
    let wide = to_wide_null(&path.to_string_lossy());
    let info = OPENASINFO {
        pcszFile: PCWSTR(wide.as_ptr()),
        pcszClass: PCWSTR::null(),
        oaifInFlags: OAIF_ALLOW_REGISTRATION | OAIF_EXEC,
    };
    unsafe {
        let _ = SHOpenWithDialog(Some(hwnd), &info);
    }
}

/// Opens Windows' native Format Drive dialog (`SHFormatDrive`) for drive letter `A`..`Z`.
pub fn format_drive_dialog(hwnd: HWND, letter: char) {
    let idx = (letter.to_ascii_uppercase() as u32).saturating_sub('A' as u32);
    unsafe {
        let _ = SHFormatDrive(hwnd, idx, SHFMT_ID_DEFAULT, SHFMT_OPT(0));
    }
}

/// Ejects a removable drive using the native Windows Shell `Eject` verb.
pub fn eject_drive(letter: char) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let l = letter.to_ascii_uppercase();
    let script = format!(
        "$sh = New-Object -ComObject Shell.Application; $it = $sh.NameSpace(17).ParseName('{}:'); if ($it) {{ $it.InvokeVerb('Eject') }}",
        l
    );
    let _ = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", &script])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
}

/// Opens Windows Terminal (falling back to PowerShell) in `dir`.
pub fn open_in_terminal(dir: &Path) {
    if std::process::Command::new("wt.exe")
        .arg("-d")
        .arg(dir)
        .spawn()
        .is_ok()
    {
        return;
    }
    let escaped = dir.to_string_lossy().replace('\'', "''");
    let _ = std::process::Command::new("powershell.exe")
        .args(["-NoExit", "-Command", &format!("Set-Location -LiteralPath '{}'", escaped)])
        .spawn();
}

/// Compresses `path` (file or folder) into a unique `<stem>.zip` archive in its parent folder.
pub fn compress_to_zip(path: &Path) -> Option<PathBuf> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let parent = path.parent()?;
    let stem = path
        .file_stem()
        .or_else(|| path.file_name())
        .and_then(|s| s.to_str())
        .unwrap_or("archive");
    let mut dest = parent.join(format!("{}.zip", stem));
    let mut n = 2usize;
    while dest.exists() {
        dest = parent.join(format!("{} ({}).zip", stem, n));
        n += 1;
    }
    let src_esc = path.to_string_lossy().replace('\'', "''");
    let dst_esc = dest.to_string_lossy().replace('\'', "''");
    let script = format!(
        "Compress-Archive -LiteralPath '{}' -DestinationPath '{}' -Force",
        src_esc, dst_esc
    );
    let ok = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", &script])
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if ok && dest.exists() {
        Some(dest)
    } else {
        None
    }
}

/// Returns `true` if `ext` (without leading dot) is a supported archive format for extraction.
pub fn is_archive_ext(ext: &str) -> bool {
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "zip" | "7z" | "rar" | "tar" | "gz" | "tgz"
    )
}

/// Extracts an archive using Windows' built-in `tar.exe` (libarchive: supports ZIP, 7z, RAR, TAR),
/// falling back to PowerShell `Expand-Archive` for `.zip`.
pub fn extract_archive(path: &Path, into_subfolder: bool) -> Option<PathBuf> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let parent = path.parent()?;
    let dest = if into_subfolder {
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("extracted");
        let mut candidate = parent.join(stem);
        let mut n = 2usize;
        while candidate.exists() {
            candidate = parent.join(format!("{} ({})", stem, n));
            n += 1;
        }
        std::fs::create_dir_all(&candidate).ok()?;
        candidate
    } else {
        parent.to_path_buf()
    };

    let tar_ok = std::process::Command::new(r"C:\Windows\System32\tar.exe")
        .arg("-xf")
        .arg(path)
        .arg("-C")
        .arg(&dest)
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if tar_ok {
        return Some(dest);
    }

    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if ext == "zip" {
        let src_esc = path.to_string_lossy().replace('\'', "''");
        let dst_esc = dest.to_string_lossy().replace('\'', "''");
        let script = format!(
            "Expand-Archive -LiteralPath '{}' -DestinationPath '{}' -Force",
            src_esc, dst_esc
        );
        let ok = std::process::Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-WindowStyle",
                "Hidden",
                "-Command",
                &script,
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if ok {
            return Some(dest);
        }
    }
    None
}

/// Opens a file or folder in Visual Studio Code if installed.
pub fn open_in_vscode(path: &Path) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let mut candidates = Vec::new();
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        candidates.push(PathBuf::from(local).join(r"Programs\Microsoft VS Code\Code.exe"));
    }
    candidates.push(PathBuf::from(r"C:\Program Files\Microsoft VS Code\Code.exe"));

    for exe in candidates {
        if exe.is_file() {
            if std::process::Command::new(exe).arg(path).spawn().is_ok() {
                return;
            }
        }
    }
    let _ = std::process::Command::new("cmd.exe")
        .args(["/c", "code"])
        .arg(path)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
}

/// Initiates a native OLE file drag-and-drop operation using the real Shell `IDataObject`.
pub fn start_ole_file_drag(hwnd: HWND, paths: &[PathBuf]) {
    if paths.is_empty() {
        return;
    }
    unsafe {
        let mut parent_pidls: Vec<*mut ITEMIDLIST> = Vec::with_capacity(paths.len());
        let mut child_pidls: Vec<*const ITEMIDLIST> = Vec::with_capacity(paths.len());
        let mut parent_folder: Option<IShellFolder> = None;

        for path in paths {
            let wide = to_wide_null(&path.to_string_lossy());
            let mut pidl: *mut ITEMIDLIST = ptr::null_mut();
            if SHParseDisplayName(PCWSTR(wide.as_ptr()), None, &mut pidl, 0, None).is_err()
                || pidl.is_null()
            {
                continue;
            }
            let mut child: *mut ITEMIDLIST = ptr::null_mut();
            let folder_res: WinResult<IShellFolder> = SHBindToParent(pidl, Some(&mut child));
            if let Ok(folder) = folder_res {
                if parent_folder.is_none() {
                    parent_folder = Some(folder);
                }
                parent_pidls.push(pidl);
                child_pidls.push(child as *const ITEMIDLIST);
            } else {
                CoTaskMemFree(Some(pidl as *const c_void));
            }
        }

        if let Some(folder) = parent_folder {
            if !child_pidls.is_empty() {
                if let Ok(data_obj) = folder.GetUIObjectOf::<IDataObject>(hwnd, &child_pidls, None) {
                    let drop_source: IDropSource = ExplorerDropSource.into();
                    let mut effect = DROPEFFECT_NONE;
                    let _ = DoDragDrop(
                        &data_obj,
                        &drop_source,
                        DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK,
                        &mut effect,
                    );
                }
            }
        }

        for pidl in parent_pidls {
            CoTaskMemFree(Some(pidl as *const c_void));
        }
    }
}
