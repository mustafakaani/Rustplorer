use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use windows::core::{w, Result as WinResult};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SetFocus, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_DOWN, VK_ESCAPE, VK_RETURN, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetWindowLongPtrW, PostMessageW,
    RegisterClassExW, SetForegroundWindow, SetWindowLongPtrW, ShowWindow, CREATESTRUCTW,
    CS_DROPSHADOW, GWLP_USERDATA, SW_SHOWNORMAL, WA_INACTIVE, WM_ACTIVATE, WM_APP, WM_KEYDOWN,
    WM_LBUTTONDOWN, WM_MOUSEMOVE, WM_NCCREATE, WM_NCDESTROY, WM_PAINT,
    WNDCLASSEXW, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use crate::dwm::{apply_acrylic_backdrop, FluentPalette, ThemeMode};
use crate::i18n::t;
use crate::renderer::{GraphicsCore, TextStyle, WindowSurface};
use crate::ui_components::{glyph, Rect};

/// Posted to the main window when the user selects an action in the Acrylic context menu.
pub const WM_CONTEXT_MENU_ACTION: u32 = WM_APP + 11;

#[derive(Debug, Clone)]
pub enum ContextMenuTarget {
    Item {
        path: PathBuf,
        is_dir: bool,
        is_pinned: bool,
        is_favorite: bool,
        show_open_location: bool,
        tags: Vec<(u32, u32, String, bool)>,
    },
    Tag {
        tag_id: u32,
        color: u32,
    },
    AddTag {
        colors: Vec<u32>,
    },
    Drive {
        root: PathBuf,
        letter: char,
        is_removable: bool,
    },
    EmptySpace {
        dir: PathBuf,
        new_templates: Vec<(String, String)>,
    },
    ThisPc {
        from_sidebar: bool,
        expanded: bool,
    },
    RecycleBinEmpty,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContextMenuAction {
    Cut,
    Copy,
    Paste,
    Rename,
    Share,
    Delete,
    Open,
    RunAsAdmin,
    OpenFileLocation,
    OpenWith,
    OpenInNewTab,
    OpenInNewWindow,
    TogglePinQuickAccess,
    ToggleFavorite,
    ToggleTag(u32),
    AddTagWithColor(u32),
    RenameTag(u32),
    SetTagColor(u32, u32),
    RemoveTag(u32),
    ResetDefaultTags,
    OpenInTerminal,
    OpenInVsCode,
    CompressToZip,
    ExtractHere,
    ExtractToFolder,
    CopyAsPath,
    FormatDrive,
    EjectDrive,
    ManageComputer,
    ToggleThisPcExpand,
    MapNetworkDrive,
    DisconnectNetworkDrive,
    AddNetworkLocation,
    EmptyRecycleBin,
    NewFolder,
    NewTextFile,
    NewFromTemplate(usize),
    Refresh,
    Properties,
    ShowMoreOptions,
}

#[derive(Debug, Clone)]
pub struct ContextMenuResult {
    pub action: ContextMenuAction,
    pub target: ContextMenuTarget,
    pub screen_x: i32,
    pub screen_y: i32,
}

struct StripButton {
    rect: Rect,
    glyph: &'static str,
    tooltip: &'static str,
    action: ContextMenuAction,
}

struct TagDotItem {
    rect: Rect,
    color: u32,
    label: String,
    active: bool,
    action: ContextMenuAction,
}

enum MenuRow {
    Item {
        rect: Rect,
        glyph: &'static str,
        icon_key: Option<String>,
        label: String,
        shortcut: &'static str,
        action: ContextMenuAction,
    },
    ColorItem {
        rect: Rect,
        color: u32,
        label: String,
        action: ContextMenuAction,
    },
    TagStrip {
        dots: Vec<TagDotItem>,
    },
    Divider {
        y: f32,
    },
}

#[inline]
fn rgb_color(rgb: u32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((rgb >> 16) & 0xFF) as f32 / 255.0,
        g: ((rgb >> 8) & 0xFF) as f32 / 255.0,
        b: (rgb & 0xFF) as f32 / 255.0,
        a,
    }
}

struct PopupState {
    owner_hwnd: HWND,
    target: ContextMenuTarget,
    screen_x: i32,
    screen_y: i32,
    palette: FluentPalette,
    core: Rc<GraphicsCore>,
    surface: WindowSurface,
    strip: Vec<StripButton>,
    rows: Vec<MenuRow>,
    hover_strip: Option<usize>,
    hover_row: Option<usize>,
    hover_tag: Option<(usize, usize)>,
    dispatched: bool,
    tracking_mouse: bool,
}

