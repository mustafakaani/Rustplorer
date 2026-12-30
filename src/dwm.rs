use std::ffi::c_void;
use windows::core::{w, PCSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
use windows::Win32::Graphics::Dwm::{
    DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMSBT_TRANSIENTWINDOW,
    DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWMWCP_ROUND, DWM_SYSTEMBACKDROP_TYPE, DWM_WINDOW_CORNER_PREFERENCE,
};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Registry::{
    RegCloseKey, RegGetValueW, RegOpenKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER,
    KEY_SET_VALUE, REG_DWORD, RRF_RT_REG_DWORD,
};
use windows::Win32::UI::Controls::MARGINS;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeMode {
    Dark,
    Light,
}

impl ThemeMode {
    pub fn is_dark(self) -> bool {
        matches!(self, ThemeMode::Dark)
    }
}

#[inline]
pub const fn rgba(r: u8, g: u8, b: u8, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a,
    }
}

#[inline]
pub const fn rgb(r: u8, g: u8, b: u8) -> D2D1_COLOR_F {
    rgba(r, g, b, 1.0)
}

#[inline]
pub const fn with_alpha(c: D2D1_COLOR_F, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: c.r,
        g: c.g,
        b: c.b,
        a,
    }
}

/// Exact Windows 11 Fluent 2 color tokens tuned to match live `Translucent Explorer11`.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy)]
pub struct FluentPalette {
    pub mode: ThemeMode,
    pub transparent: D2D1_COLOR_F,
    pub mica_fallback: D2D1_COLOR_F,
    pub active_tab_bg: D2D1_COLOR_F,
    pub nav_bar_bg: D2D1_COLOR_F,
    pub command_bar_bg: D2D1_COLOR_F,
    pub sidebar_bg: D2D1_COLOR_F,
    pub content_bg: D2D1_COLOR_F,
    pub details_pane_bg: D2D1_COLOR_F,
    pub status_bar_bg: D2D1_COLOR_F,
    pub input_bg: D2D1_COLOR_F,
    pub input_bg_focused: D2D1_COLOR_F,
    pub hover_bg: D2D1_COLOR_F,
    pub pressed_bg: D2D1_COLOR_F,
    pub selected_bg: D2D1_COLOR_F,
    pub selected_hover_bg: D2D1_COLOR_F,
    pub selected_border: D2D1_COLOR_F,
    pub divider: D2D1_COLOR_F,
    pub stroke_card: D2D1_COLOR_F,
    pub stroke_control: D2D1_COLOR_F,
    pub text_primary: D2D1_COLOR_F,
    pub text_secondary: D2D1_COLOR_F,
    pub text_disabled: D2D1_COLOR_F,
    pub accent: D2D1_COLOR_F,
    pub accent_hover: D2D1_COLOR_F,
    pub accent_wash: D2D1_COLOR_F,
    pub close_hover_bg: D2D1_COLOR_F,
    pub close_pressed_bg: D2D1_COLOR_F,
    pub meter_track: D2D1_COLOR_F,
    pub meter_fill: D2D1_COLOR_F,
    pub meter_warn: D2D1_COLOR_F,
    pub scrollbar_thumb: D2D1_COLOR_F,
    pub popup_bg: D2D1_COLOR_F,
    pub popover_bg: D2D1_COLOR_F,
    pub shadow: D2D1_COLOR_F,
    pub folder_gold: D2D1_COLOR_F,
}