impl PopupState {
    fn render(&mut self) {
        let p = self.palette;
        let w = self.surface.width_dip();
        let h = self.surface.height_dip();
        let core = &self.core;

        self.surface.begin_frame();
        // Translucent tint composited over Windows 11 Acrylic (DWMSBT_TRANSIENTWINDOW)
        self.surface
            .fill_rounded_rect(Rect::new(0.0, 0.0, w, h).to_d2d(), 8.0, p.popup_bg);
        self.surface.stroke_rounded_rect(
            Rect::new(0.5, 0.5, w - 1.0, h - 1.0).to_d2d(),
            8.0,
            p.stroke_control,
            1.0,
        );

        // Top Windows 11 icon-only quick-action strip
        for (i, btn) in self.strip.iter().enumerate() {
            if self.hover_strip == Some(i) {
                self.surface
                    .fill_rounded_rect(btn.rect.to_d2d(), 5.0, p.hover_bg);
            }
            self.surface.draw_text(
                btn.glyph,
                btn.rect.to_d2d(),
                TextStyle::Glyph14,
                p.text_primary,
                core,
            );
        }

        // Subtle label underneath strip when hovering a quick-action icon
        if let Some(hi) = self.hover_strip {
            if let Some(btn) = self.strip.get(hi) {
                self.surface.draw_text(
                    btn.tooltip,
                    Rect::new(14.0, 42.0, w - 28.0, 14.0).to_d2d(),
                    TextStyle::Caption,
                    p.text_secondary,
                    core,
                );
            }
        }

        // Menu items & dividers
        for (i, row) in self.rows.iter().enumerate() {
            match row {
                MenuRow::Divider { y } => {
                    self.surface
                        .draw_line(10.0, *y, w - 10.0, *y, p.divider, 1.0);
                }
                MenuRow::TagStrip { dots } => {
                    let mut hovered_label: Option<&str> = None;
                    let mut strip_y = 0.0f32;
                    for (di, dot) in dots.iter().enumerate() {
                        strip_y = dot.rect.y;
                        let hovered = self.hover_tag == Some((i, di));
                        if hovered && !dot.label.is_empty() {
                            hovered_label = Some(&dot.label);
                        }
                        let cx = dot.rect.x + dot.rect.w * 0.5;
                        let cy = dot.rect.y + dot.rect.h * 0.5;
                        if hovered || dot.active {
                            self.surface.stroke_rounded_rect(
                                Rect::new(cx - 9.0, cy - 9.0, 18.0, 18.0).to_d2d(),
                                9.0,
                                if dot.active { p.text_primary } else { p.text_secondary },
                                1.5,
                            );
                        }
                        self.surface.fill_rounded_rect(
                            Rect::new(cx - 6.5, cy - 6.5, 13.0, 13.0).to_d2d(),
                            6.5,
                            rgb_color(dot.color, 1.0),
                        );
                        if dot.active {
                            self.surface.fill_rounded_rect(
                                Rect::new(cx - 2.0, cy - 2.0, 4.0, 4.0).to_d2d(),
                                2.0,
                                D2D1_COLOR_F {
                                    r: 1.0,
                                    g: 1.0,
                                    b: 1.0,
                                    a: 0.92,
                                },
                            );
                        }
                    }
                    if let Some(lbl) = hovered_label {
                        let max_right = dots.iter().map(|d| d.rect.right()).fold(0.0f32, f32::max);
                        if max_right < w - 82.0 {
                            self.surface.draw_text(
                                lbl,
                                Rect::new(w - 92.0, strip_y + 1.0, 80.0, 20.0).to_d2d(),
                                TextStyle::BodyRight,
                                p.text_secondary,
                                core,
                            );
                        }
                    }
                }
                MenuRow::ColorItem {
                    rect,
                    color,
                    label,
                    ..
                } => {
                    if self.hover_row == Some(i) {
                        self.surface
                            .fill_rounded_rect(rect.to_d2d(), 5.0, p.hover_bg);
                    }
                    self.surface.fill_rounded_rect(
                        Rect::new(rect.x + 12.0, rect.y + (rect.h - 11.0) * 0.5, 11.0, 11.0)
                            .to_d2d(),
                        5.5,
                        rgb_color(*color, 1.0),
                    );
                    self.surface.draw_text(
                        label,
                        Rect::new(rect.x + 36.0, rect.y, (rect.w - 48.0).max(20.0), rect.h)
                            .to_d2d(),
                        TextStyle::Caption,
                        p.text_primary,
                        core,
                    );
                }
                MenuRow::Item {
                    rect,
                    glyph: g,
                    icon_key,
                    label,
                    shortcut,
                    ..
                } => {
                    if self.hover_row == Some(i) {
                        self.surface
                            .fill_rounded_rect(rect.to_d2d(), 5.0, p.hover_bg);
                    }
                    if let Some(key) = icon_key {
                        self.surface.draw_shell_icon(
                            key,
                            false,
                            Rect::new(rect.x + 10.0, rect.y + (rect.h - 16.0) * 0.5, 16.0, 16.0)
                                .to_d2d(),
                            1.0,
                            core,
                        );
                    } else {
                        self.surface.draw_text(
                            g,
                            Rect::new(rect.x + 10.0, rect.y, 18.0, rect.h).to_d2d(),
                            TextStyle::Glyph14,
                            p.text_secondary,
                            core,
                        );
                    }
                    let text_right = if shortcut.is_empty() { 48.0 } else { 136.0 };
                    self.surface.draw_text(
                        label,
                        Rect::new(rect.x + 36.0, rect.y, (rect.w - text_right).max(20.0), rect.h)
                            .to_d2d(),
                        TextStyle::Caption,
                        p.text_primary,
                        core,
                    );
                    if !shortcut.is_empty() {
                        self.surface.draw_text(
                            shortcut,
                            Rect::new(rect.right() - 98.0, rect.y, 88.0, rect.h).to_d2d(),
                            TextStyle::BodyRight,
                            p.text_disabled,
                            core,
                        );
                    }
                }
            }
        }

        let _ = self.surface.end_frame();
    }

    fn dispatch_and_close(&mut self, hwnd: HWND, action: ContextMenuAction) {
        if self.dispatched {
            return;
        }
        self.dispatched = true;
        let payload = Box::new(ContextMenuResult {
            action,
            target: self.target.clone(),
            screen_x: self.screen_x,
            screen_y: self.screen_y,
        });
        unsafe {
            let _ = PostMessageW(
                Some(self.owner_hwnd),
                WM_CONTEXT_MENU_ACTION,
                WPARAM(0),
                LPARAM(Box::into_raw(payload) as isize),
            );
            let _ = DestroyWindow(hwnd);
            let _ = SetFocus(Some(self.owner_hwnd));
        }
    }
}

fn build_menu_layout(target: &ContextMenuTarget, width: f32) -> (Vec<StripButton>, Vec<MenuRow>, f32) {
    let mut strip = Vec::new();
    let mut rows = Vec::new();

    match target {
        ContextMenuTarget::Item { path, is_dir, is_pinned, is_favorite, show_open_location, tags } => {
            let actions = [
                (glyph::CUT, t("Cut"), ContextMenuAction::Cut),
                (glyph::COPY, t("Copy"), ContextMenuAction::Copy),
                (glyph::RENAME, t("Rename"), ContextMenuAction::Rename),
                (glyph::SHARE, t("Share"), ContextMenuAction::Share),
                (glyph::DELETE, t("Delete"), ContextMenuAction::Delete),
            ];
            let btn_w = (width - 20.0) / actions.len() as f32;
            for (i, (g, tip, act)) in actions.into_iter().enumerate() {
                strip.push(StripButton {
                    rect: Rect::new(10.0 + i as f32 * btn_w, 6.0, btn_w - 2.0, 34.0),
                    glyph: g,
                    tooltip: tip,
                    action: act,
                });
            }

            let mut y = 60.0;
            rows.push(MenuRow::Divider { y: y - 4.0 });

            if !tags.is_empty() {
                let mut dots = Vec::new();
                let mut dx = 14.0;
                let max_x = width - 14.0;
                let mut row_dots = Vec::new();
                for (tag_id, color, name, active) in tags {
                    if dx + 22.0 > max_x && !row_dots.is_empty() {
                        dots.extend(row_dots.drain(..));
                        rows.push(MenuRow::TagStrip { dots: std::mem::take(&mut dots) });
                        y += 28.0;
                        dx = 14.0;
                    }
                    row_dots.push(TagDotItem {
                        rect: Rect::new(dx, y + 3.0, 22.0, 22.0),
                        color: *color,
                        label: name.clone(),
                        active: *active,
                        action: ContextMenuAction::ToggleTag(*tag_id),
                    });
                    dx += 24.0;
                }
                if !row_dots.is_empty() {
                    dots.extend(row_dots);
                    rows.push(MenuRow::TagStrip { dots });
                    y += 28.0;
                }
                rows.push(MenuRow::Divider { y: y + 2.0 });
                y += 8.0;
            }

            let add_item = |rows: &mut Vec<MenuRow>, y: &mut f32, g: &'static str, label: String, sc: &'static str, act: ContextMenuAction| {
                rows.push(MenuRow::Item {
                    rect: Rect::new(6.0, *y, width - 12.0, 31.0),
                    glyph: g,
                    icon_key: None,
                    label,
                    shortcut: sc,
                    action: act,
                });
                *y += 32.0;
            };

            add_item(&mut rows, &mut y, glyph::FOLDER, t("Open").into(), "Enter", ContextMenuAction::Open);
            let is_lnk = !*is_dir
                && path
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.eq_ignore_ascii_case("lnk"))
                    .unwrap_or(false);
            if *is_dir {
                if *show_open_location {
                    add_item(&mut rows, &mut y, glyph::FOLDER, t("Open file location").into(), "", ContextMenuAction::OpenFileLocation);
                }
                add_item(&mut rows, &mut y, glyph::ADD, t("Open in new tab").into(), "", ContextMenuAction::OpenInNewTab);
                add_item(&mut rows, &mut y, glyph::NEW_WINDOW, t("Open in new window").into(), "", ContextMenuAction::OpenInNewWindow);
                add_item(
                    &mut rows,
                    &mut y,
                    glyph::PIN,
                    if *is_pinned {
                        t("Unpin from Quick access").into()
                    } else {
                        t("Pin to Quick access").into()
                    },
                    "",
                    ContextMenuAction::TogglePinQuickAccess,
                );
                add_item(&mut rows, &mut y, glyph::TERMINAL, t("Open in Terminal").into(), "", ContextMenuAction::OpenInTerminal);
                add_item(&mut rows, &mut y, glyph::CODE, t("Open in VS Code").into(), "", ContextMenuAction::OpenInVsCode);
            } else {
                let ext = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("");
                if crate::shell_integration::is_runas_ext(ext) {
                    add_item(
                        &mut rows,
                        &mut y,
                        glyph::SHIELD,
                        t("Run as administrator").into(),
                        "",
                        ContextMenuAction::RunAsAdmin,
                    );
                }
                if is_lnk || *show_open_location {
                    add_item(
                        &mut rows,
                        &mut y,
                        glyph::FOLDER,
                        t("Open file location").into(),
                        "",
                        ContextMenuAction::OpenFileLocation,
                    );
                }
                add_item(&mut rows, &mut y, glyph::OPEN_WITH, t("Open with...").into(), "", ContextMenuAction::OpenWith);
                add_item(&mut rows, &mut y, glyph::CODE, t("Open in VS Code").into(), "", ContextMenuAction::OpenInVsCode);
            }
            add_item(
                &mut rows,
                &mut y,
                if *is_favorite { glyph::STAR_FILLED } else { glyph::STAR },
                if *is_favorite {
                    t("Remove from Favorites").into()
                } else {
                    t("Add to Favorites").into()
                },
                "",
                ContextMenuAction::ToggleFavorite,
            );

            y += 4.0;
            rows.push(MenuRow::Divider { y: y - 2.0 });
            y += 4.0;

            if !*is_dir {
                let ext = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("");
                if crate::shell_integration::is_archive_ext(ext) {
                    add_item(&mut rows, &mut y, glyph::EXTRACT, t("Extract here").into(), "", ContextMenuAction::ExtractHere);
                    add_item(&mut rows, &mut y, glyph::EXTRACT, t("Extract to folder").into(), "", ContextMenuAction::ExtractToFolder);
                }
            }
            add_item(&mut rows, &mut y, glyph::ZIP, t("Compress to ZIP file").into(), "", ContextMenuAction::CompressToZip);
            add_item(&mut rows, &mut y, glyph::COPY, t("Copy as path").into(), "Ctrl+Shift+C", ContextMenuAction::CopyAsPath);

            y += 4.0;
            rows.push(MenuRow::Divider { y: y - 2.0 });
            y += 4.0;

            add_item(&mut rows, &mut y, glyph::DOCUMENT, t("Properties").into(), "Alt+Enter", ContextMenuAction::Properties);

            y += 4.0;
            rows.push(MenuRow::Divider { y: y - 2.0 });
            y += 4.0;

            add_item(&mut rows, &mut y, glyph::LIST_VIEW, t("Show more options").into(), "Shift+F10", ContextMenuAction::ShowMoreOptions);

            (strip, rows, y + 6.0)
        }
        ContextMenuTarget::AddTag { colors } => {
            let mut y = 8.0;
            for &c in colors {
                rows.push(MenuRow::ColorItem {
                    rect: Rect::new(6.0, y, width - 12.0, 31.0),
                    color: c,
                    label: crate::fs_engine::default_tag_name_for_color(c),
                    action: ContextMenuAction::AddTagWithColor(c),
                });
                y += 32.0;
            }
            (strip, rows, y + 6.0)
        }
        ContextMenuTarget::Tag { tag_id, color } => {
            let mut y = 12.0;
            let cols = 4usize;
            let cell_w = (width - 28.0) / cols as f32;
            for chunk_idx in 0..2 {
                let mut dots = Vec::new();
                for col in 0..cols {
                    let idx = chunk_idx * cols + col;
                    let c = crate::fs_engine::TAG_PALETTE[idx];
                    let dx = 14.0 + col as f32 * cell_w + (cell_w - 22.0) * 0.5;
                    dots.push(TagDotItem {
                        rect: Rect::new(dx, y, 22.0, 22.0),
                        color: c,
                        label: crate::fs_engine::default_tag_name_for_color(c),
                        active: c == *color,
                        action: ContextMenuAction::SetTagColor(*tag_id, c),
                    });
                }
                rows.push(MenuRow::TagStrip { dots });
                y += 28.0;
            }
            y += 2.0;
            rows.push(MenuRow::Divider { y });
            y += 6.0;
            rows.push(MenuRow::Item {
                rect: Rect::new(6.0, y, width - 12.0, 31.0),
                glyph: glyph::RENAME,
                icon_key: None,
                label: t("Rename tag").into(),
                shortcut: "",
                action: ContextMenuAction::RenameTag(*tag_id),
            });
            y += 32.0;
            rows.push(MenuRow::Item {
                rect: Rect::new(6.0, y, width - 12.0, 31.0),
                glyph: glyph::DELETE,
                icon_key: None,
                label: t("Remove tag").into(),
                shortcut: "",
                action: ContextMenuAction::RemoveTag(*tag_id),
            });
            y += 32.0;
            rows.push(MenuRow::Item {
                rect: Rect::new(6.0, y, width - 12.0, 31.0),
                glyph: glyph::REFRESH,
                icon_key: None,
                label: t("Reset default tags").into(),
                shortcut: "",
                action: ContextMenuAction::ResetDefaultTags,
            });
            y += 32.0;
            (strip, rows, y + 6.0)
        }
        ContextMenuTarget::Drive { is_removable, .. } => {
            let actions = [
                (glyph::REFRESH, t("Refresh"), ContextMenuAction::Refresh),
                (glyph::COPY, t("Copy as path"), ContextMenuAction::CopyAsPath),
                (glyph::DOCUMENT, t("Properties"), ContextMenuAction::Properties),
            ];
            let btn_w = (width - 20.0) / actions.len() as f32;
            for (i, (g, tip, act)) in actions.into_iter().enumerate() {
                strip.push(StripButton {
                    rect: Rect::new(10.0 + i as f32 * btn_w, 6.0, btn_w - 2.0, 34.0),
                    glyph: g,
                    tooltip: tip,
                    action: act,
                });
            }

            let mut y = 60.0;
            rows.push(MenuRow::Divider { y: y - 4.0 });

            let add_item = |rows: &mut Vec<MenuRow>, y: &mut f32, g: &'static str, label: String, sc: &'static str, act: ContextMenuAction| {
                rows.push(MenuRow::Item {
                    rect: Rect::new(6.0, *y, width - 12.0, 31.0),
                    glyph: g,
                    icon_key: None,
                    label,
                    shortcut: sc,
                    action: act,
                });
                *y += 32.0;
            };

            add_item(&mut rows, &mut y, glyph::FOLDER, t("Open").into(), "Enter", ContextMenuAction::Open);
            add_item(&mut rows, &mut y, glyph::ADD, t("Open in new tab").into(), "", ContextMenuAction::OpenInNewTab);
            add_item(&mut rows, &mut y, glyph::NEW_WINDOW, t("Open in new window").into(), "", ContextMenuAction::OpenInNewWindow);
            add_item(&mut rows, &mut y, glyph::TERMINAL, t("Open in Terminal").into(), "", ContextMenuAction::OpenInTerminal);
            add_item(&mut rows, &mut y, glyph::CODE, t("Open in VS Code").into(), "", ContextMenuAction::OpenInVsCode);

            y += 4.0;
            rows.push(MenuRow::Divider { y: y - 2.0 });
            y += 4.0;

            add_item(&mut rows, &mut y, glyph::FORMAT, t("Format...").into(), "", ContextMenuAction::FormatDrive);
            if *is_removable {
                add_item(&mut rows, &mut y, glyph::EJECT, t("Eject").into(), "", ContextMenuAction::EjectDrive);
            }
            add_item(&mut rows, &mut y, glyph::COPY, t("Copy as path").into(), "Ctrl+Shift+C", ContextMenuAction::CopyAsPath);

            y += 4.0;
            rows.push(MenuRow::Divider { y: y - 2.0 });
            y += 4.0;

            add_item(&mut rows, &mut y, glyph::DOCUMENT, t("Properties").into(), "Alt+Enter", ContextMenuAction::Properties);

            y += 4.0;
            rows.push(MenuRow::Divider { y: y - 2.0 });
            y += 4.0;

            add_item(&mut rows, &mut y, glyph::LIST_VIEW, t("Show more options").into(), "Shift+F10", ContextMenuAction::ShowMoreOptions);

            (strip, rows, y + 6.0)
        }
        ContextMenuTarget::ThisPc {
            from_sidebar,
            expanded,
        } => {
            let actions = [
                (glyph::REFRESH, t("Refresh"), ContextMenuAction::Refresh),
                (glyph::SETTINGS, t("Manage"), ContextMenuAction::ManageComputer),
                (glyph::INFO, t("Properties"), ContextMenuAction::Properties),
            ];
            let btn_w = (width - 20.0) / actions.len() as f32;
            for (i, (g, tip, act)) in actions.into_iter().enumerate() {
                strip.push(StripButton {
                    rect: Rect::new(10.0 + i as f32 * btn_w, 6.0, btn_w - 2.0, 34.0),
                    glyph: g,
                    tooltip: tip,
                    action: act,
                });
            }

            let mut y = 60.0;
            rows.push(MenuRow::Divider { y: y - 4.0 });

            let add_item = |rows: &mut Vec<MenuRow>, y: &mut f32, g: &'static str, label: String, sc: &'static str, act: ContextMenuAction| {
                rows.push(MenuRow::Item {
                    rect: Rect::new(6.0, *y, width - 12.0, 31.0),
                    glyph: g,
                    icon_key: None,
                    label,
                    shortcut: sc,
                    action: act,
                });
                *y += 32.0;
            };

            if *from_sidebar {
                add_item(&mut rows, &mut y, glyph::FOLDER, t("Open").into(), "Enter", ContextMenuAction::Open);
                let (exp_glyph, exp_label) = if *expanded {
                    (glyph::CHEVRON_UP, t("Collapse"))
                } else {
                    (glyph::CHEVRON_DOWN, t("Expand"))
                };
                add_item(&mut rows, &mut y, exp_glyph, exp_label.into(), "", ContextMenuAction::ToggleThisPcExpand);
                add_item(&mut rows, &mut y, glyph::ADD, t("Open in new tab").into(), "", ContextMenuAction::OpenInNewTab);
                add_item(&mut rows, &mut y, glyph::NEW_WINDOW, t("Open in new window").into(), "", ContextMenuAction::OpenInNewWindow);

                y += 4.0;
                rows.push(MenuRow::Divider { y: y - 2.0 });
                y += 4.0;
            }

            add_item(&mut rows, &mut y, glyph::SETTINGS, t("Manage").into(), "", ContextMenuAction::ManageComputer);
            add_item(&mut rows, &mut y, glyph::MAP_DRIVE, t("Map network drive").into(), "", ContextMenuAction::MapNetworkDrive);
            add_item(&mut rows, &mut y, glyph::DISCONNECT, t("Disconnect network drive").into(), "", ContextMenuAction::DisconnectNetworkDrive);
            add_item(&mut rows, &mut y, glyph::LINK, t("Add network location").into(), "", ContextMenuAction::AddNetworkLocation);

            y += 4.0;
            rows.push(MenuRow::Divider { y: y - 2.0 });
            y += 4.0;

            add_item(&mut rows, &mut y, glyph::REFRESH, t("Refresh").into(), "F5", ContextMenuAction::Refresh);
            add_item(&mut rows, &mut y, glyph::INFO, t("Properties").into(), "Alt+Enter", ContextMenuAction::Properties);

            y += 4.0;
            rows.push(MenuRow::Divider { y: y - 2.0 });
            y += 4.0;

            add_item(&mut rows, &mut y, glyph::LIST_VIEW, t("Show more options").into(), "Shift+F10", ContextMenuAction::ShowMoreOptions);

            (strip, rows, y + 6.0)
        }
        ContextMenuTarget::RecycleBinEmpty => {
            let mut y = 8.0;
            rows.push(MenuRow::Item {
                rect: Rect::new(6.0, y, width - 12.0, 31.0),
                glyph: glyph::DELETE,
                icon_key: None,
                label: t("Empty Recycle Bin").into(),
                shortcut: "",
                action: ContextMenuAction::EmptyRecycleBin,
            });
            y += 32.0;
            rows.push(MenuRow::Item {
                rect: Rect::new(6.0, y, width - 12.0, 31.0),
                glyph: glyph::REFRESH,
                icon_key: None,
                label: t("Refresh").into(),
                shortcut: "F5",
                action: ContextMenuAction::Refresh,
            });
            y += 32.0;
            (strip, rows, y + 6.0)
        }
        ContextMenuTarget::EmptySpace { new_templates, .. } => {
            let actions = [
                (glyph::PASTE, t("Paste"), ContextMenuAction::Paste),
                (glyph::REFRESH, t("Refresh"), ContextMenuAction::Refresh),
                (glyph::FOLDER, t("New folder"), ContextMenuAction::NewFolder),
            ];
            let btn_w = (width - 20.0) / actions.len() as f32;
            for (i, (g, tip, act)) in actions.into_iter().enumerate() {
                strip.push(StripButton {
                    rect: Rect::new(10.0 + i as f32 * btn_w, 6.0, btn_w - 2.0, 34.0),
                    glyph: g,
                    tooltip: tip,
                    action: act,
                });
            }

            let mut y = 60.0;
            rows.push(MenuRow::Divider { y: y - 4.0 });

            let add_item = |rows: &mut Vec<MenuRow>, y: &mut f32, g: &'static str, icon_key: Option<String>, label: String, sc: &'static str, act: ContextMenuAction| {
                rows.push(MenuRow::Item {
                    rect: Rect::new(6.0, *y, width - 12.0, 29.0),
                    glyph: g,
                    icon_key,
                    label,
                    shortcut: sc,
                    action: act,
                });
                *y += 30.0;
            };

            if new_templates.is_empty() {
                add_item(&mut rows, &mut y, glyph::FOLDER, Some("__DIR__".into()), t("New folder").into(), "", ContextMenuAction::NewFolder);
                add_item(&mut rows, &mut y, glyph::DOCUMENT, Some(".txt".into()), t("New text document").into(), "", ContextMenuAction::NewTextFile);
            } else {
                for (idx, (label, icon_key)) in new_templates.iter().take(12).enumerate() {
                    let row_label = if crate::i18n::is_tr() {
                        format!("Yeni {}", label)
                    } else {
                        format!("New {}", label)
                    };
                    add_item(
                        &mut rows,
                        &mut y,
                        glyph::DOCUMENT,
                        Some(icon_key.clone()),
                        row_label,
                        "",
                        ContextMenuAction::NewFromTemplate(idx),
                    );
                }
            }

            y += 4.0;
            rows.push(MenuRow::Divider { y: y - 2.0 });
            y += 4.0;

            add_item(&mut rows, &mut y, glyph::TERMINAL, None, t("Open in Terminal").into(), "", ContextMenuAction::OpenInTerminal);
            add_item(&mut rows, &mut y, glyph::CODE, None, t("Open in VS Code").into(), "", ContextMenuAction::OpenInVsCode);
            add_item(&mut rows, &mut y, glyph::REFRESH, None, t("Refresh").into(), "F5", ContextMenuAction::Refresh);

            y += 4.0;
            rows.push(MenuRow::Divider { y: y - 2.0 });
            y += 4.0;

            add_item(&mut rows, &mut y, glyph::DOCUMENT, None, t("Properties").into(), "Alt+Enter", ContextMenuAction::Properties);
            add_item(&mut rows, &mut y, glyph::LIST_VIEW, None, t("Show more options").into(), "Shift+F10", ContextMenuAction::ShowMoreOptions);

            (strip, rows, y + 6.0)
        }
    }
}