impl FluentPalette {
    pub fn from_system(mode: ThemeMode) -> Self {
        // Always use classic Windows 11 Fluent blue regardless of system accent color
        let accent = if mode.is_dark() {
            rgb(96, 205, 255)
        } else {
            rgb(0, 103, 192)
        };
        let accent_hover = if mode.is_dark() {
            D2D1_COLOR_F {
                r: (accent.r + 0.08).min(1.0),
                g: (accent.g + 0.08).min(1.0),
                b: (accent.b + 0.08).min(1.0),
                a: 1.0,
            }
        } else {
            D2D1_COLOR_F {
                r: (accent.r * 0.88).max(0.0),
                g: (accent.g * 0.88).max(0.0),
                b: (accent.b * 0.88).max(0.0),
                a: 1.0,
            }
        };

        if mode.is_dark() {
            Self {
                mode,
                transparent: rgba(0, 0, 0, 0.0),
                mica_fallback: rgba(0, 0, 0, 0.0),
                // Matches `Translucent Explorer11` SelectedBackgroundPath (#40404040)
                active_tab_bg: rgba(64, 64, 64, 0.25),
                nav_bar_bg: rgba(0, 0, 0, 0.0),
                command_bar_bg: rgba(0, 0, 0, 0.0),
                sidebar_bg: rgba(0, 0, 0, 0.0),
                content_bg: rgba(0, 0, 0, 0.0),
                details_pane_bg: rgba(0, 0, 0, 0.14),
                status_bar_bg: rgba(0, 0, 0, 0.0),
                input_bg: rgba(255, 255, 255, 0.07),
                input_bg_focused: rgba(28, 28, 28, 0.92),
                hover_bg: rgba(255, 255, 255, 0.08),
                pressed_bg: rgba(255, 255, 255, 0.05),
                selected_bg: rgba(255, 255, 255, 0.10),
                selected_hover_bg: rgba(255, 255, 255, 0.14),
                selected_border: with_alpha(accent, 0.55),
                // Inspired by #40A0A0A0 from `Translucent Explorer11`
                divider: rgba(160, 160, 160, 0.20),
                stroke_card: rgba(160, 160, 160, 0.14),
                stroke_control: rgba(255, 255, 255, 0.11),
                text_primary: rgba(255, 255, 255, 0.96),
                text_secondary: rgba(255, 255, 255, 0.72),
                text_disabled: rgba(255, 255, 255, 0.36),
                accent,
                accent_hover,
                accent_wash: with_alpha(accent, 0.22),
                close_hover_bg: rgb(196, 43, 28),
                close_pressed_bg: rgb(172, 36, 23),
                meter_track: rgba(255, 255, 255, 0.78),
                meter_fill: rgb(38, 160, 218),
                meter_warn: rgb(232, 68, 58),
                scrollbar_thumb: rgba(255, 255, 255, 0.32),
                popup_bg: rgba(28, 28, 28, 0.72),
                popover_bg: rgba(32, 32, 32, 0.88),
                shadow: rgba(0, 0, 0, 0.42),
                folder_gold: rgb(252, 211, 107),
            }
        } else {
            Self {
                mode,
                transparent: rgba(0, 0, 0, 0.0),
                mica_fallback: rgba(0, 0, 0, 0.0),
                active_tab_bg: rgba(255, 255, 255, 0.45),
                nav_bar_bg: rgba(255, 255, 255, 0.06),
                command_bar_bg: rgba(255, 255, 255, 0.04),
                sidebar_bg: rgba(0, 0, 0, 0.0),
                content_bg: rgba(255, 255, 255, 0.08),
                details_pane_bg: rgba(255, 255, 255, 0.16),
                status_bar_bg: rgba(255, 255, 255, 0.05),
                input_bg: rgba(255, 255, 255, 0.48),
                input_bg_focused: rgba(255, 255, 255, 0.96),
                hover_bg: rgba(0, 0, 0, 0.055),
                pressed_bg: rgba(0, 0, 0, 0.035),
                selected_bg: rgba(0, 0, 0, 0.075),
                selected_hover_bg: rgba(0, 0, 0, 0.11),
                selected_border: with_alpha(accent, 0.55),
                divider: rgba(0, 0, 0, 0.10),
                stroke_card: rgba(0, 0, 0, 0.08),
                stroke_control: rgba(0, 0, 0, 0.12),
                text_primary: rgba(0, 0, 0, 0.90),
                text_secondary: rgba(0, 0, 0, 0.62),
                text_disabled: rgba(0, 0, 0, 0.36),
                accent,
                accent_hover,
                accent_wash: with_alpha(accent, 0.16),
                close_hover_bg: rgb(196, 43, 28),
                close_pressed_bg: rgb(172, 36, 23),
                meter_track: rgba(0, 0, 0, 0.16),
                meter_fill: rgb(0, 120, 212),
                meter_warn: rgb(196, 43, 28),
                scrollbar_thumb: rgba(0, 0, 0, 0.28),
                popup_bg: rgba(248, 248, 248, 0.78),
                popover_bg: rgba(250, 250, 250, 0.90),
                shadow: rgba(0, 0, 0, 0.18),
                folder_gold: rgb(235, 180, 42),
            }
        }
    }
}