/// Spawns the borderless Windows 11 Acrylic right-click context menu at `(screen_x, screen_y)`.
pub fn show_context_menu(
    owner_hwnd: HWND,
    core: Rc<GraphicsCore>,
    mode: ThemeMode,
    target: ContextMenuTarget,
    screen_x: i32,
    screen_y: i32,
) -> WinResult<()> {
    unsafe {
        let hinst = GetModuleHandleW(None)?;
        let class_name = w!("WinRustAcrylicContextMenu");

        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_DROPSHADOW,
            lpfnWndProc: Some(popup_wndproc),
            hInstance: hinst.into(),
            lpszClassName: class_name,
            ..Default::default()
        };
        let _ = RegisterClassExW(&wc);

        let dpi = GetDpiForWindow(owner_hwnd).max(96) as f32;
        let scale = dpi / 96.0;

        let width_dip = 286.0f32;
        let (strip, rows, height_dip) = build_menu_layout(&target, width_dip);
        let width_px = (width_dip * scale).round() as i32;
        let height_px = (height_dip * scale).round() as i32;

        // Clamp cleanly inside monitor work area so the menu never clips off-screen.
        let mon = MonitorFromPoint(POINT { x: screen_x, y: screen_y }, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let (mut px, mut py) = (screen_x, screen_y);
        if GetMonitorInfoW(mon, &mut mi).as_bool() {
            let work: RECT = mi.rcWork;
            if px + width_px > work.right {
                px = (work.right - width_px - 4).max(work.left);
            }
            if py + height_px > work.bottom {
                py = (py - height_px).max(work.top);
            }
        }

        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOREDIRECTIONBITMAP,
            class_name,
            w!(""),
            WS_POPUP,
            px,
            py,
            width_px,
            height_px,
            Some(owner_hwnd),
            None,
            Some(hinst.into()),
            None,
        )?;

        apply_acrylic_backdrop(hwnd, mode.is_dark());
        let surface = WindowSurface::new(&core, hwnd, width_px as u32, height_px as u32, dpi)?;
        let state = Rc::new(RefCell::new(PopupState {
            owner_hwnd,
            target,
            screen_x,
            screen_y,
            palette: FluentPalette::from_system(mode),
            core,
            surface,
            strip,
            rows,
            hover_strip: None,
            hover_row: None,
            hover_tag: None,
            dispatched: false,
            tracking_mouse: false,
        }));

        let raw = Rc::into_raw(state.clone());
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, raw as isize);

        state.borrow_mut().render();
        let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
        let _ = SetForegroundWindow(hwnd);
        Ok(())
    }
}

unsafe extern "system" fn popup_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_NCCREATE {
        let cs = &*(lparam.0 as *const CREATESTRUCTW);
        if !cs.lpCreateParams.is_null() {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
        }
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }

    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const RefCell<PopupState>;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }

    if msg == WM_NCDESTROY {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        let _ = Rc::from_raw(ptr);
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }

    let state_rc = &*ptr;
    match msg {
        WM_PAINT => {
            if let Ok(mut st) = state_rc.try_borrow_mut() {
                st.render();
            }
            LRESULT(0)
        }
        WM_ACTIVATE => {
            if (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE {
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let x_px = (lparam.0 & 0xFFFF) as i16 as f32;
            let y_px = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
            let mut should_render = false;
            if let Ok(mut st) = state_rc.try_borrow_mut() {
                if !st.tracking_mouse {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    let _ = TrackMouseEvent(&mut tme);
                    st.tracking_mouse = true;
                }
                let scale = 96.0 / st.surface.dpi;
                let x = x_px * scale;
                let y = y_px * scale;
                let new_strip = st.strip.iter().position(|b| b.rect.contains(x, y));
                let mut new_tag: Option<(usize, usize)> = None;
                let new_row = st.rows.iter().position(|r| match r {
                    MenuRow::Item { rect, .. } | MenuRow::ColorItem { rect, .. } => {
                        rect.contains(x, y)
                    }
                    MenuRow::TagStrip { dots } => {
                        if let Some(di) = dots.iter().position(|d| d.rect.contains(x, y)) {
                            let _ = di;
                        }
                        false
                    }
                    MenuRow::Divider { .. } => false,
                });
                for (ri, r) in st.rows.iter().enumerate() {
                    if let MenuRow::TagStrip { dots } = r {
                        if let Some(di) = dots.iter().position(|d| d.rect.contains(x, y)) {
                            new_tag = Some((ri, di));
                            break;
                        }
                    }
                }
                if new_strip != st.hover_strip || new_row != st.hover_row || new_tag != st.hover_tag
                {
                    st.hover_strip = new_strip;
                    st.hover_row = new_row;
                    st.hover_tag = new_tag;
                    should_render = true;
                }
                if should_render {
                    st.render();
                }
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            if let Ok(mut st) = state_rc.try_borrow_mut() {
                st.tracking_mouse = false;
                st.hover_strip = None;
                st.hover_row = None;
                st.hover_tag = None;
                st.render();
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let x_px = (lparam.0 & 0xFFFF) as i16 as f32;
            let y_px = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
            let chosen = if let Ok(st) = state_rc.try_borrow() {
                let scale = 96.0 / st.surface.dpi;
                let x = x_px * scale;
                let y = y_px * scale;
                if let Some(btn) = st.strip.iter().find(|b| b.rect.contains(x, y)) {
                    Some(btn.action)
                } else {
                    st.rows.iter().find_map(|r| match r {
                        MenuRow::Item { rect, action, .. }
                        | MenuRow::ColorItem { rect, action, .. }
                            if rect.contains(x, y) =>
                        {
                            Some(*action)
                        }
                        MenuRow::TagStrip { dots } => dots
                            .iter()
                            .find(|d| d.rect.contains(x, y))
                            .map(|d| d.action),
                        _ => None,
                    })
                }
            } else {
                None
            };
            if let Some(action) = chosen {
                if let Ok(mut st) = state_rc.try_borrow_mut() {
                    st.dispatch_and_close(hwnd, action);
                }
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let vk = wparam.0 as u16;
            if vk == VK_ESCAPE.0 {
                let owner = state_rc.try_borrow().ok().map(|st| st.owner_hwnd);
                let _ = DestroyWindow(hwnd);
                if let Some(owner_hwnd) = owner {
                    let _ = SetForegroundWindow(owner_hwnd);
                    let _ = SetFocus(Some(owner_hwnd));
                }
                return LRESULT(0);
            }
            if vk == VK_DOWN.0 || vk == VK_UP.0 {
                if let Ok(mut st) = state_rc.try_borrow_mut() {
                    let selectable: Vec<usize> = st
                        .rows
                        .iter()
                        .enumerate()
                        .filter_map(|(i, r)| match r {
                            MenuRow::Item { .. } | MenuRow::ColorItem { .. } => Some(i),
                            _ => None,
                        })
                        .collect();
                    if !selectable.is_empty() {
                        let cur_pos = st
                            .hover_row
                            .and_then(|hr| selectable.iter().position(|&i| i == hr));
                        let next_pos = match (cur_pos, vk == VK_DOWN.0) {
                            (None, true) => 0,
                            (None, false) => selectable.len() - 1,
                            (Some(p), true) => (p + 1) % selectable.len(),
                            (Some(p), false) => (p + selectable.len() - 1) % selectable.len(),
                        };
                        st.hover_strip = None;
                        st.hover_row = Some(selectable[next_pos]);
                        st.render();
                    }
                }
                return LRESULT(0);
            }
            if vk == VK_RETURN.0 {
                let act = state_rc.try_borrow().ok().and_then(|st| {
                    st.hover_row.and_then(|i| match st.rows.get(i) {
                        Some(MenuRow::Item { action, .. })
                        | Some(MenuRow::ColorItem { action, .. }) => Some(*action),
                        _ => None,
                    })
                });
                if let Some(action) = act {
                    if let Ok(mut st) = state_rc.try_borrow_mut() {
                        st.dispatch_and_close(hwnd, action);
                    }
                }
                return LRESULT(0);
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