/// Detects Windows dark/light app theme via `AppsUseLightTheme` registry key.
pub fn detect_system_theme() -> ThemeMode {
    let mut value: u32 = 1;
    let mut size: u32 = std::mem::size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut value as *mut u32 as *mut c_void),
            Some(&mut size),
        )
    };
    if status.is_ok() && value == 0 {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExplorerSettings {
    pub show_hidden: bool,
    pub hide_file_ext: bool,
    pub show_super_hidden: bool,
}

impl Default for ExplorerSettings {
    fn default() -> Self {
        Self {
            show_hidden: false,
            hide_file_ext: false,
            show_super_hidden: false,
        }
    }
}

fn read_explorer_adv_dword(name: &windows::core::PCWSTR, default_val: u32) -> u32 {
    let mut value: u32 = default_val;
    let mut size: u32 = std::mem::size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced"),
            *name,
            RRF_RT_REG_DWORD,
            None,
            Some(&mut value as *mut u32 as *mut c_void),
            Some(&mut size),
        )
    };
    if status.is_ok() { value } else { default_val }
}

/// Reads live Windows Folder Options from `HKCU\...\Explorer\Advanced`.
pub fn read_explorer_settings() -> ExplorerSettings {
    ExplorerSettings {
        show_hidden: read_explorer_adv_dword(&w!("Hidden"), 2) == 1,
        hide_file_ext: read_explorer_adv_dword(&w!("HideFileExt"), 1) == 1,
        show_super_hidden: read_explorer_adv_dword(&w!("ShowSuperHidden"), 0) == 1,
    }
}

fn write_explorer_adv_dword(name: &windows::core::PCWSTR, val: u32) {
    let mut hkey = HKEY::default();
    unsafe {
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced"),
            None,
            KEY_SET_VALUE,
            &mut hkey,
        )
        .is_ok()
        {
            let bytes = val.to_le_bytes();
            let _ = RegSetValueExW(hkey, *name, None, REG_DWORD, Some(&bytes));
            let _ = RegCloseKey(hkey);
        }
    }
}

/// Persists "Show hidden files" (`Hidden`) back to Windows Explorer Folder Options.
pub fn write_explorer_show_hidden(show: bool) {
    write_explorer_adv_dword(&w!("Hidden"), if show { 1 } else { 2 });
}

/// Persists "Hide extensions for known file types" (`HideFileExt`) back to Windows Explorer.
pub fn write_explorer_hide_ext(hide: bool) {
    write_explorer_adv_dword(&w!("HideFileExt"), if hide { 1 } else { 0 });
}

/// Persists "Show protected operating system files" (`ShowSuperHidden`) back to Windows Explorer.
pub fn write_explorer_show_super_hidden(show: bool) {
    write_explorer_adv_dword(&w!("ShowSuperHidden"), if show { 1 } else { 0 });
}

/// Reads the live Windows Explorer "Show hidden files" setting (`Hidden == 1`).
#[allow(dead_code)]
pub fn read_explorer_show_hidden() -> bool {
    read_explorer_settings().show_hidden
}

/// Reads Windows system accent color from `HKCU\Software\Microsoft\Windows\DWM\AccentColor` (ABGR).
#[allow(dead_code)]
pub fn detect_system_accent_color(mode: ThemeMode) -> D2D1_COLOR_F {
    let mut abgr: u32 = 0;
    let mut size: u32 = std::mem::size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\DWM"),
            w!("AccentColor"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut abgr as *mut u32 as *mut c_void),
            Some(&mut size),
        )
    };
    if status.is_ok() && abgr != 0 {
        let mut r = (abgr & 0xFF) as f32 / 255.0;
        let mut g = ((abgr >> 8) & 0xFF) as f32 / 255.0;
        let mut b = ((abgr >> 16) & 0xFF) as f32 / 255.0;
        let lum = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        if mode.is_dark() && lum < 0.45 {
            let t = 0.42;
            r = r + (1.0 - r) * t;
            g = g + (1.0 - g) * t;
            b = b + (1.0 - b) * t;
        } else if !mode.is_dark() && lum > 0.65 {
            let t = 0.30;
            r *= 1.0 - t;
            g *= 1.0 - t;
            b *= 1.0 - t;
        }
        return D2D1_COLOR_F { r, g, b, a: 1.0 };
    }

    if mode.is_dark() {
        rgb(96, 205, 255)
    } else {
        rgb(0, 103, 192)
    }
}

/// Applies true hardware-accelerated Windows 11 Acrylic (`DWMSBT_TRANSIENTWINDOW`),
/// matching the user's live `Translucent Explorer11` stack on Build 26300.
pub fn apply_mica_backdrop(hwnd: HWND, is_dark: bool) {
    apply_acrylic_backdrop(hwnd, is_dark);
}

/// Configures undocumented Windows `uxtheme.dll` preferred app mode so classic Win32
/// context menus (`TrackPopupMenuEx` / `IContextMenu`) honor Dark Mode.
pub fn set_app_dark_mode_menus(is_dark: bool) {
    type SetPreferredAppModeFn = unsafe extern "system" fn(i32) -> i32;
    type FlushMenuThemesFn = unsafe extern "system" fn();

    unsafe {
        if let Ok(hmod) = LoadLibraryW(w!("uxtheme.dll")) {
            if let Some(proc_ptr) = GetProcAddress(hmod, PCSTR(135 as *const u8)) {
                let set_mode: SetPreferredAppModeFn = std::mem::transmute(proc_ptr);
                // 2 = ForceDark, 3 = ForceLight
                let _ = set_mode(if is_dark { 2 } else { 3 });
            }
            if let Some(proc_ptr) = GetProcAddress(hmod, PCSTR(136 as *const u8)) {
                let flush: FlushMenuThemesFn = std::mem::transmute(proc_ptr);
                flush();
            }
        }
    }
}

/// Calls `uxtheme.dll` ordinal 133 (`AllowDarkModeForWindow`) for classic popup menu theming.
fn allow_dark_mode_for_window(hwnd: HWND, is_dark: bool) {
    type AllowDarkModeForWindowFn = unsafe extern "system" fn(HWND, i32) -> i32;

    unsafe {
        if let Ok(hmod) = LoadLibraryW(w!("uxtheme.dll")) {
            if let Some(proc_ptr) = GetProcAddress(hmod, PCSTR(133 as *const u8)) {
                let allow: AllowDarkModeForWindowFn = std::mem::transmute(proc_ptr);
                let _ = allow(hwnd, if is_dark { 1 } else { 0 });
            }
        }
    }
}

/// Enables native Windows 11 Transient Acrylic backdrop + rounded corners via DWM.
pub fn apply_acrylic_backdrop(hwnd: HWND, is_dark: bool) {
    allow_dark_mode_for_window(hwnd, is_dark);
    unsafe {
        let margins = MARGINS {
            cxLeftWidth: -1,
            cxRightWidth: -1,
            cyTopHeight: -1,
            cyBottomHeight: -1,
        };
        let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);

        let dark: i32 = if is_dark { 1 } else { 0 };
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark as *const i32 as *const c_void,
            std::mem::size_of::<i32>() as u32,
        );

        let corner: DWM_WINDOW_CORNER_PREFERENCE = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &corner as *const DWM_WINDOW_CORNER_PREFERENCE as *const c_void,
            std::mem::size_of::<DWM_WINDOW_CORNER_PREFERENCE>() as u32,
        );

        let backdrop: DWM_SYSTEMBACKDROP_TYPE = DWMSBT_TRANSIENTWINDOW;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_SYSTEMBACKDROP_TYPE,
            &backdrop as *const DWM_SYSTEMBACKDROP_TYPE as *const c_void,
            std::mem::size_of::<DWM_SYSTEMBACKDROP_TYPE>() as u32,
        );
    }
}

/// Updates the DWM dark/light frame attribute live when Windows theme changes.
pub fn refresh_theme(hwnd: HWND, is_dark: bool) {
    set_app_dark_mode_menus(is_dark);
    apply_acrylic_backdrop(hwnd, is_dark);
}
