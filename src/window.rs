use std::cell::RefCell;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;

use windows::core::{w, Result as WinResult};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{ClientToScreen, ScreenToClient};
use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_DIRECTORY;
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::{IDropTarget, RegisterDragDrop, RevokeDragDrop};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, SetFocus, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
    VK_A, VK_BACK, VK_C, VK_CONTROL, VK_D, VK_DELETE, VK_DOWN, VK_E, VK_END, VK_ESCAPE, VK_F,
    VK_F10, VK_F11, VK_F2, VK_F3, VK_F4, VK_F5, VK_H, VK_HOME, VK_L, VK_LEFT, VK_MENU, VK_N,
    VK_NEXT, VK_P, VK_PRIOR, VK_R, VK_RETURN, VK_RIGHT, VK_SHIFT, VK_SPACE, VK_T, VK_TAB, VK_UP,
    VK_V, VK_W, VK_X, VK_Y, VK_Z,
};
use windows::Win32::UI::Shell::{
    ExtractIconExW, SHGetFileInfoW, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON, SHGFI_SMALLICON,
    SHGFI_USEFILEATTRIBUTES,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyWindow, DispatchMessageW, GetClientRect,
    GetMessageW, GetWindowLongPtrW, IsIconic, IsZoomed, LoadCursorW, PostQuitMessage,
    RegisterClassExW, SetCursor, SetForegroundWindow, SetTimer, SetWindowLongPtrW, SetWindowPos,
    ShowWindow, TranslateMessage, CREATESTRUCTW, CS_DBLCLKS, CS_HREDRAW, CS_VREDRAW, GWLP_USERDATA,
    HICON, HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTCAPTION, HTCLIENT, HTLEFT, HTMAXBUTTON,
    HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT, IDC_ARROW, IDC_SIZEWE, MSG, NCCALCSIZE_PARAMS,
    SC_MAXIMIZE, SC_RESTORE,
    SM_CXFRAME, SM_CXPADDEDBORDER, SM_CYFRAME, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SWP_NOZORDER, SW_HIDE, SW_MINIMIZE, SW_RESTORE, SW_SHOW, WA_INACTIVE, WM_ACTIVATE,
    WM_CHAR, WM_CLOSE, WM_COPYDATA, WM_DESTROY, WM_DPICHANGED, WM_KEYDOWN, WM_LBUTTONDBLCLK,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCCALCSIZE, WM_NCCREATE,
    WM_NCDESTROY, WM_NCHITTEST, WM_NCLBUTTONDOWN, WM_NCLBUTTONUP, WM_NCMOUSELEAVE, WM_NCMOUSEMOVE,
    WM_PAINT, WM_RBUTTONUP, WM_SETTINGCHANGE, WM_SIZE, WM_SYSCHAR, WM_SYSCOMMAND, WM_SYSKEYDOWN,
    WM_TIMER, WM_XBUTTONUP,
    WNDCLASSEXW, WS_CAPTION, WS_CLIPCHILDREN, WS_EX_NOREDIRECTIONBITMAP, WS_MAXIMIZEBOX,
    WS_MINIMIZEBOX, WS_THICKFRAME,
};

use crate::background::{
    launch_staged_update_and_restart, spawn_async_search, spawn_folder_size,
    spawn_hash_calculation, spawn_startup_extras, spawn_update_check, AsyncScanResult, DirWatcher,
    FileHashes, FolderSizeInfo, StartupExtras, UpdateCheckOutcome, WM_ASYNC_SCAN_DONE,
    WM_DIR_CHANGED, WM_FOLDER_SIZE_DONE, WM_HASH_DONE, WM_STARTUP_EXTRAS_DONE,
    WM_UPDATE_CHECK_DONE,
};
use crate::context_menu::{
    show_context_menu, ContextMenuAction, ContextMenuResult, ContextMenuTarget,
    WM_CONTEXT_MENU_ACTION,
};
use crate::dwm::{apply_mica_backdrop, detect_system_theme, refresh_theme};
use crate::fs_engine::{
    create_from_template, create_new_folder, create_new_text_file, enumerate_network_snapshot,
    parse_unc_host, rename_path, sort_entries, Location, NetworkCategory, NetworkSnapshot,
    NewTemplateKind, ViewMode,
};
use crate::renderer::{GraphicsCore, WindowSurface};
use crate::shell_integration::{
    add_network_location_wizard, compress_to_zip, copy_or_move_paths, delete_paths,
    delete_recycle_bin_pidls, disconnect_network_drive_dialog, eject_drive, extract_archive,
    format_drive_dialog, get_clipboard_text, launch_new_shortcut_wizard, map_network_drive_dialog,
    open_advanced_sharing_settings, open_computer_management, open_folder_options,
    open_in_terminal, open_in_vscode, open_network_and_sharing_center, open_path,
    open_shell_pidl, open_this_pc_properties, open_with_dialog,
    paste_clipboard_files, resolve_shortcut_target, restore_default_windows_explorer,
    restore_recycle_bin_pidls, run_as_administrator, set_clipboard_files, set_clipboard_text,
    share_paths,
    empty_recycle_bin, show_native_shell_context_menu, show_native_shell_context_menu_pidl,
    show_properties, start_ole_file_drag, DragHoverPayload, DropPayload,
    ExplorerDropTarget, WM_EXPLORER_DRAG_LEAVE, WM_EXPLORER_DRAG_OVER, WM_EXPLORER_DROP_FILES,
    WM_NETWORK_DISCOVERY_DONE,
};
use crate::ui_components::{
    DragOverlay, DropdownKind, ExplorerUi, FocusedInput, HitTarget, PopoverItemAction, Rect,
    SidebarKey, TextInputState, ToolbarAction,
};

const TIMER_SCROLL: usize = 1;
const TIMER_CARET: usize = 2;
const TIMER_UPDATE_MSG: usize = 3;

enum UndoOp {
    Rename { old_path: PathBuf, new_path: PathBuf },
    Create { path: PathBuf },
    Copy { created_paths: Vec<PathBuf> },
    Move { pairs: Vec<(PathBuf, PathBuf)> },
}

enum DeferredAction {
    OpenPath(PathBuf),
    RunAsAdmin(PathBuf),
    OpenWith(PathBuf),
    OpenInNewWindow(PathBuf),
    OpenInTerminal(PathBuf),
    OpenInVsCode(PathBuf),
    CompressToZip(PathBuf),
    ExtractArchive { path: PathBuf, into_subfolder: bool },
    ComputeHashes(PathBuf),
    RunAsyncSearch,
    FormatDrive(char),
    EjectDrive(char),
    OpenShellPidl(Vec<u8>),
    SharePaths(Vec<PathBuf>),
    ShowProperties(PathBuf),
    LaunchShortcutWizard(PathBuf),
    MapNetworkDrive,
    DisconnectNetworkDrive,
    AddNetworkLocation,
    OpenNetworkSharingCenter,
    OpenAdvancedSharingSettings,
    OpenFolderOptions,
    OpenComputerManagement,
    OpenThisPcProperties,
    ApplyStagedUpdate { staged_dir: PathBuf },
    RestoreDefaultExplorer,
    DeletePaths { paths: Vec<PathBuf>, permanent: bool },
    RecycleUndo(Vec<PathBuf>),
    MoveBack(Vec<(PathBuf, PathBuf)>),
    PasteFiles(PathBuf),
    DropFiles { paths: Vec<PathBuf>, dest_dir: PathBuf, is_move: bool },
    StartDrag(Vec<PathBuf>),
    ShowAcrylicMenu { target: ContextMenuTarget, screen_x: i32, screen_y: i32 },
    ShowNativeMenu { path: PathBuf, screen_x: i32, screen_y: i32 },
    ShowNativeMenuPidl { pidl: Vec<u8>, screen_x: i32, screen_y: i32 },
    EmptyRecycleBin,
    RestoreRecycleBinItems(Vec<Vec<u8>>),
    DeleteRecycleBinItems(Vec<Vec<u8>>),
    LaunchNewWindow,
    CloseWindow,
    QuitProcess,
    MinimizeWindow,
    ToggleMaximize,
}

pub struct WindowController {
    pub hwnd: HWND,
    pub core: Rc<GraphicsCore>,
    pub surface: WindowSurface,
    pub ui: ExplorerUi,
    dir_watcher: DirWatcher,
    standby_hidden: bool,
    tracking_mouse: bool,
    scroll_timer_active: bool,
    pending_drag: Option<(f32, f32, Vec<PathBuf>)>,
    deferred: Vec<DeferredAction>,
    undo_stack: Vec<UndoOp>,
    redo_stack: Vec<UndoOp>,
    closed_tabs: Vec<Location>,
    pending_update: Option<(String, PathBuf)>,
    update_prompted: bool,
    drag_hover_tab: Option<(usize, std::time::Instant)>,
}

impl WindowController {
    fn new(hwnd: HWND, initial_location: Location, select_file: Option<PathBuf>) -> WinResult<Self> {
        let dpi = unsafe { GetDpiForWindow(hwnd).max(96) as f32 };
        let mut rc = RECT::default();
        unsafe {
            let _ = GetClientRect(hwnd, &mut rc);
        }
        let w = (rc.right - rc.left).max(1) as u32;
        let h = (rc.bottom - rc.top).max(1) as u32;

        let mode = detect_system_theme();
        apply_mica_backdrop(hwnd, mode.is_dark());

        let core = Rc::new(GraphicsCore::new()?);
        let surface = WindowSurface::new(&core, hwnd, w, h, dpi)?;
        let mut ui = ExplorerUi::new(mode, initial_location);
        ui.is_maximized = unsafe { IsZoomed(hwnd).as_bool() };

        if let Some(target) = select_file {
            if let Some(pos) = ui.tab().entries.iter().position(|e| e.path == target) {
                ui.tab_mut().selected.clear();
                ui.tab_mut().selected.insert(pos);
                ui.tab_mut().focused_idx = Some(pos);
                ui.ensure_item_visible(pos);
            }
        }

        unsafe {
            let _ = SetTimer(Some(hwnd), TIMER_CARET, 530, None);
        }

        if std::env::args().any(|a| a.eq_ignore_ascii_case("--just-updated")) {
            ui.update_status_msg = Some(format!(
                "{} (v{})",
                crate::i18n::t("Updated"),
                env!("CARGO_PKG_VERSION")
            ));
            unsafe {
                let _ = SetTimer(Some(hwnd), TIMER_UPDATE_MSG, 5000, None);
            }
        }

        let mut dir_watcher = DirWatcher::new();
        dir_watcher.watch(hwnd, ui.tab().location.as_dir().map(|p| p.to_path_buf()));

        Ok(Self {
            hwnd,
            core,
            surface,
            ui,
            dir_watcher,
            standby_hidden: false,
            tracking_mouse: false,
            scroll_timer_active: false,
            pending_drag: None,
            deferred: Vec::new(),
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            closed_tabs: Vec::new(),
            pending_update: None,
            update_prompted: false,
            drag_hover_tab: None,
        })
    }

    fn record_undo(&mut self, op: UndoOp) {
        self.undo_stack.push(op);
        if self.undo_stack.len() > 64 {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
    }

    fn trigger_undo(&mut self) {
        let Some(op) = self.undo_stack.pop() else {
            return;
        };
        match op {
            UndoOp::Rename { old_path, new_path } => {
                if fs::rename(&new_path, &old_path).is_ok() {
                    self.redo_stack.push(UndoOp::Rename { old_path, new_path });
                    self.ui.refresh_all();
                }
            }
            UndoOp::Create { path } => {
                if path.exists() {
                    self.deferred.push(DeferredAction::RecycleUndo(vec![path]));
                }
            }
            UndoOp::Copy { created_paths } => {
                let existing: Vec<PathBuf> =
                    created_paths.into_iter().filter(|p| p.exists()).collect();
                if !existing.is_empty() {
                    self.deferred.push(DeferredAction::RecycleUndo(existing));
                }
            }
            UndoOp::Move { pairs } => {
                let rev: Vec<(PathBuf, PathBuf)> = pairs
                    .iter()
                    .map(|(old_p, new_p)| (new_p.clone(), old_p.clone()))
                    .filter(|(src, _)| src.exists())
                    .collect();
                if !rev.is_empty() {
                    self.redo_stack.push(UndoOp::Move { pairs });
                    self.deferred.push(DeferredAction::MoveBack(rev));
                }
            }
        }
    }

    fn trigger_redo(&mut self) {
        let Some(op) = self.redo_stack.pop() else {
            return;
        };
        match op {
            UndoOp::Rename { old_path, new_path } => {
                if fs::rename(&old_path, &new_path).is_ok() {
                    self.undo_stack.push(UndoOp::Rename { old_path, new_path });
                    self.ui.refresh_all();
                }
            }
            UndoOp::Move { pairs } => {
                let fwd: Vec<(PathBuf, PathBuf)> = pairs
                    .iter()
                    .filter(|(src, _)| src.exists())
                    .cloned()
                    .collect();
                if !fwd.is_empty() {
                    self.undo_stack.push(UndoOp::Move { pairs });
                    self.deferred.push(DeferredAction::MoveBack(fwd));
                }
            }
            _ => {}
        }
    }

    fn enter_standby(&mut self) {
        self.dir_watcher.stop();
        self.ui.reset_for_standby();
        self.surface.clear_icon_cache();
        self.standby_hidden = true;
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
    }

    fn wake_from_ipc(&mut self, loc: Location, select_file: Option<PathBuf>) {
        if self.standby_hidden {
            self.standby_hidden = false;
            self.ui.navigate_active(loc);
            if let Some(target) = select_file {
                if let Some(pos) = self.ui.tab().entries.iter().position(|e| e.path == target) {
                    self.ui.tab_mut().selected.clear();
                    self.ui.tab_mut().selected.insert(pos);
                    self.ui.tab_mut().focused_idx = Some(pos);
                    self.ui.ensure_item_visible(pos);
                }
            }
            self.render();
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_SHOW);
                let _ = SetForegroundWindow(self.hwnd);
                let _ = SetFocus(Some(self.hwnd));
                if !IsIconic(self.hwnd).as_bool() {
                    let mut rc = RECT::default();
                    if GetClientRect(self.hwnd, &mut rc).is_ok() {
                        let cw = (rc.right - rc.left).max(0) as u32;
                        let ch = (rc.bottom - rc.top).max(0) as u32;
                        if cw >= 32
                            && ch >= 32
                            && (cw != self.surface.width_px || ch != self.surface.height_px)
                        {
                            self.render();
                        }
                    }
                }
            }
        } else {
            if let Some(existing_idx) = self.ui.tabs.iter().position(|t| t.location == loc) {
                if select_file.is_none() {
                    self.ui.active_tab = existing_idx;
                    self.ui.ensure_active_tab_visible = true;
                } else {
                    self.ui.new_tab(loc);
                }
            } else {
                self.ui.new_tab(loc);
            }
            if let Some(target) = select_file {
                if let Some(pos) = self.ui.tab().entries.iter().position(|e| e.path == target) {
                    self.ui.tab_mut().selected.clear();
                    self.ui.tab_mut().selected.insert(pos);
                    self.ui.tab_mut().focused_idx = Some(pos);
                    self.ui.ensure_item_visible(pos);
                }
            }
            unsafe {
                if IsIconic(self.hwnd).as_bool() {
                    let _ = ShowWindow(self.hwnd, SW_RESTORE);
                }
                let _ = SetForegroundWindow(self.hwnd);
                let _ = SetFocus(Some(self.hwnd));
            }
            self.render();
        }
        if let Some((ver, _dir)) = self.pending_update.clone() {
            if !self.update_prompted {
                self.update_prompted = true;
                self.ui.update_dialog_version = Some(ver);
                self.render();
            }
        }
        self.maybe_scan_network();
    }

    fn render(&mut self) {
        unsafe {
            if !IsIconic(self.hwnd).as_bool() {
                let mut rc = RECT::default();
                if GetClientRect(self.hwnd, &mut rc).is_ok() {
                    let cw = (rc.right - rc.left).max(0) as u32;
                    let ch = (rc.bottom - rc.top).max(0) as u32;
                    if cw >= 32
                        && ch >= 32
                        && (cw != self.surface.width_px || ch != self.surface.height_px)
                    {
                        let _ = self.surface.resize(cw, ch);
                    }
                }
            }
        }
        let cur_dir = self.ui.tab().location.as_dir().map(|p| p.to_path_buf());
        self.dir_watcher.watch(self.hwnd, cur_dir);
        if self.ui.details_pane_open && self.ui.tab().selected.len() == 1 {
            let folder_to_size = self
                .ui
                .tab()
                .selected
                .iter()
                .next()
                .and_then(|&idx| self.ui.tab().entries.get(idx))
                .filter(|e| e.is_dir)
                .map(|e| e.path.clone());
            if let Some(p) = folder_to_size {
                if !self.ui.folder_sizes.contains_key(&p)
                    && self.ui.pending_folder_size.as_ref() != Some(&p)
                {
                    self.ui.pending_folder_size = Some(p.clone());
                    spawn_folder_size(self.hwnd, p);
                }
            }
        }
        self.ui.render(&mut self.surface, &self.core);
    }

    fn ensure_scroll_timer(&mut self) {
        if !self.scroll_timer_active {
            self.scroll_timer_active = true;
            unsafe {
                let _ = SetTimer(Some(self.hwnd), TIMER_SCROLL, 8, None);
            }
        }
    }

    fn to_dip(&self, px: f32) -> f32 {
        px * 96.0 / self.surface.dpi
    }

    #[inline]
    fn key_down(vk: u16) -> bool {
        unsafe { GetKeyState(vk as i32) < 0 }
    }

    fn spawn_network_discovery(&mut self) {
        if self.ui.network_scanning {
            return;
        }
        self.ui.network_scanning = true;
        let drives = self.ui.drives.clone();
        let hwnd_raw = self.hwnd.0 as isize;
        std::thread::spawn(move || unsafe {
            use windows::Win32::System::Com::{
                CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED,
            };
            use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

            let hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let snap = enumerate_network_snapshot(&drives);
            if hr.is_ok() {
                CoUninitialize();
            }
            let boxed = Box::into_raw(Box::new(snap));
            let target = HWND(hwnd_raw as *mut std::ffi::c_void);
            if PostMessageW(Some(target), WM_NETWORK_DISCOVERY_DONE, WPARAM(0), LPARAM(boxed as isize)).is_err() {
                drop(Box::from_raw(boxed));
            }
        });
    }

    fn maybe_scan_network(&mut self) {
        if matches!(self.ui.tab().location, Location::Network) {
            self.spawn_network_discovery();
        }
    }

    fn commit_address_bar(&mut self) {
        let raw = self.ui.address_input.text.trim().to_string();
        self.ui.focused_input = FocusedInput::None;
        if raw.is_empty() {
            return;
        }
        if raw.eq_ignore_ascii_case("home") {
            self.ui.navigate_active(Location::Home);
        } else if raw.eq_ignore_ascii_case("gallery") || raw.eq_ignore_ascii_case("galeri") {
            self.ui.navigate_active(Location::Gallery);
        } else if raw.eq_ignore_ascii_case("this pc") || raw.eq_ignore_ascii_case("computer") {
            self.ui.navigate_active(Location::ThisPc);
        } else if raw.eq_ignore_ascii_case("network") || raw.eq_ignore_ascii_case("ağ") {
            self.ui.navigate_active(Location::Network);
            self.spawn_network_discovery();
        } else if let Some(host) = parse_unc_host(&raw) {
            self.ui.navigate_active(Location::NetworkHost(host));
        } else {
            let mut pb = PathBuf::from(&raw);
            if raw.len() == 2 && raw.ends_with(':') {
                pb = PathBuf::from(format!("{}\\", raw));
            }
            if pb.is_dir() {
                self.ui.navigate_active(Location::Directory(pb));
            } else if pb.is_file() {
                self.deferred.push(DeferredAction::OpenPath(pb));
            }
        }
    }

    fn commit_tag_rename(&mut self) {
        let Some(tag_id) = self.ui.rename_tag_id.take() else {
            self.ui.focused_input = FocusedInput::None;
            return;
        };
        let new_name = self.ui.rename_input.text.clone();
        self.ui.focused_input = FocusedInput::None;
        self.ui.tag_store.rename_tag(tag_id, &new_name);
        if matches!(self.ui.tab().location, Location::Tag(id) if id == tag_id) {
            self.ui.refresh_active_tab();
        }
    }

    fn commit_rename(&mut self) {
        let Some(idx) = self.ui.rename_index.take() else {
            self.ui.focused_input = FocusedInput::None;
            return;
        };
        let new_name = self.ui.rename_input.text.clone();
        self.ui.focused_input = FocusedInput::None;
        if let Some(entry) = self.ui.tab().entries.get(idx) {
            let path = entry.path.clone();
            if let Ok(new_path) = rename_path(&path, &new_name) {
                if new_path != path {
                    self.record_undo(UndoOp::Rename {
                        old_path: path,
                        new_path: new_path.clone(),
                    });
                }
                self.ui.refresh_all();
                if let Some(pos) = self.ui.tab().entries.iter().position(|e| e.path == new_path) {
                    self.ui.tab_mut().selected.clear();
                    self.ui.tab_mut().selected.insert(pos);
                    self.ui.tab_mut().focused_idx = Some(pos);
                }
            }
        }
    }

    fn select_and_rename_created(&mut self, created: PathBuf) {
        self.record_undo(UndoOp::Create {
            path: created.clone(),
        });
        self.ui.refresh_all();
        if let Some(pos) = self.ui.tab().entries.iter().position(|e| e.path == created) {
            self.ui.tab_mut().selected.clear();
            self.ui.tab_mut().selected.insert(pos);
            self.ui.tab_mut().focused_idx = Some(pos);
            self.ui.ensure_item_visible(pos);
            self.ui.begin_rename();
        }
    }

    fn focused_pane_dir(&self) -> Option<PathBuf> {
        if self.ui.dual_pane && self.ui.pane2_focused {
            self.ui.secondary_tab.location.as_dir().map(|p| p.to_path_buf())
        } else {
            self.ui.tab().location.as_dir().map(|p| p.to_path_buf())
        }
    }

    fn focused_pane_selected_paths(&self) -> Vec<PathBuf> {
        if self.ui.dual_pane && self.ui.pane2_focused {
            self.ui.secondary_tab.selected_paths()
        } else {
            self.ui.tab().selected_paths()
        }
    }

    fn trigger_new_folder(&mut self) {
        if let Some(dir) = self.focused_pane_dir() {
            if let Ok(created) = create_new_folder(&dir) {
                if self.ui.dual_pane && self.ui.pane2_focused {
                    self.ui.refresh_all();
                } else {
                    self.select_and_rename_created(created);
                }
            }
        }
    }

    fn trigger_new_text_file(&mut self) {
        if let Some(dir) = self.focused_pane_dir() {
            if let Ok(created) = create_new_text_file(&dir) {
                if self.ui.dual_pane && self.ui.pane2_focused {
                    self.ui.refresh_all();
                } else {
                    self.select_and_rename_created(created);
                }
            }
        }
    }

    fn trigger_new_from_template(&mut self, idx: usize) {
        let Some(dir) = self.focused_pane_dir() else {
            return;
        };
        let Some(tpl) = self.ui.new_templates.get(idx).cloned() else {
            return;
        };
        if tpl.kind == NewTemplateKind::Shortcut {
            self.deferred.push(DeferredAction::LaunchShortcutWizard(dir));
            return;
        }
        if let Ok(Some(created)) = create_from_template(&dir, &tpl) {
            if self.ui.dual_pane && self.ui.pane2_focused {
                self.ui.refresh_all();
            } else {
                self.select_and_rename_created(created);
            }
        }
    }

    fn trigger_copy(&mut self, is_cut: bool) {
        let paths = self.focused_pane_selected_paths();
        if paths.is_empty() {
            return;
        }
        if set_clipboard_files(self.hwnd, &paths, is_cut) {
            self.ui.cut_paths.clear();
            if is_cut {
                self.ui.cut_paths.extend(paths);
            }
        }
    }

    fn trigger_copy_as_path(&mut self) {
        let paths = self.focused_pane_selected_paths();
        if paths.is_empty() {
            return;
        }
        let text = paths
            .iter()
            .map(|p| format!("\"{}\"", p.to_string_lossy()))
            .collect::<Vec<_>>()
            .join("\r\n");
        set_clipboard_text(self.hwnd, &text);
    }

    fn trigger_paste(&mut self) {
        if let Some(dir) = self.focused_pane_dir() {
            self.deferred.push(DeferredAction::PasteFiles(dir));
        }
    }

    fn trigger_delete(&mut self, permanent: bool) {
        if matches!(
            &self.ui.tab().location,
            Location::ShellFolder { display_name, .. } if display_name == crate::i18n::t("Recycle Bin")
        ) && !self.ui.tab().selected.is_empty()
        {
            let pidls: Vec<Vec<u8>> = self
                .ui
                .tab()
                .selected
                .iter()
                .filter_map(|&i| self.ui.tab().entries.get(i).and_then(|e| e.shell_pidl.clone()))
                .collect();
            if !pidls.is_empty() {
                self.deferred
                    .push(DeferredAction::DeleteRecycleBinItems(pidls));
                return;
            }
        }
        let paths = self.focused_pane_selected_paths();
        if !paths.is_empty() {
            self.deferred.push(DeferredAction::DeletePaths { paths, permanent });
        }
    }

    fn trigger_properties(&mut self) {
        if self.ui.dual_pane && self.ui.pane2_focused {
            let target = self
                .ui
                .secondary_tab
                .selected_paths()
                .into_iter()
                .next()
                .or_else(|| self.ui.secondary_tab.location.as_dir().map(|p| p.to_path_buf()));
            if let Some(path) = target {
                self.deferred.push(DeferredAction::ShowProperties(path));
            }
            return;
        }
        if matches!(self.ui.tab().location, Location::ThisPc) {
            if let Some(i) = self.ui.selected_drive {
                if let Some(d) = self.ui.drives.get(i) {
                    self.deferred.push(DeferredAction::ShowProperties(d.root.clone()));
                    return;
                }
            }
            self.deferred.push(DeferredAction::OpenThisPcProperties);
            return;
        }
        let target = self
            .ui
            .tab()
            .selected_paths()
            .into_iter()
            .next()
            .or_else(|| self.ui.tab().location.as_dir().map(|p| p.to_path_buf()));
        if let Some(path) = target {
            self.deferred.push(DeferredAction::ShowProperties(path));
        }
    }

    fn open_entry(&mut self, entry: crate::fs_engine::FileEntry) {
        if entry.is_dir {
            if let (Location::ShellFolder { mut trail, .. }, Some(pidl_bytes)) =
                (self.ui.tab().location.clone(), entry.shell_pidl)
            {
                trail.push((entry.name.clone(), pidl_bytes.clone()));
                self.ui.navigate_active(Location::ShellFolder {
                    display_name: entry.name,
                    pidl_bytes,
                    trail,
                });
            } else {
                self.ui.navigate_active(Location::Directory(entry.path));
            }
        } else if let Some(pidl_bytes) = entry.shell_pidl {
            self.deferred.push(DeferredAction::OpenShellPidl(pidl_bytes));
        } else {
            self.deferred.push(DeferredAction::OpenPath(entry.path));
        }
    }

    fn trigger_open_selected(&mut self) {
        let Some(idx) = self
            .ui
            .tab()
            .focused_idx
            .or_else(|| self.ui.tab().selected.iter().copied().min())
        else {
            return;
        };
        if let Some(entry) = self.ui.tab().entries.get(idx).cloned() {
            self.open_entry(entry);
        }
    }

    fn move_selection(&mut self, delta: isize, shift: bool) {
        let count = self.ui.tab().entries.len();
        if count == 0 {
            return;
        }
        let cur = self
            .ui
            .tab()
            .focused_idx
            .or_else(|| self.ui.tab().selected.iter().copied().min())
            .unwrap_or(0) as isize;
        let next = (cur + delta).clamp(0, (count - 1) as isize) as usize;
        if shift {
            let anchor = self.ui.tab().anchor_idx.unwrap_or(cur.max(0) as usize);
            let (lo, hi) = (anchor.min(next), anchor.max(next));
            let tab = self.ui.tab_mut();
            tab.selected = (lo..=hi).collect();
            tab.focused_idx = Some(next);
            tab.anchor_idx = Some(anchor);
        } else {
            let tab = self.ui.tab_mut();
            tab.selected.clear();
            tab.selected.insert(next);
            tab.focused_idx = Some(next);
            tab.anchor_idx = Some(next);
        }
        self.ui.ensure_item_visible(next);
        self.ensure_scroll_timer();
    }

    fn handle_popover_action(&mut self, action: PopoverItemAction) {
        self.ui.dropdown = DropdownKind::None;
        match action {
            PopoverItemAction::NewFromTemplate(idx) => self.trigger_new_from_template(idx),
            PopoverItemAction::SortBy(col) => self.ui.apply_sort(col),
            PopoverItemAction::SortOrder(order) => {
                let col = self.ui.tab().sort_col;
                self.ui.tab_mut().sort_order = order;
                if self.ui.tab().group_by_date {
                    let s = self.ui.explorer_settings;
                    self.ui.tab_mut().refresh(s);
                } else {
                    sort_entries(&mut self.ui.tab_mut().entries, col, order);
                }
            }
            PopoverItemAction::ToggleGroupByDate => {
                let s = self.ui.explorer_settings;
                let tab = self.ui.tab_mut();
                tab.group_by_date = !tab.group_by_date;
                tab.scroll_y = 0.0;
                tab.target_scroll_y = 0.0;
                tab.refresh(s);
            }
            PopoverItemAction::SetView(v) => self.ui.set_view_mode(v),
            PopoverItemAction::ToggleDetailsPane => {
                self.ui.details_pane_open = !self.ui.details_pane_open;
            }
            PopoverItemAction::ToggleShowHidden => {
                self.ui.toggle_hidden();
            }
            PopoverItemAction::ToggleFileExtensions => {
                let next_hide = !self.ui.explorer_settings.hide_file_ext;
                self.ui.explorer_settings.hide_file_ext = next_hide;
                crate::dwm::write_explorer_hide_ext(next_hide);
                let s = self.ui.explorer_settings;
                self.ui.tab_mut().refresh(s);
            }
            PopoverItemAction::ToggleSuperHidden => {
                let next_show = !self.ui.explorer_settings.show_super_hidden;
                self.ui.explorer_settings.show_super_hidden = next_show;
                crate::dwm::write_explorer_show_super_hidden(next_show);
                let s = self.ui.explorer_settings;
                self.ui.tab_mut().refresh(s);
            }
            PopoverItemAction::SetFilter(f) => {
                let s = self.ui.explorer_settings;
                let tab = self.ui.tab_mut();
                tab.filter_mode = f;
                tab.scroll_y = 0.0;
                tab.target_scroll_y = 0.0;
                tab.refresh(s);
            }
            PopoverItemAction::SelectAll => {
                let count = self.ui.tab().entries.len();
                self.ui.tab_mut().selected = (0..count).collect();
            }
            PopoverItemAction::SelectNone => {
                self.ui.tab_mut().selected.clear();
                self.ui.tab_mut().focused_idx = None;
            }
            PopoverItemAction::InvertSelection => {
                let count = self.ui.tab().entries.len();
                let tab = self.ui.tab_mut();
                tab.selected = (0..count).filter(|i| !tab.selected.contains(i)).collect();
            }
            PopoverItemAction::MapNetworkDrive => {
                self.deferred.push(DeferredAction::MapNetworkDrive);
            }
            PopoverItemAction::DisconnectNetworkDrive => {
                self.deferred.push(DeferredAction::DisconnectNetworkDrive);
            }
            PopoverItemAction::Properties => self.trigger_properties(),
            PopoverItemAction::FolderOptions => {
                self.deferred.push(DeferredAction::OpenFolderOptions);
            }
            PopoverItemAction::QuitCompletely => {
                self.deferred.push(DeferredAction::QuitProcess);
            }
        }
    }

    fn handle_context_menu_result(&mut self, res: ContextMenuResult) {
        match res.action {
            ContextMenuAction::Cut => self.trigger_copy(true),
            ContextMenuAction::Copy => self.trigger_copy(false),
            ContextMenuAction::Paste => self.trigger_paste(),
            ContextMenuAction::Rename => self.ui.begin_rename(),
            ContextMenuAction::Share => {
                let paths = self.focused_pane_selected_paths();
                if !paths.is_empty() {
                    self.deferred.push(DeferredAction::SharePaths(paths));
                }
            }
            ContextMenuAction::Delete => self.trigger_delete(Self::key_down(VK_SHIFT.0)),
            ContextMenuAction::Open => match res.target {
                ContextMenuTarget::Item { path, is_dir, .. } => {
                    if is_dir {
                        if self.ui.dual_pane && self.ui.pane2_focused {
                            self.ui.navigate_secondary(Location::Directory(path));
                        } else {
                            self.ui.navigate_active(Location::Directory(path));
                        }
                    } else {
                        self.deferred.push(DeferredAction::OpenPath(path));
                    }
                }
                ContextMenuTarget::Drive { root, .. } => {
                    self.ui.navigate_active(Location::Directory(root));
                }
                ContextMenuTarget::ThisPc { .. } => {
                    self.ui.navigate_active(Location::ThisPc);
                }
                _ => {}
            },
            ContextMenuAction::RunAsAdmin => {
                if let ContextMenuTarget::Item { path, .. } = res.target {
                    self.deferred.push(DeferredAction::RunAsAdmin(path));
                }
            }
            ContextMenuAction::OpenFileLocation => {
                if let ContextMenuTarget::Item { path, .. } = res.target {
                    let is_lnk = path
                        .extension()
                        .and_then(|e| e.to_str())
                        .map(|e| e.eq_ignore_ascii_case("lnk"))
                        .unwrap_or(false);
                    let target = if is_lnk {
                        resolve_shortcut_target(&path)
                            .filter(|t| t.exists() || t.parent().map(|p| p.is_dir()).unwrap_or(false))
                            .unwrap_or(path)
                    } else {
                        path
                    };
                    if let Some(parent) = target.parent().filter(|p| p.is_dir()) {
                        self.ui.pane2_focused = false;
                        self.ui.navigate_active(Location::Directory(parent.to_path_buf()));
                        let pos = self
                            .ui
                            .tab()
                            .entries
                            .iter()
                            .position(|e| e.path == target)
                            .or_else(|| {
                                let tgt_low = target.to_string_lossy().to_lowercase();
                                self.ui
                                    .tab()
                                    .entries
                                    .iter()
                                    .position(|e| e.path.to_string_lossy().to_lowercase() == tgt_low)
                            });
                        if let Some(idx) = pos {
                            self.ui.tab_mut().selected.clear();
                            self.ui.tab_mut().selected.insert(idx);
                            self.ui.tab_mut().focused_idx = Some(idx);
                            self.ui.ensure_item_visible(idx);
                        }
                    }
                }
            }
            ContextMenuAction::OpenWith => {
                if let ContextMenuTarget::Item { path, .. } = res.target {
                    self.deferred.push(DeferredAction::OpenWith(path));
                }
            }
            ContextMenuAction::OpenInNewTab => match res.target {
                ContextMenuTarget::Item {
                    path, is_dir: true, ..
                } => self.ui.new_tab(Location::Directory(path)),
                ContextMenuTarget::Drive { root, .. } => {
                    self.ui.new_tab(Location::Directory(root))
                }
                ContextMenuTarget::ThisPc { .. } => self.ui.new_tab(Location::ThisPc),
                _ => {}
            },
            ContextMenuAction::OpenInNewWindow => match res.target {
                ContextMenuTarget::Item { path, .. } => {
                    self.deferred.push(DeferredAction::OpenInNewWindow(path));
                }
                ContextMenuTarget::Drive { root, .. } => {
                    self.deferred.push(DeferredAction::OpenInNewWindow(root));
                }
                ContextMenuTarget::ThisPc { .. } => {
                    self.deferred.push(DeferredAction::OpenInNewWindow(PathBuf::from(
                        "shell:::{20D04FE0-3AEA-1069-A2D8-08002B30309D}",
                    )));
                }
                _ => {}
            },
            ContextMenuAction::ToggleFavorite => {
                if let ContextMenuTarget::Item { path, .. } = res.target {
                    self.ui.toggle_favorite(&path);
                }
            }
            ContextMenuAction::ToggleTag(tag_id) => {
                if let ContextMenuTarget::Item { path, .. } = res.target {
                    let selected_paths: Vec<PathBuf> = self
                        .ui
                        .tab()
                        .selected
                        .iter()
                        .filter_map(|&i| self.ui.tab().entries.get(i).map(|e| e.path.clone()))
                        .collect();
                    if selected_paths.len() > 1 && selected_paths.contains(&path) {
                        for p in selected_paths {
                            self.ui.tag_store.toggle_tag(&p, tag_id);
                        }
                    } else {
                        self.ui.tag_store.toggle_tag(&path, tag_id);
                    }
                    if matches!(self.ui.tab().location, Location::Tag(_)) {
                        self.ui.refresh_active_tab();
                    }
                }
            }
            ContextMenuAction::AddTagWithColor(color) => {
                self.ui.tag_store.add_tag_with_color(color);
            }
            ContextMenuAction::RenameTag(tag_id) => {
                self.ui.begin_tag_rename(tag_id);
            }
            ContextMenuAction::SetTagColor(tag_id, color) => {
                self.ui.tag_store.set_tag_color(tag_id, color);
                if matches!(self.ui.tab().location, Location::Tag(id) if id == tag_id) {
                    self.ui.refresh_active_tab();
                }
            }
            ContextMenuAction::RemoveTag(tag_id) => {
                self.ui.tag_store.remove_tag(tag_id);
                if matches!(self.ui.tab().location, Location::Tag(id) if id == tag_id) {
                    self.ui.navigate_active(Location::Home);
                }
            }
            ContextMenuAction::ResetDefaultTags => {
                self.ui.tag_store.reset_defaults();
            }
            ContextMenuAction::OpenInTerminal => match res.target {
                ContextMenuTarget::Item { path, is_dir, .. } => {
                    let dir = if is_dir {
                        path
                    } else {
                        path.parent().map(|p| p.to_path_buf()).unwrap_or(path)
                    };
                    self.deferred.push(DeferredAction::OpenInTerminal(dir));
                }
                ContextMenuTarget::Drive { root, .. } => {
                    self.deferred.push(DeferredAction::OpenInTerminal(root));
                }
                ContextMenuTarget::EmptySpace { dir, .. } => {
                    self.deferred.push(DeferredAction::OpenInTerminal(dir));
                }
                ContextMenuTarget::Tag { .. }
                | ContextMenuTarget::AddTag { .. }
                | ContextMenuTarget::ThisPc { .. }
                | ContextMenuTarget::RecycleBinEmpty => {}
            },
            ContextMenuAction::OpenInVsCode => match res.target {
                ContextMenuTarget::Item { path, .. } => {
                    self.deferred.push(DeferredAction::OpenInVsCode(path));
                }
                ContextMenuTarget::Drive { root, .. } => {
                    self.deferred.push(DeferredAction::OpenInVsCode(root));
                }
                ContextMenuTarget::EmptySpace { dir, .. } => {
                    self.deferred.push(DeferredAction::OpenInVsCode(dir));
                }
                ContextMenuTarget::Tag { .. }
                | ContextMenuTarget::AddTag { .. }
                | ContextMenuTarget::ThisPc { .. }
                | ContextMenuTarget::RecycleBinEmpty => {}
            },
            ContextMenuAction::ExtractHere => {
                if let ContextMenuTarget::Item { path, .. } = res.target {
                    self.deferred.push(DeferredAction::ExtractArchive {
                        path,
                        into_subfolder: false,
                    });
                }
            }
            ContextMenuAction::ExtractToFolder => {
                if let ContextMenuTarget::Item { path, .. } = res.target {
                    self.deferred.push(DeferredAction::ExtractArchive {
                        path,
                        into_subfolder: true,
                    });
                }
            }
            ContextMenuAction::CompressToZip => {
                if let ContextMenuTarget::Item { path, .. } = res.target {
                    self.deferred.push(DeferredAction::CompressToZip(path));
                }
            }
            ContextMenuAction::FormatDrive => {
                if let ContextMenuTarget::Drive { letter, .. } = res.target {
                    self.deferred.push(DeferredAction::FormatDrive(letter));
                }
            }
            ContextMenuAction::EjectDrive => {
                if let ContextMenuTarget::Drive { letter, .. } = res.target {
                    self.deferred.push(DeferredAction::EjectDrive(letter));
                }
            }
            ContextMenuAction::ManageComputer => {
                self.deferred.push(DeferredAction::OpenComputerManagement);
            }
            ContextMenuAction::ToggleThisPcExpand => {
                self.ui.this_pc_expanded = !self.ui.this_pc_expanded;
            }
            ContextMenuAction::MapNetworkDrive => {
                self.deferred.push(DeferredAction::MapNetworkDrive);
            }
            ContextMenuAction::DisconnectNetworkDrive => {
                self.deferred.push(DeferredAction::DisconnectNetworkDrive);
            }
            ContextMenuAction::AddNetworkLocation => {
                self.deferred.push(DeferredAction::AddNetworkLocation);
            }
            ContextMenuAction::EmptyRecycleBin => {
                self.deferred.push(DeferredAction::EmptyRecycleBin);
            }
            ContextMenuAction::TogglePinQuickAccess => {
                if let ContextMenuTarget::Item {
                    path, is_dir: true, ..
                } = res.target
                {
                    self.ui.toggle_pin_quick_access(&path);
                }
            }
            ContextMenuAction::CopyAsPath => match res.target {
                ContextMenuTarget::Item { path, .. } => {
                    set_clipboard_text(self.hwnd, &format!("\"{}\"", path.to_string_lossy()));
                }
                ContextMenuTarget::Drive { root, .. } => {
                    set_clipboard_text(self.hwnd, &format!("\"{}\"", root.to_string_lossy()));
                }
                ContextMenuTarget::EmptySpace { .. } => self.trigger_copy_as_path(),
                ContextMenuTarget::Tag { .. }
                | ContextMenuTarget::AddTag { .. }
                | ContextMenuTarget::ThisPc { .. }
                | ContextMenuTarget::RecycleBinEmpty => {}
            },
            ContextMenuAction::NewFolder => self.trigger_new_folder(),
            ContextMenuAction::NewTextFile => self.trigger_new_text_file(),
            ContextMenuAction::NewFromTemplate(idx) => self.trigger_new_from_template(idx),
            ContextMenuAction::Refresh => {
                self.surface.clear_icon_cache();
                self.ui.refresh_all();
                self.ui.refresh_active_tab();
                self.maybe_scan_network();
            }
            ContextMenuAction::Properties => {
                if matches!(res.target, ContextMenuTarget::ThisPc { .. }) {
                    self.deferred.push(DeferredAction::OpenThisPcProperties);
                } else {
                    let p = match res.target {
                        ContextMenuTarget::Item { path, .. } => Some(path),
                        ContextMenuTarget::Drive { root, .. } => Some(root),
                        ContextMenuTarget::EmptySpace { dir, .. } => Some(dir),
                        ContextMenuTarget::Tag { .. }
                        | ContextMenuTarget::AddTag { .. }
                        | ContextMenuTarget::ThisPc { .. }
                        | ContextMenuTarget::RecycleBinEmpty => None,
                    };
                    if let Some(path) = p {
                        self.deferred.push(DeferredAction::ShowProperties(path));
                    }
                }
            }
            ContextMenuAction::ShowMoreOptions => {
                let p = match res.target {
                    ContextMenuTarget::Item { path, .. } => Some(path),
                    ContextMenuTarget::Drive { root, .. } => Some(root),
                    ContextMenuTarget::EmptySpace { dir, .. } => Some(dir),
                    ContextMenuTarget::ThisPc { .. } => {
                        Some(PathBuf::from("::{20D04FE0-3AEA-1069-A2D8-08002B30309D}"))
                    }
                    ContextMenuTarget::Tag { .. }
                    | ContextMenuTarget::AddTag { .. }
                    | ContextMenuTarget::RecycleBinEmpty => None,
                };
                if let Some(path) = p {
                    self.deferred.push(DeferredAction::ShowNativeMenu {
                        path,
                        screen_x: res.screen_x,
                        screen_y: res.screen_y,
                    });
                }
            }
        }
        self.render();
    }

    fn handle_mouse_move(&mut self, x_px: f32, y_px: f32) {
        if !self.tracking_mouse {
            let mut tme = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: self.hwnd,
                dwHoverTime: 0,
            };
            unsafe {
                let _ = TrackMouseEvent(&mut tme);
            }
            self.tracking_mouse = true;
        }

        let x = self.to_dip(x_px);
        let y = self.to_dip(y_px);

        if self.ui.tab_pan_active {
            let dx = x - self.ui.tab_pan_start_x;
            if dx.abs() > 6.0 {
                self.ui.tab_pan_moved = true;
            }
            if self.ui.tab_pan_moved {
                let step_px = (self.ui.layout.tab_step_w * 0.65).max(48.0);
                let delta_tabs = (-dx / step_px).round() as isize;
                let next_first = (self.ui.tab_pan_start_first as isize + delta_tabs)
                    .clamp(0, self.ui.layout.tab_max_first as isize)
                    as usize;
                if next_first != self.ui.tab_first_visible {
                    self.ui.tab_first_visible = next_first;
                    self.render();
                }
            }
            return;
        }

        if let Some(drag_idx) = self.ui.tab_drag_index {
            self.ui.tab_drag_offset_x = x - self.ui.tab_drag_start_x;
            if let Some((cur_rect, _)) = self.ui.layout.tabs.get(drag_idx) {
                let center_x = cur_rect.x + cur_rect.w * 0.5;
                if drag_idx > 0 {
                    if let Some((prev_r, _)) = self.ui.layout.tabs.get(drag_idx - 1) {
                        if center_x < prev_r.x + prev_r.w * 0.5 {
                            self.ui.tabs.swap(drag_idx, drag_idx - 1);
                            self.ui.tab_drag_index = Some(drag_idx - 1);
                            self.ui.active_tab = drag_idx - 1;
                            self.ui.tab_drag_start_x = x;
                            self.ui.tab_drag_offset_x = 0.0;
                        }
                    }
                }
                if let Some(di) = self.ui.tab_drag_index {
                    if di + 1 < self.ui.tabs.len() {
                        if let Some((next_r, _)) = self.ui.layout.tabs.get(di + 1) {
                            if center_x > next_r.x + next_r.w * 0.5 {
                                self.ui.tabs.swap(di, di + 1);
                                self.ui.tab_drag_index = Some(di + 1);
                                self.ui.active_tab = di + 1;
                                self.ui.tab_drag_start_x = x;
                                self.ui.tab_drag_offset_x = 0.0;
                            }
                        }
                    }
                }
            }
            self.render();
            return;
        }

        if self.ui.resizing_sidebar {
            self.ui.sidebar_width = x.clamp(150.0, (self.ui.layout.width * 0.45).max(220.0));
            self.render();
            return;
        }
        if self.ui.resizing_dual_split {
            let total_w = (self.ui.layout.content_card.w + self.ui.layout.pane2_rect.w).max(200.0);
            let rel = (x - self.ui.layout.content_card.x) / total_w;
            self.ui.dual_split_ratio = rel.clamp(0.28, 0.72);
            self.render();
            return;
        }

        if let Some((col_idx, start_x, orig_w)) = self.ui.resizing_col {
            self.ui.col_widths[col_idx] = (orig_w + (x - start_x)).max(72.0);
            self.render();
            return;
        }

        if let Some((start_y, orig_scroll)) = self.ui.dragging_scrollbar {
            let track_h = (self.ui.layout.scrollbar_track.h - self.ui.layout.scrollbar_thumb.h).max(1.0);
            let ratio = self.ui.layout.max_scroll / track_h;
            let new_scroll = (orig_scroll + (y - start_y) * ratio).clamp(0.0, self.ui.layout.max_scroll);
            self.ui.tab_mut().scroll_y = new_scroll;
            self.ui.tab_mut().target_scroll_y = new_scroll;
            self.render();
            return;
        }

        if self.ui.marquee_start.is_some() {
            self.ui.marquee_current = Some((x, y));
            self.ui.select_by_marquee();
            self.render();
            return;
        }

        if let Some((sx, sy, paths)) = self.pending_drag.clone() {
            if (x - sx).hypot(y - sy) > 6.0 {
                self.pending_drag = None;
                unsafe {
                    let _ = ReleaseCapture();
                }
                self.deferred.push(DeferredAction::StartDrag(paths));
                return;
            }
        }

        let target = self.ui.hit_test(x, y);
        unsafe {
            let cursor = match target {
                HitTarget::SidebarSplitter | HitTarget::ColResize(_) => IDC_SIZEWE,
                _ => IDC_ARROW,
            };
            if let Ok(h) = LoadCursorW(None, cursor) {
                let _ = SetCursor(Some(h));
            }
        }

        if target != self.ui.hover {
            self.ui.hover = target;
            self.render();
        }
    }

    fn handle_left_down(&mut self, x_px: f32, y_px: f32) {
        unsafe {
            let _ = SetFocus(Some(self.hwnd));
        }
        let x = self.to_dip(x_px);
        let y = self.to_dip(y_px);
        let target = self.ui.hit_test(x, y);
        self.ui.pressed = Some(target.clone());

        if self.ui.dropdown != DropdownKind::None && !matches!(target, HitTarget::PopoverItem(_)) {
            self.ui.dropdown = DropdownKind::None;
        }

        match target {
            HitTarget::AddressBarEmpty | HitTarget::SearchBox | HitTarget::SearchClear => {}
            _ => {
                if self.ui.focused_input == FocusedInput::RenameBox {
                    self.commit_rename();
                } else if self.ui.focused_input == FocusedInput::TagRenameBox {
                    self.commit_tag_rename();
                } else if self.ui.focused_input != FocusedInput::None {
                    self.ui.focused_input = FocusedInput::None;
                }
            }
        }

        match target {
            HitTarget::MinimizeBtn | HitTarget::MaximizeBtn | HitTarget::CloseBtn => {}
            HitTarget::TabClose(i) => {
                let loc = self.ui.tabs.get(i).map(|t| t.location.clone());
                if !self.ui.close_tab(i) {
                    self.deferred.push(DeferredAction::CloseWindow);
                } else if let Some(l) = loc {
                    self.closed_tabs.push(l);
                }
            }
            HitTarget::Tab(i) => {
                self.ui.pane2_focused = false;
                if self.ui.layout.tab_max_first > 0 {
                    self.ui.tab_pan_active = true;
                    self.ui.tab_pan_start_x = x;
                    self.ui.tab_pan_start_first = self.ui.tab_first_visible;
                    self.ui.tab_pan_moved = false;
                    self.ui.tab_pan_click_idx = Some(i);
                    unsafe {
                        SetCapture(self.hwnd);
                    }
                } else {
                    self.ui.switch_tab(i);
                    self.ui.tab_drag_index = Some(i);
                    self.ui.tab_drag_start_x = x;
                    self.ui.tab_drag_offset_x = 0.0;
                    unsafe {
                        SetCapture(self.hwnd);
                    }
                }
            }
            HitTarget::NewTabBtn => {
                self.ui.new_tab(Location::Home);
            }
            HitTarget::NavBack => {
                self.ui.go_back_active();
                self.ui.search_input = TextInputState::new("");
                self.maybe_scan_network();
            }
            HitTarget::NavForward => {
                self.ui.go_forward_active();
                self.ui.search_input = TextInputState::new("");
                self.maybe_scan_network();
            }
            HitTarget::NavUp => {
                if let Some(parent) = self.ui.tab().location.parent() {
                    self.ui.navigate_active(parent);
                    self.maybe_scan_network();
                }
            }
            HitTarget::NavRefresh => {
                self.surface.clear_icon_cache();
                self.ui.refresh_all();
                self.maybe_scan_network();
            }
            HitTarget::BreadcrumbSegment(i) => {
                if let Some((_, _, loc)) = self.ui.layout.breadcrumbs.get(i).cloned() {
                    self.ui.navigate_active(loc);
                    self.maybe_scan_network();
                }
            }
            HitTarget::AddressBarEmpty => {
                self.ui.begin_address_edit();
            }
            HitTarget::SearchClear => {
                self.ui.search_input = TextInputState::new("");
                self.ui.apply_search();
                self.ui.focused_input = FocusedInput::SearchBox;
            }
            HitTarget::SearchBox => {
                self.ui.focused_input = FocusedInput::SearchBox;
                self.ui.search_input.caret_visible = true;
            }
            HitTarget::DualPaneToggle => {
                self.ui.toggle_dual_pane();
            }
            HitTarget::DetailsPaneToggle => {
                self.ui.details_pane_open = !self.ui.details_pane_open;
            }
            HitTarget::DualSplitter => {
                self.ui.resizing_dual_split = true;
                unsafe {
                    SetCapture(self.hwnd);
                }
            }
            HitTarget::Pane2Up => {
                self.ui.pane2_focused = true;
                if let Some(parent) = self.ui.secondary_tab.location.parent() {
                    self.ui.navigate_secondary(parent);
                }
            }
            HitTarget::Pane2Item(idx) => {
                self.ui.pane2_focused = true;
                let ctrl = Self::key_down(VK_CONTROL.0);
                if ctrl {
                    if self.ui.secondary_tab.selected.contains(&idx) {
                        self.ui.secondary_tab.selected.remove(&idx);
                    } else {
                        self.ui.secondary_tab.selected.insert(idx);
                    }
                } else if !self.ui.secondary_tab.selected.contains(&idx) {
                    self.ui.secondary_tab.selected.clear();
                    self.ui.secondary_tab.selected.insert(idx);
                }
                self.ui.secondary_tab.focused_idx = Some(idx);
                let paths = self.ui.secondary_tab.selected_paths();
                if !paths.is_empty() {
                    self.pending_drag = Some((x, y, paths));
                    unsafe {
                        SetCapture(self.hwnd);
                    }
                }
            }
            HitTarget::Pane2Area => {
                self.ui.pane2_focused = true;
                self.ui.secondary_tab.selected.clear();
                self.ui.secondary_tab.focused_idx = None;
            }
            HitTarget::DetailsComputeHash => {
                let file_to_hash = self
                    .ui
                    .tab()
                    .selected
                    .iter()
                    .next()
                    .and_then(|&idx| self.ui.tab().entries.get(idx))
                    .filter(|e| !e.is_dir)
                    .map(|e| e.path.clone());
                if let Some(p) = file_to_hash {
                    self.ui.hashing_path = Some(p.clone());
                    self.deferred.push(DeferredAction::ComputeHashes(p));
                }
            }
            HitTarget::DetailsCopyHash(i) => {
                if let Some((_, val, lbl)) = self.ui.layout.details_hash_rows.get(i).cloned() {
                    set_clipboard_text(self.hwnd, &val);
                    self.ui.copied_hash_label = Some((lbl, std::time::Instant::now()));
                }
            }
            HitTarget::QuickLookClose | HitTarget::QuickLookBackdrop => {
                self.ui.quick_look = None;
            }
            HitTarget::UpdateDialogLater | HitTarget::UpdateDialogBackdrop => {
                self.ui.update_dialog_version = None;
            }
            HitTarget::UpdateDialogInstall => {
                self.ui.update_dialog_version = None;
                if let Some((_ver, dir)) = self.pending_update.clone() {
                    self.deferred
                        .push(DeferredAction::ApplyStagedUpdate { staged_dir: dir });
                }
            }
            HitTarget::RestoreDialogCancel | HitTarget::RestoreDialogBackdrop => {
                self.ui.restore_dialog_open = false;
            }
            HitTarget::RestoreDialogConfirm => {
                self.ui.restore_dialog_open = false;
                self.deferred.push(DeferredAction::RestoreDefaultExplorer);
            }
            HitTarget::Toolbar(action) => match action {
                ToolbarAction::New => self.ui.dropdown = DropdownKind::NewMenu,
                ToolbarAction::Cut => self.trigger_copy(true),
                ToolbarAction::Copy => self.trigger_copy(false),
                ToolbarAction::Paste => self.trigger_paste(),
                ToolbarAction::Rename => self.ui.begin_rename(),
                ToolbarAction::Share => {
                    let paths = self.focused_pane_selected_paths();
                    if !paths.is_empty() {
                        self.deferred.push(DeferredAction::SharePaths(paths));
                    }
                }
                ToolbarAction::Delete => self.trigger_delete(Self::key_down(VK_SHIFT.0)),
                ToolbarAction::Sort => self.ui.dropdown = DropdownKind::SortMenu,
                ToolbarAction::View => self.ui.dropdown = DropdownKind::ViewMenu,
                ToolbarAction::Filter => self.ui.dropdown = DropdownKind::FilterMenu,
                ToolbarAction::EmptyRecycleBin => {
                    if !self.ui.tab().entries.is_empty() {
                        self.deferred.push(DeferredAction::EmptyRecycleBin);
                    }
                }
                ToolbarAction::RestoreRecycleBin => {
                    let tab = self.ui.tab();
                    let pidls: Vec<Vec<u8>> = if !tab.selected.is_empty() {
                        tab.selected
                            .iter()
                            .filter_map(|&i| tab.entries.get(i).and_then(|e| e.shell_pidl.clone()))
                            .collect()
                    } else {
                        tab.entries
                            .iter()
                            .filter_map(|e| e.shell_pidl.clone())
                            .collect()
                    };
                    if !pidls.is_empty() {
                        self.deferred
                            .push(DeferredAction::RestoreRecycleBinItems(pidls));
                    }
                }
                ToolbarAction::More => self.ui.dropdown = DropdownKind::MoreMenu,
            },
            HitTarget::PopoverItem(i) => {
                if let Some(act) = self.ui.layout.popover_items.get(i).map(|r| r.action.clone()) {
                    self.handle_popover_action(act);
                }
            }
            HitTarget::SidebarSplitter => {
                self.ui.resizing_sidebar = true;
                unsafe {
                    SetCapture(self.hwnd);
                }
            }
            HitTarget::SidebarThisPcChevron => {
                self.ui.this_pc_expanded = !self.ui.this_pc_expanded;
            }
            HitTarget::SidebarChevron(path) => {
                self.ui.toggle_sidebar_dir(&path);
            }
            HitTarget::Sidebar(key) => {
                self.ui.pane2_focused = false;
                match key {
                SidebarKey::Home => self.ui.navigate_active(Location::Home),
                SidebarKey::Gallery => self.ui.navigate_active(Location::Gallery),
                SidebarKey::QuickAccessItem(i) => {
                    if let Some(item) = self.ui.quick_access.get(i) {
                        self.ui.navigate_active(Location::Directory(item.path.clone()));
                    }
                }
                SidebarKey::OneDrive => {
                    if let Some(p) = self.ui.onedrive_path.clone() {
                        self.ui.navigate_active(Location::Directory(p));
                    }
                }
                SidebarKey::CloudProvider(i) => {
                    if let Some(cp) = self.ui.cloud_providers.get(i).cloned() {
                        self.ui.navigate_active(Location::Directory(cp.path));
                    }
                }
                SidebarKey::ThisPc => {
                    if matches!(self.ui.tab().location, Location::ThisPc) {
                        self.ui.this_pc_expanded = !self.ui.this_pc_expanded;
                    } else {
                        self.ui.navigate_active(Location::ThisPc);
                        self.ui.this_pc_expanded = true;
                    }
                }
                SidebarKey::Drive(i) => {
                    if let Some(d) = self.ui.drives.get(i) {
                        self.ui.navigate_active(Location::Directory(d.root.clone()));
                    }
                }
                SidebarKey::TreeFolder { path, .. } => {
                    self.ui.navigate_active(Location::Directory(path));
                }
                SidebarKey::PortableDevice(i) => {
                    if let Some(pd) = self.ui.portable_devices.get(i).cloned() {
                        let pidl = pd.pidl_bytes.clone();
                        self.ui.navigate_active(Location::ShellFolder {
                            display_name: pd.name.clone(),
                            pidl_bytes: pidl.clone(),
                            trail: vec![(pd.name, pidl)],
                        });
                    }
                }
                SidebarKey::Network => {
                    self.ui.navigate_active(Location::Network);
                    self.spawn_network_discovery();
                }
                SidebarKey::TagDot(tag_id) => {
                    self.ui.navigate_active(Location::Tag(tag_id));
                    self.ui.refresh_active_tab();
                }
                SidebarKey::TagAdd => {
                    let colors = self.ui.tag_store.available_colors();
                    if !colors.is_empty() {
                        let mut pt = POINT {
                            x: x_px.round() as i32,
                            y: y_px.round() as i32,
                        };
                        unsafe {
                            let _ = ClientToScreen(self.hwnd, &mut pt);
                        }
                        self.deferred.push(DeferredAction::ShowAcrylicMenu {
                            target: ContextMenuTarget::AddTag { colors },
                            screen_x: pt.x,
                            screen_y: pt.y,
                        });
                    }
                }
            }
            }
            HitTarget::ColResize(idx) => {
                self.ui.resizing_col = Some((idx, x, self.ui.col_widths[idx]));
                unsafe {
                    SetCapture(self.hwnd);
                }
            }
            HitTarget::ColHeader(col) => {
                self.ui.apply_sort(col);
            }
            HitTarget::ScrollbarThumb => {
                self.ui.dragging_scrollbar = Some((y, self.ui.tab().scroll_y));
                unsafe {
                    SetCapture(self.hwnd);
                }
            }
            HitTarget::ScrollbarTrack => {
                let ratio = ((y - self.ui.layout.scrollbar_track.y)
                    / self.ui.layout.scrollbar_track.h.max(1.0))
                .clamp(0.0, 1.0);
                self.ui.tab_mut().target_scroll_y = ratio * self.ui.layout.max_scroll;
                self.ensure_scroll_timer();
            }
            HitTarget::HomeQuickCard(i) => {
                if let Some(item) = self.ui.quick_access.get(i) {
                    self.ui.navigate_active(Location::Directory(item.path.clone()));
                }
            }
            HitTarget::HomeFavoriteRow(i) => {
                if let Some(path) = self.ui.favorites.get(i).cloned() {
                    if path.is_dir() {
                        self.ui.navigate_active(Location::Directory(path));
                    } else {
                        self.deferred.push(DeferredAction::OpenPath(path));
                    }
                }
            }
            HitTarget::HomeSharedRow(idx) => {
                if let Some(item) = self.ui.network_items.get(idx).cloned() {
                    let p = PathBuf::from(&item.parsing_path);
                    if p.is_dir() {
                        self.ui.navigate_active(Location::Directory(p));
                    } else {
                        self.deferred.push(DeferredAction::OpenPath(p));
                    }
                }
            }
            HitTarget::DriveCard(i) => {
                self.ui.selected_drive = Some(i);
                self.ui.selected_portable = None;
            }
            HitTarget::PortableDeviceCard(i) => {
                self.ui.selected_portable = Some(i);
                self.ui.selected_drive = None;
            }
            HitTarget::SearchOptSubfolders => {
                let s = self.ui.explorer_settings;
                let tab = self.ui.tab_mut();
                tab.search_opts.include_subfolders = !tab.search_opts.include_subfolders;
                tab.refresh(s);
            }
            HitTarget::SearchOptSystem => {
                let s = self.ui.explorer_settings;
                let tab = self.ui.tab_mut();
                tab.search_opts.include_system = !tab.search_opts.include_system;
                tab.refresh(s);
            }
            HitTarget::SearchOptKind => {
                let s = self.ui.explorer_settings;
                let tab = self.ui.tab_mut();
                tab.search_opts.kind = tab.search_opts.kind.next();
                tab.refresh(s);
            }
            HitTarget::SearchOptSize => {
                let s = self.ui.explorer_settings;
                let tab = self.ui.tab_mut();
                tab.search_opts.min_size = tab.search_opts.min_size.next();
                tab.refresh(s);
            }
            HitTarget::SearchOptDate => {
                let s = self.ui.explorer_settings;
                let tab = self.ui.tab_mut();
                tab.search_opts.date = tab.search_opts.date.next();
                tab.refresh(s);
            }
            HitTarget::NetworkCard(i) => {
                if let Some(item) = self.ui.network_items.get(i).cloned() {
                    match item.category {
                        NetworkCategory::Computer => {
                            let host = item
                                .parsing_path
                                .trim_start_matches('\\')
                                .split('\\')
                                .next()
                                .filter(|s| !s.is_empty())
                                .unwrap_or(&item.name)
                                .to_string();
                            self.ui.navigate_active(Location::NetworkHost(host));
                        }
                        NetworkCategory::NetworkLocation => {
                            let p = PathBuf::from(&item.parsing_path);
                            if p.is_dir() {
                                self.ui.navigate_active(Location::Directory(p));
                            } else {
                                self.deferred.push(DeferredAction::OpenPath(p));
                            }
                        }
                        NetworkCategory::MediaDevice | NetworkCategory::NetworkInfrastructure => {
                            self.deferred
                                .push(DeferredAction::OpenPath(PathBuf::from(&item.parsing_path)));
                        }
                    }
                }
            }
            HitTarget::NetworkBannerAction => {
                self.deferred
                    .push(DeferredAction::OpenAdvancedSharingSettings);
            }
            HitTarget::NetworkBannerDismiss => {
                self.ui.network_banner_dismissed = true;
            }
            HitTarget::NetworkMapDrive => {
                self.deferred.push(DeferredAction::MapNetworkDrive);
            }
            HitTarget::NetworkDisconnectDrive => {
                self.deferred.push(DeferredAction::DisconnectNetworkDrive);
            }
            HitTarget::NetworkAddLocation => {
                self.deferred.push(DeferredAction::AddNetworkLocation);
            }
            HitTarget::NetworkConnectUnc => {
                self.ui.focused_input = FocusedInput::AddressBar;
                self.ui.address_input = TextInputState::new("\\\\");
                self.ui.address_input.caret_visible = true;
            }
            HitTarget::NetworkSharingCenter => {
                self.deferred.push(DeferredAction::OpenNetworkSharingCenter);
            }
            HitTarget::FileItem(i) => {
                self.ui.pane2_focused = false;
                let ctrl = Self::key_down(VK_CONTROL.0);
                let shift = Self::key_down(VK_SHIFT.0);
                if shift {
                    if let Some(anchor) = self.ui.tab().anchor_idx {
                        let (lo, hi) = (anchor.min(i), anchor.max(i));
                        if !ctrl {
                            self.ui.tab_mut().selected.clear();
                        }
                        for idx in lo..=hi {
                            self.ui.tab_mut().selected.insert(idx);
                        }
                    } else {
                        self.ui.tab_mut().selected.clear();
                        self.ui.tab_mut().selected.insert(i);
                        self.ui.tab_mut().anchor_idx = Some(i);
                    }
                    self.ui.tab_mut().focused_idx = Some(i);
                } else if ctrl {
                    let tab = self.ui.tab_mut();
                    if tab.selected.contains(&i) {
                        tab.selected.remove(&i);
                    } else {
                        tab.selected.insert(i);
                    }
                    tab.focused_idx = Some(i);
                    tab.anchor_idx = Some(i);
                } else {
                    if !self.ui.tab().selected.contains(&i) {
                        let tab = self.ui.tab_mut();
                        tab.selected.clear();
                        tab.selected.insert(i);
                    }
                    self.ui.tab_mut().focused_idx = Some(i);
                    self.ui.tab_mut().anchor_idx = Some(i);
                }

                let paths = self.ui.tab().selected_paths();
                if !paths.is_empty() {
                    self.pending_drag = Some((x, y, paths));
                    unsafe {
                        SetCapture(self.hwnd);
                    }
                }
            }
            HitTarget::ContentEmpty => {
                self.ui.pane2_focused = false;
                self.ui.selected_drive = None;
                self.ui.selected_portable = None;
                if matches!(
                    self.ui.tab().location,
                    Location::Directory(_)
                        | Location::ShellFolder { .. }
                        | Location::Gallery
                        | Location::Tag(_)
                        | Location::NetworkHost(_)
                ) {
                    self.ui.tab_mut().selected.clear();
                    self.ui.tab_mut().focused_idx = None;
                    self.ui.marquee_start = Some((x, y));
                    self.ui.marquee_current = Some((x, y));
                    unsafe {
                        SetCapture(self.hwnd);
                    }
                }
            }
            HitTarget::StatusDetailsBtn => self.ui.set_view_mode(ViewMode::Details),
            HitTarget::StatusGridBtn => self.ui.set_view_mode(ViewMode::LargeIcons),
            HitTarget::StatusUpdateBtn => {
                if let Some((ver, _dir)) = self.pending_update.clone() {
                    self.update_prompted = true;
                    self.ui.update_dialog_version = Some(ver);
                } else if !self.ui.update_checking {
                    self.ui.update_checking = true;
                    self.ui.update_status_msg =
                        Some(crate::i18n::t("Checking for updates...").to_string());
                    spawn_update_check(self.hwnd, true);
                }
            }
            HitTarget::StatusRestoreBtn => {
                self.ui.restore_dialog_open = true;
            }
            HitTarget::None | HitTarget::TitleBarDragArea => {}
        }

        self.render();
    }

    fn handle_left_up(&mut self, x_px: f32, y_px: f32) {
        let x = self.to_dip(x_px);
        let y = self.to_dip(y_px);
        let target = self.ui.hit_test(x, y);
        let pressed = self.ui.pressed.take();

        self.pending_drag = None;
        if self.ui.tab_pan_active {
            let moved = self.ui.tab_pan_moved;
            let click_idx = self.ui.tab_pan_click_idx.take();
            self.ui.tab_pan_active = false;
            self.ui.tab_pan_moved = false;
            if !moved {
                if let Some(i) = click_idx {
                    self.ui.switch_tab(i);
                }
            }
        }
        self.ui.tab_drag_index = None;
        self.ui.tab_drag_offset_x = 0.0;
        self.ui.resizing_sidebar = false;
        self.ui.resizing_dual_split = false;
        self.ui.resizing_col = None;
        self.ui.dragging_scrollbar = None;
        self.ui.marquee_start = None;
        self.ui.marquee_current = None;

        unsafe {
            let _ = ReleaseCapture();
        }

        if let Some(p) = pressed {
            if p == target {
                match target {
                    HitTarget::MinimizeBtn => self.deferred.push(DeferredAction::MinimizeWindow),
                    HitTarget::MaximizeBtn => self.deferred.push(DeferredAction::ToggleMaximize),
                    HitTarget::CloseBtn => self.deferred.push(DeferredAction::CloseWindow),
                    _ => {}
                }
            }
        }
        self.render();
    }

    fn handle_double_click(&mut self, x_px: f32, y_px: f32) {
        let x = self.to_dip(x_px);
        let y = self.to_dip(y_px);
        match self.ui.hit_test(x, y) {
            HitTarget::FileItem(i) => {
                if let Some(entry) = self.ui.tab().entries.get(i).cloned() {
                    self.open_entry(entry);
                    self.render();
                }
            }
            HitTarget::Pane2Item(i) => {
                if let Some(entry) = self.ui.secondary_tab.entries.get(i).cloned() {
                    if entry.is_dir {
                        self.ui.navigate_secondary(Location::Directory(entry.path));
                    } else {
                        self.deferred.push(DeferredAction::OpenPath(entry.path));
                    }
                    self.render();
                }
            }
            HitTarget::DriveCard(i) => {
                if let Some(d) = self.ui.drives.get(i) {
                    let root = d.root.clone();
                    self.ui.navigate_active(Location::Directory(root));
                    self.render();
                }
            }
            HitTarget::PortableDeviceCard(i) => {
                if let Some(pd) = self.ui.portable_devices.get(i).cloned() {
                    let pidl = pd.pidl_bytes.clone();
                    self.ui.navigate_active(Location::ShellFolder {
                        display_name: pd.name.clone(),
                        pidl_bytes: pidl.clone(),
                        trail: vec![(pd.name, pidl)],
                    });
                    self.render();
                }
            }
            _ => {
                // CRITICAL: Never drop rapid clicks on Back/Forward/Up/Refresh/Tabs/Toolbar!
                self.handle_left_down(x_px, y_px);
            }
        }
    }

    fn handle_right_up(&mut self, x_px: f32, y_px: f32) {
        let x = self.to_dip(x_px);
        let y = self.to_dip(y_px);
        let target_hit = self.ui.hit_test(x, y);

        let mut pt = POINT {
            x: x_px as i32,
            y: y_px as i32,
        };
        unsafe {
            let _ = ClientToScreen(self.hwnd, &mut pt);
        }

        match target_hit {
            HitTarget::FileItem(i) => {
                self.ui.pane2_focused = false;
                if !self.ui.tab().selected.contains(&i) {
                    self.ui.tab_mut().selected.clear();
                    self.ui.tab_mut().selected.insert(i);
                    self.ui.tab_mut().focused_idx = Some(i);
                    self.render();
                }
                if let Some(entry) = self.ui.tab().entries.get(i) {
                    if let Some(pidl) = entry.shell_pidl.clone() {
                        self.deferred.push(DeferredAction::ShowNativeMenuPidl {
                            pidl,
                            screen_x: pt.x,
                            screen_y: pt.y,
                        });
                    } else {
                        let is_pinned = self.ui.is_pinned(&entry.path);
                        let is_favorite = self.ui.is_favorite(&entry.path);
                        let tags = self
                            .ui
                            .tag_store
                            .tags
                            .iter()
                            .map(|t| {
                                (
                                    t.id,
                                    t.color,
                                    t.name.clone(),
                                    self.ui.tag_store.has_tag(&entry.path, t.id),
                                )
                            })
                            .collect();
                        let show_open_location = !self.ui.tab().search_query.trim().is_empty()
                            || !matches!(self.ui.tab().location, Location::Directory(_))
                            || entry.path.parent() != self.ui.tab().location.as_dir();
                        self.deferred.push(DeferredAction::ShowAcrylicMenu {
                            target: ContextMenuTarget::Item {
                                path: entry.path.clone(),
                                is_dir: entry.is_dir,
                                is_pinned,
                                is_favorite,
                                show_open_location,
                                tags,
                            },
                            screen_x: pt.x,
                            screen_y: pt.y,
                        });
                    }
                }
            }
            HitTarget::DriveCard(i) => {
                self.ui.selected_drive = Some(i);
                self.ui.selected_portable = None;
                self.render();
                if let Some(d) = self.ui.drives.get(i) {
                    self.deferred.push(DeferredAction::ShowAcrylicMenu {
                        target: ContextMenuTarget::Drive {
                            root: d.root.clone(),
                            letter: d.letter,
                            is_removable: d.drive_type == 2,
                        },
                        screen_x: pt.x,
                        screen_y: pt.y,
                    });
                }
            }
            HitTarget::HomeFavoriteRow(i) => {
                if let Some(path) = self.ui.favorites.get(i).cloned() {
                    let is_dir = path.is_dir();
                    let is_pinned = self.ui.is_pinned(&path);
                    let tags = self
                        .ui
                        .tag_store
                        .tags
                        .iter()
                        .map(|t| {
                            (
                                t.id,
                                t.color,
                                t.name.clone(),
                                self.ui.tag_store.has_tag(&path, t.id),
                            )
                        })
                        .collect();
                    self.deferred.push(DeferredAction::ShowAcrylicMenu {
                        target: ContextMenuTarget::Item {
                            path,
                            is_dir,
                            is_pinned,
                            is_favorite: true,
                            show_open_location: true,
                            tags,
                        },
                        screen_x: pt.x,
                        screen_y: pt.y,
                    });
                }
            }
            HitTarget::Pane2Item(i) => {
                self.ui.pane2_focused = true;
                if !self.ui.secondary_tab.selected.contains(&i) {
                    self.ui.secondary_tab.selected.clear();
                    self.ui.secondary_tab.selected.insert(i);
                    self.ui.secondary_tab.focused_idx = Some(i);
                    self.render();
                }
                if let Some(entry) = self.ui.secondary_tab.entries.get(i) {
                    if let Some(pidl) = entry.shell_pidl.clone() {
                        self.deferred.push(DeferredAction::ShowNativeMenuPidl {
                            pidl,
                            screen_x: pt.x,
                            screen_y: pt.y,
                        });
                    } else {
                        let is_pinned = self.ui.is_pinned(&entry.path);
                        let is_favorite = self.ui.is_favorite(&entry.path);
                        let tags = self
                            .ui
                            .tag_store
                            .tags
                            .iter()
                            .map(|t| {
                                (
                                    t.id,
                                    t.color,
                                    t.name.clone(),
                                    self.ui.tag_store.has_tag(&entry.path, t.id),
                                )
                            })
                            .collect();
                        let show_open_location = !matches!(
                            self.ui.secondary_tab.location,
                            Location::Directory(_)
                        ) || entry.path.parent()
                            != self.ui.secondary_tab.location.as_dir();
                        self.deferred.push(DeferredAction::ShowAcrylicMenu {
                            target: ContextMenuTarget::Item {
                                path: entry.path.clone(),
                                is_dir: entry.is_dir,
                                is_pinned,
                                is_favorite,
                                show_open_location,
                                tags,
                            },
                            screen_x: pt.x,
                            screen_y: pt.y,
                        });
                    }
                }
            }
            HitTarget::Pane2Area => {
                self.ui.pane2_focused = true;
                if let Some(dir) = self.ui.secondary_tab.location.as_dir() {
                    let new_templates = self
                        .ui
                        .new_templates
                        .iter()
                        .map(|t| (t.label.clone(), t.icon_key.clone()))
                        .collect();
                    self.deferred.push(DeferredAction::ShowAcrylicMenu {
                        target: ContextMenuTarget::EmptySpace {
                            dir: dir.to_path_buf(),
                            new_templates,
                        },
                        screen_x: pt.x,
                        screen_y: pt.y,
                    });
                }
            }
            HitTarget::ContentEmpty => {
                self.ui.pane2_focused = false;
                if let Some(dir) = self.ui.tab().location.as_dir() {
                    let new_templates = self
                        .ui
                        .new_templates
                        .iter()
                        .map(|t| (t.label.clone(), t.icon_key.clone()))
                        .collect();
                    self.deferred.push(DeferredAction::ShowAcrylicMenu {
                        target: ContextMenuTarget::EmptySpace {
                            dir: dir.to_path_buf(),
                            new_templates,
                        },
                        screen_x: pt.x,
                        screen_y: pt.y,
                    });
                } else if matches!(self.ui.tab().location, Location::ThisPc) {
                    self.deferred.push(DeferredAction::ShowAcrylicMenu {
                        target: ContextMenuTarget::ThisPc {
                            from_sidebar: false,
                            expanded: self.ui.this_pc_expanded,
                        },
                        screen_x: pt.x,
                        screen_y: pt.y,
                    });
                } else if matches!(
                    &self.ui.tab().location,
                    Location::ShellFolder { display_name, .. } if display_name == crate::i18n::t("Recycle Bin")
                ) {
                    self.deferred.push(DeferredAction::ShowAcrylicMenu {
                        target: ContextMenuTarget::RecycleBinEmpty,
                        screen_x: pt.x,
                        screen_y: pt.y,
                    });
                }
            }
            HitTarget::Sidebar(key) => {
                let target_opt = match key {
                    SidebarKey::QuickAccessItem(i) => self.ui.quick_access.get(i).map(|q| {
                        let is_favorite = self.ui.is_favorite(&q.path);
                        let tags = self
                            .ui
                            .tag_store
                            .tags
                            .iter()
                            .map(|t| {
                                (
                                    t.id,
                                    t.color,
                                    t.name.clone(),
                                    self.ui.tag_store.has_tag(&q.path, t.id),
                                )
                            })
                            .collect();
                        ContextMenuTarget::Item {
                            path: q.path.clone(),
                            is_dir: true,
                            is_pinned: true,
                            is_favorite,
                            show_open_location: false,
                            tags,
                        }
                    }),
                    SidebarKey::OneDrive => self.ui.onedrive_path.clone().map(|p| {
                        let is_pinned = self.ui.is_pinned(&p);
                        let is_favorite = self.ui.is_favorite(&p);
                        let tags = self
                            .ui
                            .tag_store
                            .tags
                            .iter()
                            .map(|t| {
                                (
                                    t.id,
                                    t.color,
                                    t.name.clone(),
                                    self.ui.tag_store.has_tag(&p, t.id),
                                )
                            })
                            .collect();
                        ContextMenuTarget::Item {
                            path: p,
                            is_dir: true,
                            is_pinned,
                            is_favorite,
                            show_open_location: false,
                            tags,
                        }
                    }),
                    SidebarKey::CloudProvider(i) => self.ui.cloud_providers.get(i).map(|cp| {
                        let is_pinned = self.ui.is_pinned(&cp.path);
                        let is_favorite = self.ui.is_favorite(&cp.path);
                        let tags = self
                            .ui
                            .tag_store
                            .tags
                            .iter()
                            .map(|t| {
                                (
                                    t.id,
                                    t.color,
                                    t.name.clone(),
                                    self.ui.tag_store.has_tag(&cp.path, t.id),
                                )
                            })
                            .collect();
                        ContextMenuTarget::Item {
                            path: cp.path.clone(),
                            is_dir: true,
                            is_pinned,
                            is_favorite,
                            show_open_location: false,
                            tags,
                        }
                    }),
                    SidebarKey::TagDot(tag_id) => {
                        self.ui.tag_store.color_for_id(tag_id).map(|color| {
                            ContextMenuTarget::Tag { tag_id, color }
                        })
                    }
                    SidebarKey::ThisPc => Some(ContextMenuTarget::ThisPc {
                        from_sidebar: true,
                        expanded: self.ui.this_pc_expanded,
                    }),
                    SidebarKey::Drive(i) => self.ui.drives.get(i).map(|d| {
                        ContextMenuTarget::Drive {
                            root: d.root.clone(),
                            letter: d.letter,
                            is_removable: d.drive_type == 2,
                        }
                    }),
                    SidebarKey::TreeFolder { path, .. } => {
                        let is_pinned = self.ui.is_pinned(&path);
                        let is_favorite = self.ui.is_favorite(&path);
                        let tags = self
                            .ui
                            .tag_store
                            .tags
                            .iter()
                            .map(|t| {
                                (
                                    t.id,
                                    t.color,
                                    t.name.clone(),
                                    self.ui.tag_store.has_tag(&path, t.id),
                                )
                            })
                            .collect();
                        Some(ContextMenuTarget::Item {
                            path,
                            is_dir: true,
                            is_pinned,
                            is_favorite,
                            show_open_location: false,
                            tags,
                        })
                    }
                    _ => None,
                };
                if let Some(target) = target_opt {
                    self.deferred.push(DeferredAction::ShowAcrylicMenu {
                        target,
                        screen_x: pt.x,
                        screen_y: pt.y,
                    });
                }
            }
            _ => {}
        }
    }

    fn handle_key_down(&mut self, vk: u16, is_sys: bool) -> bool {
        let ctrl = Self::key_down(VK_CONTROL.0);
        let shift = Self::key_down(VK_SHIFT.0);
        let alt = is_sys || Self::key_down(VK_MENU.0);

        // Close cleanly on Alt+F4 (WS_SYSMENU is omitted to prevent ghost caption buttons)
        if alt && vk == VK_F4.0 {
            self.deferred.push(DeferredAction::CloseWindow);
            return true;
        }

        // Global shortcuts that ALWAYS work even while typing in Search or Address bar
        if ctrl && shift && vk == VK_T.0 {
            if let Some(loc) = self.closed_tabs.pop() {
                self.ui.new_tab(loc);
                self.maybe_scan_network();
                self.render();
            }
            return true;
        }
        if ctrl && vk == VK_T.0 {
            let loc = self.ui.tab().location.clone();
            self.ui.new_tab(loc);
            self.render();
            return true;
        }
        if (ctrl && vk == VK_W.0) || (ctrl && vk == VK_F4.0) {
            let loc = self.ui.tab().location.clone();
            if !self.ui.close_tab(self.ui.active_tab) {
                self.deferred.push(DeferredAction::CloseWindow);
            } else {
                self.closed_tabs.push(loc);
            }
            self.render();
            return true;
        }
        if ctrl && !shift && vk == VK_N.0 {
            self.deferred.push(DeferredAction::LaunchNewWindow);
            return true;
        }
        if vk == VK_F11.0 {
            self.deferred.push(DeferredAction::ToggleMaximize);
            return true;
        }
        if ctrl && vk == VK_TAB.0 {
            let len = self.ui.tabs.len();
            let next = if shift {
                (self.ui.active_tab + len - 1) % len
            } else {
                (self.ui.active_tab + 1) % len
            };
            self.ui.switch_tab(next);
            self.render();
            return true;
        }
        if ctrl && (b'1' as u16..=b'9' as u16).contains(&vk) && !shift {
            let idx = (vk - b'1' as u16) as usize;
            if idx < self.ui.tabs.len() {
                self.ui.switch_tab(idx);
                self.render();
            }
            return true;
        }
        if ctrl && shift && (b'1' as u16..=b'8' as u16).contains(&vk) {
            let mode = match vk - b'1' as u16 {
                0 => ViewMode::ExtraLargeIcons,
                1 => ViewMode::LargeIcons,
                2 => ViewMode::MediumIcons,
                3 => ViewMode::SmallIcons,
                4 => ViewMode::List,
                5 => ViewMode::Details,
                6 => ViewMode::Tiles,
                _ => ViewMode::Content,
            };
            self.ui.set_view_mode(mode);
            self.render();
            return true;
        }
        if alt && vk == VK_LEFT.0 {
            self.ui.cancel_input();
            self.ui.go_back_active();
            self.maybe_scan_network();
            self.render();
            return true;
        }
        if alt && vk == VK_RIGHT.0 {
            self.ui.cancel_input();
            self.ui.go_forward_active();
            self.maybe_scan_network();
            self.render();
            return true;
        }
        if alt && vk == VK_UP.0 {
            self.ui.cancel_input();
            if let Some(p) = self.ui.tab().location.parent() {
                self.ui.navigate_active(p);
                self.maybe_scan_network();
            }
            self.render();
            return true;
        }
        if alt && shift && vk == VK_P.0 {
            self.ui.details_pane_open = !self.ui.details_pane_open;
            self.render();
            return true;
        }
        if ctrl && shift && vk == VK_D.0 {
            self.ui.toggle_dual_pane();
            self.render();
            return true;
        }
        if ctrl && shift && vk == (b'Q' as u16) {
            self.deferred.push(DeferredAction::QuitProcess);
            return true;
        }
        if self.ui.restore_dialog_open {
            if vk == VK_ESCAPE.0 {
                self.ui.restore_dialog_open = false;
                self.render();
                return true;
            }
            if vk == VK_RETURN.0 {
                self.ui.restore_dialog_open = false;
                self.deferred.push(DeferredAction::RestoreDefaultExplorer);
                self.render();
                return true;
            }
            return true;
        }
        if self.ui.update_dialog_version.is_some() {
            if vk == VK_ESCAPE.0 {
                self.ui.update_dialog_version = None;
                self.render();
                return true;
            }
            if vk == VK_RETURN.0 {
                self.ui.update_dialog_version = None;
                if let Some((_ver, dir)) = self.pending_update.clone() {
                    self.deferred
                        .push(DeferredAction::ApplyStagedUpdate { staged_dir: dir });
                }
                self.render();
                return true;
            }
            return true;
        }
        if self.ui.quick_look.is_some() {
            if vk == VK_ESCAPE.0 || vk == VK_SPACE.0 {
                self.ui.quick_look = None;
                self.render();
                return true;
            }
            if vk == VK_LEFT.0 || vk == VK_UP.0 {
                self.ui.step_quick_look(-1);
                self.render();
                return true;
            }
            if vk == VK_RIGHT.0 || vk == VK_DOWN.0 {
                self.ui.step_quick_look(1);
                self.render();
                return true;
            }
            return true;
        }
        if vk == VK_F5.0 || (ctrl && vk == VK_R.0) {
            self.surface.clear_icon_cache();
            self.ui.refresh_all();
            self.maybe_scan_network();
            self.render();
            return true;
        }
        if ctrl && shift && vk == VK_N.0 {
            self.trigger_new_folder();
            self.render();
            return true;
        }
        if ctrl && vk == VK_H.0 {
            self.ui.toggle_hidden();
            self.render();
            return true;
        }
        if vk == VK_F3.0 || (ctrl && vk == VK_E.0) || (ctrl && vk == VK_F.0) {
            self.ui.begin_search_edit();
            self.render();
            return true;
        }
        if vk == VK_F4.0 || (alt && vk == VK_D.0) || (ctrl && vk == VK_L.0) {
            self.ui.begin_address_edit();
            self.render();
            return true;
        }

        // Focused text input editing
        if self.ui.focused_input != FocusedInput::None {
            if vk == VK_ESCAPE.0 {
                self.ui.cancel_input();
                self.render();
                return true;
            }
            if vk == VK_RETURN.0 {
                match self.ui.focused_input {
                    FocusedInput::AddressBar => self.commit_address_bar(),
                    FocusedInput::RenameBox => self.commit_rename(),
                    FocusedInput::TagRenameBox => self.commit_tag_rename(),
                    FocusedInput::SearchBox => {
                        self.ui.apply_search();
                        self.deferred.push(DeferredAction::RunAsyncSearch);
                        self.ui.focused_input = FocusedInput::None;
                    }
                    FocusedInput::None => {}
                }
                self.render();
                return true;
            }

            let focused = self.ui.focused_input;
            let input = match focused {
                FocusedInput::AddressBar => &mut self.ui.address_input,
                FocusedInput::SearchBox => &mut self.ui.search_input,
                FocusedInput::RenameBox => &mut self.ui.rename_input,
                FocusedInput::TagRenameBox => &mut self.ui.rename_input,
                FocusedInput::None => unreachable!(),
            };

            if ctrl && vk == VK_A.0 {
                input.select_all();
            } else if ctrl && vk == VK_C.0 {
                if let Some(s) = input.selected_text() {
                    set_clipboard_text(self.hwnd, &s);
                }
            } else if ctrl && vk == VK_X.0 {
                if let Some(s) = input.selected_text() {
                    set_clipboard_text(self.hwnd, &s);
                    input.delete_selection();
                }
            } else if ctrl && vk == VK_V.0 {
                if let Some(s) = get_clipboard_text(self.hwnd) {
                    input.insert_str(&s.replace(['\r', '\n'], ""));
                }
            } else if vk == VK_BACK.0 {
                input.backspace();
            } else if vk == VK_DELETE.0 {
                input.delete_forward();
            } else if vk == VK_LEFT.0 {
                input.move_left(shift);
            } else if vk == VK_RIGHT.0 {
                input.move_right(shift);
            } else if vk == VK_HOME.0 {
                input.move_home(shift);
            } else if vk == VK_END.0 {
                input.move_end(shift);
            }

            if focused == FocusedInput::SearchBox {
                self.ui.apply_search();
            }
            self.render();
            return true;
        }

        // File list shortcuts & navigation
        let cols = self.ui.layout.grid_cols.max(1) as isize;
        if alt && vk == VK_RETURN.0 {
            if matches!(self.ui.tab().location, Location::ThisPc) {
                if let Some(i) = self.ui.selected_drive {
                    if let Some(d) = self.ui.drives.get(i) {
                        self.deferred.push(DeferredAction::ShowProperties(d.root.clone()));
                        return true;
                    }
                }
                self.deferred.push(DeferredAction::OpenThisPcProperties);
                return true;
            }
            self.trigger_properties();
        } else if shift && vk == VK_F10.0 {
            let target = if matches!(self.ui.tab().location, Location::ThisPc) {
                self.ui
                    .selected_drive
                    .and_then(|i| self.ui.drives.get(i).map(|d| d.root.clone()))
                    .or_else(|| Some(PathBuf::from("::{20D04FE0-3AEA-1069-A2D8-08002B30309D}")))
            } else {
                self.ui
                    .tab()
                    .selected_paths()
                    .into_iter()
                    .next()
                    .or_else(|| self.ui.tab().location.as_dir().map(|p| p.to_path_buf()))
            };
            if let Some(path) = target {
                let mut pt = POINT { x: 160, y: 160 };
                unsafe {
                    let _ = ClientToScreen(self.hwnd, &mut pt);
                }
                self.deferred.push(DeferredAction::ShowNativeMenu {
                    path,
                    screen_x: pt.x,
                    screen_y: pt.y,
                });
            }
        } else if ctrl && shift && vk == VK_C.0 {
            self.trigger_copy_as_path();
        } else if ctrl && vk == VK_C.0 {
            self.trigger_copy(false);
        } else if ctrl && vk == VK_X.0 {
            self.trigger_copy(true);
        } else if ctrl && vk == VK_Z.0 {
            self.trigger_undo();
        } else if ctrl && vk == VK_Y.0 {
            self.trigger_redo();
        } else if ctrl && shift && vk == VK_A.0 {
            if self.ui.dual_pane && self.ui.pane2_focused {
                self.ui.secondary_tab.selected.clear();
                self.ui.secondary_tab.focused_idx = None;
            } else {
                self.ui.tab_mut().selected.clear();
                self.ui.tab_mut().focused_idx = None;
            }
        } else if ctrl && vk == VK_V.0 {
            self.trigger_paste();
        } else if ctrl && vk == VK_A.0 {
            if self.ui.dual_pane && self.ui.pane2_focused {
                let count = self.ui.secondary_tab.entries.len();
                self.ui.secondary_tab.selected = (0..count).collect();
            } else {
                let count = self.ui.tab().entries.len();
                self.ui.tab_mut().selected = (0..count).collect();
            }
        } else if vk == VK_SPACE.0 && !self.ui.tab().entries.is_empty() {
            if self.ui.quick_look.is_some() {
                self.ui.quick_look = None;
            } else {
                self.ui.open_quick_look();
            }
        } else if vk == VK_F2.0 {
            self.ui.begin_rename();
        } else if vk == VK_DELETE.0 {
            self.trigger_delete(shift);
        } else if vk == VK_BACK.0 {
            if !self.ui.go_back_active() {
                if let Some(p) = self.ui.tab().location.parent() {
                    self.ui.navigate_active(p);
                }
            }
            self.maybe_scan_network();
        } else if vk == VK_RETURN.0 {
            if matches!(self.ui.tab().location, Location::ThisPc) {
                if let Some(i) = self.ui.selected_drive {
                    if let Some(d) = self.ui.drives.get(i) {
                        self.ui.navigate_active(Location::Directory(d.root.clone()));
                    }
                } else if let Some(i) = self.ui.selected_portable {
                    if let Some(pd) = self.ui.portable_devices.get(i).cloned() {
                        let pidl = pd.pidl_bytes.clone();
                        self.ui.navigate_active(Location::ShellFolder {
                            display_name: pd.name.clone(),
                            pidl_bytes: pidl.clone(),
                            trail: vec![(pd.name, pidl)],
                        });
                    }
                }
            } else {
                self.trigger_open_selected();
            }
        } else if vk == VK_DOWN.0 {
            self.move_selection(cols, shift);
        } else if vk == VK_UP.0 {
            self.move_selection(-cols, shift);
        } else if vk == VK_RIGHT.0 && cols > 1 {
            self.move_selection(1, shift);
        } else if vk == VK_LEFT.0 && cols > 1 {
            self.move_selection(-1, shift);
        } else if vk == VK_HOME.0 {
            self.move_selection(-(self.ui.tab().entries.len() as isize), shift);
        } else if vk == VK_END.0 {
            self.move_selection(self.ui.tab().entries.len() as isize, shift);
        } else if vk == VK_PRIOR.0 {
            self.move_selection(-cols * 8, shift);
        } else if vk == VK_NEXT.0 {
            self.move_selection(cols * 8, shift);
        } else if vk == VK_ESCAPE.0 {
            self.ui.dropdown = DropdownKind::None;
            self.ui.cut_paths.clear();
        }

        self.render();
        true
    }

    fn handle_char(&mut self, ch: char) {
        if ch.is_control() || self.ui.quick_look.is_some() {
            return;
        }
        match self.ui.focused_input {
            FocusedInput::AddressBar => {
                self.ui.address_input.insert_str(&ch.to_string());
                self.render();
            }
            FocusedInput::SearchBox => {
                self.ui.search_input.insert_str(&ch.to_string());
                self.ui.apply_search();
                self.render();
            }
            FocusedInput::RenameBox => {
                if !matches!(ch, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                    self.ui.rename_input.insert_str(&ch.to_string());
                    self.render();
                }
            }
            FocusedInput::TagRenameBox => {
                if !ch.is_control() && ch != '|' {
                    self.ui.rename_input.insert_str(&ch.to_string());
                    self.render();
                }
            }
            FocusedInput::None => {
                self.ui.handle_type_ahead(ch);
                self.ensure_scroll_timer();
                self.render();
            }
        }
    }

    fn resolve_drop_target(&self, x: f32, y: f32) -> Option<(PathBuf, Rect, String, bool)> {
        let hit = self.ui.hit_test(x, y);
        match hit {
            HitTarget::Tab(i) | HitTarget::TabClose(i) => {
                if let (Some(tab), Some((tab_rect, _))) =
                    (self.ui.tabs.get(i), self.ui.layout.tabs.get(i))
                {
                    if tab_rect.w > 0.0 {
                        if let Some(dir) = tab.location.as_dir() {
                            return Some((dir.to_path_buf(), *tab_rect, tab.title.clone(), true));
                        }
                    }
                }
            }
            HitTarget::BreadcrumbSegment(i) => {
                if let Some((rect, label, loc)) = self.ui.layout.breadcrumbs.get(i) {
                    if let Some(dir) = loc.as_dir() {
                        return Some((dir.to_path_buf(), *rect, label.clone(), true));
                    }
                }
            }
            HitTarget::FileItem(i) => {
                if let Some(entry) = self.ui.tab().entries.get(i).filter(|e| e.is_dir) {
                    if let Some((_, rect)) = self.ui.layout.item_rects.iter().find(|(idx, _)| *idx == i) {
                        return Some((entry.path.clone(), *rect, entry.name.clone(), true));
                    }
                }
            }
            HitTarget::Pane2Item(i) => {
                if let Some(entry) = self.ui.secondary_tab.entries.get(i).filter(|e| e.is_dir) {
                    if let Some((_, rect)) = self.ui.layout.pane2_items.iter().find(|(idx, _)| *idx == i) {
                        return Some((entry.path.clone(), *rect, entry.name.clone(), true));
                    }
                }
            }
            HitTarget::Sidebar(ref key) => {
                let rect = self
                    .ui
                    .layout
                    .sidebar_items
                    .iter()
                    .find(|(_, k)| k == key)
                    .map(|(r, _)| *r);
                if let Some(r) = rect {
                    match key {
                        SidebarKey::QuickAccessItem(i) => {
                            if let Some(q) = self.ui.quick_access.get(*i) {
                                return Some((q.path.clone(), r, q.name.clone(), true));
                            }
                        }
                        SidebarKey::OneDrive => {
                            if let Some(p) = &self.ui.onedrive_path {
                                return Some((p.clone(), r, "OneDrive".to_string(), true));
                            }
                        }
                        SidebarKey::CloudProvider(i) => {
                            if let Some(cp) = self.ui.cloud_providers.get(*i) {
                                return Some((cp.path.clone(), r, cp.name.clone(), true));
                            }
                        }
                        SidebarKey::Drive(i) => {
                            if let Some(d) = self.ui.drives.get(*i) {
                                return Some((d.root.clone(), r, d.display_name.clone(), true));
                            }
                        }
                        SidebarKey::TreeFolder { path, .. } => {
                            let name = path
                                .file_name()
                                .and_then(|n| n.to_str())
                                .filter(|s| !s.is_empty())
                                .unwrap_or("Folder")
                                .to_string();
                            return Some((path.clone(), r, name, true));
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
        if self.ui.layout.pane2_rect.w > 0.0 && self.ui.layout.pane2_rect.contains(x, y) {
            return self.ui.secondary_tab.location.as_dir().map(|dir| {
                (
                    dir.to_path_buf(),
                    self.ui.layout.pane2_viewport,
                    self.ui.secondary_tab.title.clone(),
                    false,
                )
            });
        }
        self.ui.tab().location.as_dir().map(|dir| {
            (
                dir.to_path_buf(),
                self.ui.layout.list_viewport,
                self.ui.tab().title.clone(),
                false,
            )
        })
    }

    fn handle_drag_over(&mut self, payload: DragHoverPayload) {
        let mut pt = POINT {
            x: payload.screen_x,
            y: payload.screen_y,
        };
        unsafe {
            let _ = ScreenToClient(self.hwnd, &mut pt);
        }
        let x = self.to_dip(pt.x as f32);
        let y = self.to_dip(pt.y as f32);
        match self.ui.hit_test(x, y) {
            HitTarget::Tab(i) | HitTarget::TabClose(i) if i != self.ui.active_tab => {
                if matches!(
                    self.drag_hover_tab,
                    Some((pi, since))
                        if pi == i && since.elapsed() >= std::time::Duration::from_millis(450)
                ) {
                    self.ui.switch_tab(i);
                    self.drag_hover_tab = None;
                    self.maybe_scan_network();
                } else if !matches!(self.drag_hover_tab, Some((pi, _)) if pi == i) {
                    self.drag_hover_tab = Some((i, std::time::Instant::now()));
                }
            }
            _ => {
                self.drag_hover_tab = None;
            }
        }
        self.ui.drag_overlay = self.resolve_drop_target(x, y).map(
            |(_dest, target_rect, target_name, is_subfolder)| DragOverlay {
                cursor_x: x,
                cursor_y: y,
                target_rect,
                target_name,
                is_subfolder,
                is_move: payload.is_move,
            },
        );
        self.render();
    }

    fn handle_drop_payload(&mut self, payload: DropPayload) {
        self.ui.drag_overlay = None;
        self.drag_hover_tab = None;
        let mut pt = POINT {
            x: payload.screen_x,
            y: payload.screen_y,
        };
        unsafe {
            let _ = ScreenToClient(self.hwnd, &mut pt);
        }
        let x = self.to_dip(pt.x as f32);
        let y = self.to_dip(pt.y as f32);

        if let Some((dest, _, _, _)) = self.resolve_drop_target(x, y) {
            self.deferred.push(DeferredAction::DropFiles {
                paths: payload.paths,
                dest_dir: dest,
                is_move: payload.is_move,
            });
        }
        self.render();
    }

    fn take_deferred(&mut self) -> Vec<DeferredAction> {
        std::mem::take(&mut self.deferred)
    }
}

fn execute_deferred(
    ctrl_rc: &Rc<RefCell<WindowController>>,
    hwnd: HWND,
    actions: Vec<DeferredAction>,
) {
    for action in actions {
        match action {
            DeferredAction::OpenPath(path) => open_path(hwnd, &path),
            DeferredAction::RunAsAdmin(path) => run_as_administrator(hwnd, &path),
            DeferredAction::OpenWith(path) => open_with_dialog(hwnd, &path),
            DeferredAction::OpenInNewWindow(path) => {
                if let Ok(exe) = std::env::current_exe() {
                    let _ = Command::new(exe).arg("--new-window").arg(&path).spawn();
                }
            }
            DeferredAction::OpenInTerminal(dir) => open_in_terminal(&dir),
            DeferredAction::OpenInVsCode(path) => open_in_vscode(&path),
            DeferredAction::ExtractArchive {
                path,
                into_subfolder,
            } => {
                if extract_archive(&path, into_subfolder).is_some() {
                    if let Ok(mut c) = ctrl_rc.try_borrow_mut() {
                        c.ui.refresh_all();
                        c.render();
                    }
                }
            }
            DeferredAction::ComputeHashes(path) => {
                spawn_hash_calculation(hwnd, path);
            }
            DeferredAction::RunAsyncSearch => {
                if let Ok(mut c) = ctrl_rc.try_borrow_mut() {
                    if let Some(dir) = c.ui.tab().location.as_dir().map(|p| p.to_path_buf()) {
                        let q = c.ui.tab().search_query.trim().to_string();
                        if !q.is_empty() {
                            c.ui.search_generation = c.ui.search_generation.wrapping_add(1);
                            let gen = c.ui.search_generation;
                            c.ui.search_in_progress = true;
                            c.ui.search_used_everything = false;
                            let settings = c.ui.explorer_settings;
                            let opts = c.ui.tab().search_opts;
                            let filter = c.ui.tab().filter_mode;
                            let sc = c.ui.tab().sort_col;
                            let so = c.ui.tab().sort_order;
                            c.render();
                            spawn_async_search(hwnd, gen, dir, settings, q, opts, filter, sc, so);
                        }
                    }
                }
            }
            DeferredAction::CompressToZip(path) => {
                if let Some(_zip) = compress_to_zip(&path) {
                    if let Ok(mut c) = ctrl_rc.try_borrow_mut() {
                        c.ui.refresh_all();
                        c.render();
                    }
                }
            }
            DeferredAction::FormatDrive(letter) => {
                format_drive_dialog(hwnd, letter);
                if let Ok(mut c) = ctrl_rc.try_borrow_mut() {
                    c.ui.refresh_all();
                    c.render();
                }
            }
            DeferredAction::EjectDrive(letter) => {
                eject_drive(letter);
                if let Ok(mut c) = ctrl_rc.try_borrow_mut() {
                    c.ui.refresh_all();
                    c.render();
                }
            }
            DeferredAction::OpenShellPidl(pidl) => open_shell_pidl(hwnd, &pidl),
            DeferredAction::SharePaths(paths) => {
                if !share_paths(hwnd, &paths) {
                    if let Ok(mut c) = ctrl_rc.try_borrow_mut() {
                        c.trigger_copy_as_path();
                    }
                }
            }
            DeferredAction::ShowProperties(path) => show_properties(hwnd, &path),
            DeferredAction::LaunchShortcutWizard(dir) => {
                launch_new_shortcut_wizard(hwnd, &dir);
                if let Ok(mut c) = ctrl_rc.try_borrow_mut() {
                    c.ui.refresh_all();
                    c.render();
                }
            }
            DeferredAction::MapNetworkDrive => {
                if map_network_drive_dialog(hwnd) {
                    if let Ok(mut c) = ctrl_rc.try_borrow_mut() {
                        c.ui.refresh_all();
                        c.spawn_network_discovery();
                        c.render();
                    }
                }
            }
            DeferredAction::DisconnectNetworkDrive => {
                if disconnect_network_drive_dialog(hwnd) {
                    if let Ok(mut c) = ctrl_rc.try_borrow_mut() {
                        c.ui.refresh_all();
                        c.spawn_network_discovery();
                        c.render();
                    }
                }
            }
            DeferredAction::AddNetworkLocation => add_network_location_wizard(hwnd),
            DeferredAction::OpenNetworkSharingCenter => open_network_and_sharing_center(hwnd),
            DeferredAction::OpenAdvancedSharingSettings => open_advanced_sharing_settings(hwnd),
            DeferredAction::OpenFolderOptions => open_folder_options(hwnd),
            DeferredAction::OpenComputerManagement => open_computer_management(hwnd),
            DeferredAction::OpenThisPcProperties => open_this_pc_properties(hwnd),
            DeferredAction::ApplyStagedUpdate { staged_dir } => {
                let reopen_arg = ctrl_rc.try_borrow().ok().and_then(|c| {
                    match &c.ui.tab().location {
                        Location::Directory(p) => Some(p.to_string_lossy().to_string()),
                        Location::ThisPc => {
                            Some("shell:::{20D04FE0-3AEA-1069-A2D8-08002B30309D}".to_string())
                        }
                        Location::Gallery => Some("gallery".to_string()),
                        Location::Network => Some("network".to_string()),
                        _ => None,
                    }
                });
                if launch_staged_update_and_restart(&staged_dir, true, reopen_arg.as_deref()) {
                    unsafe {
                        let _ = DestroyWindow(hwnd);
                    }
                }
            }
            DeferredAction::RestoreDefaultExplorer => {
                let reopen_arg = ctrl_rc.try_borrow().ok().and_then(|c| {
                    match &c.ui.tab().location {
                        Location::Directory(p) => Some(p.to_string_lossy().to_string()),
                        Location::ThisPc => {
                            Some("shell:::{20D04FE0-3AEA-1069-A2D8-08002B30309D}".to_string())
                        }
                        Location::Gallery => Some("gallery".to_string()),
                        Location::Network => Some("network".to_string()),
                        _ => None,
                    }
                });
                restore_default_windows_explorer(reopen_arg.as_deref());
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
            }
            DeferredAction::DeletePaths { paths, permanent } => {
                if delete_paths(hwnd, &paths, permanent) {
                    if let Ok(mut c) = ctrl_rc.try_borrow_mut() {
                        c.ui.cut_paths.clear();
                        c.ui.refresh_all();
                        c.render();
                    }
                }
            }
            DeferredAction::RecycleUndo(paths) => {
                if delete_paths(hwnd, &paths, false) {
                    if let Ok(mut c) = ctrl_rc.try_borrow_mut() {
                        c.ui.refresh_all();
                        c.render();
                    }
                }
            }
            DeferredAction::MoveBack(pairs) => {
                let mut any_ok = false;
                for (src, dst) in pairs {
                    if src.exists() && fs::rename(&src, &dst).is_ok() {
                        any_ok = true;
                    }
                }
                if any_ok {
                    if let Ok(mut c) = ctrl_rc.try_borrow_mut() {
                        c.ui.refresh_all();
                        c.render();
                    }
                }
            }
            DeferredAction::PasteFiles(dest) => {
                let before = list_dir_entries_set(&dest);
                if paste_clipboard_files(hwnd, &dest) {
                    let after = list_dir_entries_set(&dest);
                    let created: Vec<PathBuf> = after.difference(&before).cloned().collect();
                    if let Ok(mut c) = ctrl_rc.try_borrow_mut() {
                        if !created.is_empty() {
                            c.record_undo(UndoOp::Copy { created_paths: created });
                        }
                        c.ui.cut_paths.clear();
                        c.ui.refresh_all();
                        c.render();
                    }
                }
            }
            DeferredAction::DropFiles {
                paths,
                dest_dir,
                is_move,
            } => {
                let before = list_dir_entries_set(&dest_dir);
                if copy_or_move_paths(hwnd, &paths, &dest_dir, is_move) {
                    let after = list_dir_entries_set(&dest_dir);
                    if let Ok(mut c) = ctrl_rc.try_borrow_mut() {
                        if is_move {
                            let pairs: Vec<(PathBuf, PathBuf)> = paths
                                .iter()
                                .filter_map(|src| {
                                    let name = src.file_name()?;
                                    let dst = dest_dir.join(name);
                                    if !src.exists() && dst.exists() {
                                        Some((src.clone(), dst))
                                    } else {
                                        None
                                    }
                                })
                                .collect();
                            if !pairs.is_empty() {
                                c.record_undo(UndoOp::Move { pairs });
                            }
                        } else {
                            let created: Vec<PathBuf> =
                                after.difference(&before).cloned().collect();
                            if !created.is_empty() {
                                c.record_undo(UndoOp::Copy { created_paths: created });
                            }
                        }
                        c.ui.refresh_all();
                        c.render();
                    }
                }
            }
            DeferredAction::LaunchNewWindow => {
                if let Ok(exe) = std::env::current_exe() {
                    let _ = Command::new(exe).arg("--new-window").spawn();
                }
            }
            DeferredAction::StartDrag(paths) => {
                start_ole_file_drag(hwnd, &paths);
                if let Ok(mut c) = ctrl_rc.try_borrow_mut() {
                    c.ui.refresh_all();
                    c.render();
                }
            }
            DeferredAction::ShowAcrylicMenu {
                target,
                screen_x,
                screen_y,
            } => {
                let (core, mode) = {
                    let c = ctrl_rc.borrow();
                    (c.core.clone(), c.ui.mode)
                };
                let _ = show_context_menu(hwnd, core, mode, target, screen_x, screen_y);
            }
            DeferredAction::ShowNativeMenu {
                path,
                screen_x,
                screen_y,
            } => {
                show_native_shell_context_menu(hwnd, &path, screen_x, screen_y);
                if let Ok(mut c) = ctrl_rc.try_borrow_mut() {
                    c.ui.refresh_all();
                    c.render();
                }
            }
            DeferredAction::ShowNativeMenuPidl {
                pidl,
                screen_x,
                screen_y,
            } => {
                show_native_shell_context_menu_pidl(hwnd, &pidl, screen_x, screen_y);
                if let Ok(mut c) = ctrl_rc.try_borrow_mut() {
                    c.ui.refresh_active_tab();
                    c.render();
                }
            }
            DeferredAction::EmptyRecycleBin => {
                empty_recycle_bin(hwnd);
                if let Ok(mut c) = ctrl_rc.try_borrow_mut() {
                    c.ui.refresh_active_tab();
                    c.render();
                }
            }
            DeferredAction::RestoreRecycleBinItems(pidls) => {
                restore_recycle_bin_pidls(hwnd, &pidls);
                if let Ok(mut c) = ctrl_rc.try_borrow_mut() {
                    c.ui.refresh_active_tab();
                    c.render();
                }
            }
            DeferredAction::DeleteRecycleBinItems(pidls) => {
                delete_recycle_bin_pidls(hwnd, &pidls);
                if let Ok(mut c) = ctrl_rc.try_borrow_mut() {
                    c.ui.refresh_active_tab();
                    c.render();
                }
            }
            DeferredAction::CloseWindow => {
                if let Ok(mut c) = ctrl_rc.try_borrow_mut() {
                    c.enter_standby();
                }
            }
            DeferredAction::QuitProcess => unsafe {
                let _ = DestroyWindow(hwnd);
            },
            DeferredAction::MinimizeWindow => unsafe {
                let _ = ShowWindow(hwnd, SW_MINIMIZE);
            },
            DeferredAction::ToggleMaximize => unsafe {
                let cmd = if IsZoomed(hwnd).as_bool() {
                    SC_RESTORE
                } else {
                    SC_MAXIMIZE
                };
                DefWindowProcW(hwnd, WM_SYSCOMMAND, WPARAM(cmd as usize), LPARAM(0));
            },
        }
    }
}

fn load_shell_folder_icon(large: bool) -> HICON {
    unsafe {
        // Real Windows 11 File Explorer icon (matches system taskbar Explorer icon)
        let mut h_lg = HICON::default();
        let mut h_sm = HICON::default();
        let extracted = ExtractIconExW(
            w!("C:\\Windows\\explorer.exe"),
            0,
            if large { Some(&mut h_lg) } else { None },
            if large { None } else { Some(&mut h_sm) },
            1,
        );
        let chosen = if large { h_lg } else { h_sm };
        if extracted > 0 && !chosen.is_invalid() {
            return chosen;
        }
    }
    let mut sfi = SHFILEINFOW::default();
    let size_flag = if large {
        SHGFI_LARGEICON
    } else {
        SHGFI_SMALLICON
    };
    unsafe {
        let res = SHGetFileInfoW(
            w!("folder"),
            FILE_ATTRIBUTE_DIRECTORY,
            Some(&mut sfi),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | size_flag | SHGFI_USEFILEATTRIBUTES,
        );
        if res != 0 {
            sfi.hIcon
        } else {
            HICON::default()
        }
    }
}

fn list_dir_entries_set(dir: &Path) -> HashSet<PathBuf> {
    fs::read_dir(dir)
        .ok()
        .map(|rd| rd.flatten().map(|e| e.path()).collect())
        .unwrap_or_default()
}

pub fn run(initial_location: Location, select_file: Option<PathBuf>, start_hidden: bool) -> WinResult<()> {
    unsafe {
        let hinst = GetModuleHandleW(None)?;
        let class_name = w!("WinRustExplorerWindow");

        let icon_lg = load_shell_folder_icon(true);
        let icon_sm = load_shell_folder_icon(false);

        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
            lpfnWndProc: Some(main_wndproc),
            hInstance: hinst.into(),
            hIcon: icon_lg,
            hIconSm: icon_sm,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: class_name,
            ..Default::default()
        };
        RegisterClassExW(&wc);

        // Pure borderless window (no WS_CAPTION / WS_SYSMENU) so DWM never draws a legacy title bar
        // or ghost caption buttons; DWMWCP_ROUND, thickframe resize borders, and HTMAXBUTTON Snap Layouts stay intact.
        let init_dpi = windows::Win32::UI::HiDpi::GetDpiForSystem().max(96) as f32;
        let init_scale = init_dpi / 96.0;
        let init_w = (1180.0 * init_scale).round() as i32;
        let init_h = (720.0 * init_scale).round() as i32;
        let hwnd = CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP,
            class_name,
            w!("Rustplorer"),
            WS_CAPTION | WS_THICKFRAME | WS_MINIMIZEBOX | WS_MAXIMIZEBOX | WS_CLIPCHILDREN,
            120,
            80,
            init_w,
            init_h,
            None,
            None,
            Some(hinst.into()),
            None,
        )?;
        let _ = SetWindowPos(
            hwnd,
            None,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED,
        );

        let controller = Rc::new(RefCell::new(WindowController::new(
            hwnd,
            initial_location,
            select_file,
        )?));
        let raw = Rc::into_raw(controller.clone());
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, raw as isize);

        let drop_target: IDropTarget = ExplorerDropTarget::new(hwnd).into();
        let _ = RegisterDragDrop(hwnd, &drop_target);
        let com_cookie = crate::delegate_com::register_delegate_server(hwnd);

        controller.borrow_mut().render();
        if start_hidden {
            controller.borrow_mut().standby_hidden = true;
            spawn_startup_extras(hwnd);
            spawn_update_check(hwnd, false);
        } else {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetFocus(Some(hwnd));
            spawn_startup_extras(hwnd);
        }

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        crate::delegate_com::revoke_delegate_server(com_cookie);
        let _ = RevokeDragDrop(hwnd);
        if !icon_lg.is_invalid() {
            let _ = DestroyIcon(icon_lg);
        }
        if !icon_sm.is_invalid() {
            let _ = DestroyIcon(icon_sm);
        }
        Ok(())
    }
}

unsafe extern "system" fn main_wndproc(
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

    if msg == WM_NCCALCSIZE {
        if wparam.0 != 0 {
            if IsZoomed(hwnd).as_bool() {
                let dpi = GetDpiForWindow(hwnd).max(96);
                let pad = GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi);
                let fx = GetSystemMetricsForDpi(SM_CXFRAME, dpi) + pad;
                let fy = GetSystemMetricsForDpi(SM_CYFRAME, dpi) + pad;
                let params = &mut *(lparam.0 as *mut NCCALCSIZE_PARAMS);
                params.rgrc[0].left += fx;
                params.rgrc[0].top += fy;
                params.rgrc[0].right -= fx;
                params.rgrc[0].bottom -= fy;
            }
            return LRESULT(0);
        }
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }

    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const RefCell<WindowController>;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }

    if msg == WM_NCDESTROY {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        let _ = Rc::from_raw(ptr);
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }

    let ctrl_rc = Rc::from_raw(ptr);
    let cloned = ctrl_rc.clone();
    std::mem::forget(ctrl_rc);

    let mut deferred = Vec::new();
    let result = match msg {
        WM_NCHITTEST => {
            let sx = (lparam.0 & 0xFFFF) as i16 as i32;
            let sy = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let mut pt = POINT { x: sx, y: sy };
            let _ = ScreenToClient(hwnd, &mut pt);
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);

            let zoomed = IsZoomed(hwnd).as_bool();
            let border = 6i32;
            if !zoomed {
                let left = pt.x < border;
                let right = pt.x >= rc.right - border;
                let top = pt.y < border;
                let bottom = pt.y >= rc.bottom - border;
                if top && left {
                    return LRESULT(HTTOPLEFT as isize);
                } else if top && right {
                    return LRESULT(HTTOPRIGHT as isize);
                } else if bottom && left {
                    return LRESULT(HTBOTTOMLEFT as isize);
                } else if bottom && right {
                    return LRESULT(HTBOTTOMRIGHT as isize);
                } else if left {
                    return LRESULT(HTLEFT as isize);
                } else if right {
                    return LRESULT(HTRIGHT as isize);
                } else if top {
                    return LRESULT(HTTOP as isize);
                } else if bottom {
                    return LRESULT(HTBOTTOM as isize);
                }
            }

            if let Ok(c) = cloned.try_borrow() {
                let x = c.to_dip(pt.x as f32);
                let y = c.to_dip(pt.y as f32);
                match c.ui.hit_test(x, y) {
                    HitTarget::MaximizeBtn => return LRESULT(HTMAXBUTTON as isize),
                    HitTarget::TitleBarDragArea => return LRESULT(HTCAPTION as isize),
                    _ => return LRESULT(HTCLIENT as isize),
                }
            }
            return LRESULT(HTCLIENT as isize);
        }
        WM_NCMOUSEMOVE => {
            if wparam.0 == HTMAXBUTTON as usize {
                if let Ok(mut c) = cloned.try_borrow_mut() {
                    if c.ui.hover != HitTarget::MaximizeBtn {
                        c.ui.hover = HitTarget::MaximizeBtn;
                        c.render();
                    }
                }
            }
            LRESULT(0)
        }
        WM_NCMOUSELEAVE => {
            if let Ok(mut c) = cloned.try_borrow_mut() {
                if c.ui.hover == HitTarget::MaximizeBtn {
                    c.ui.hover = HitTarget::None;
                    c.render();
                }
            }
            LRESULT(0)
        }
        WM_NCLBUTTONDOWN => {
            if wparam.0 == HTMAXBUTTON as usize {
                if let Ok(mut c) = cloned.try_borrow_mut() {
                    c.ui.pressed = Some(HitTarget::MaximizeBtn);
                    c.render();
                }
                return LRESULT(0);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_NCLBUTTONUP => {
            if wparam.0 == HTMAXBUTTON as usize {
                deferred.push(DeferredAction::ToggleMaximize);
                LRESULT(0)
            } else {
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
        }
        WM_SIZE => {
            let size_type = wparam.0 as u32;
            let w = (lparam.0 & 0xFFFF) as u32;
            let h = ((lparam.0 >> 16) & 0xFFFF) as u32;
            if size_type == 1 /* SIZE_MINIMIZED */ || w < 32 || h < 32 {
                return LRESULT(0);
            }
            if let Ok(mut c) = cloned.try_borrow_mut() {
                c.ui.is_maximized = IsZoomed(hwnd).as_bool();
                let _ = c.surface.resize(w, h);
                c.render();
            }
            LRESULT(0)
        }
        WM_DPICHANGED => {
            let new_dpi = (wparam.0 & 0xFFFF) as f32;
            let suggested = &*(lparam.0 as *const RECT);
            if let Ok(mut c) = cloned.try_borrow_mut() {
                c.surface.set_dpi(new_dpi);
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    suggested.left,
                    suggested.top,
                    suggested.right - suggested.left,
                    suggested.bottom - suggested.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
                c.render();
            }
            LRESULT(0)
        }
        WM_ACTIVATE => {
            if (wparam.0 & 0xFFFF) as u32 != WA_INACTIVE {
                if let Ok(mut c) = cloned.try_borrow_mut() {
                    if c.ui.sync_explorer_settings() {
                        c.render();
                    }
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        0x0219 /* WM_DEVICECHANGE */ => {
            if let Ok(mut c) = cloned.try_borrow_mut() {
                c.ui.refresh_all();
                c.render();
            }
            LRESULT(0)
        }
        WM_SETTINGCHANGE => {
            crate::i18n::init_from_system();
            let mode = detect_system_theme();
            refresh_theme(hwnd, mode.is_dark());
            if let Ok(mut c) = cloned.try_borrow_mut() {
                c.ui.update_theme(mode);
                c.ui.refresh_all();
                c.render();
            }
            LRESULT(0)
        }
        WM_PAINT => {
            if let Ok(mut c) = cloned.try_borrow_mut() {
                c.render();
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_MOUSEMOVE => {
            let x = (lparam.0 & 0xFFFF) as i16 as f32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
            if let Ok(mut c) = cloned.try_borrow_mut() {
                c.handle_mouse_move(x, y);
                deferred = c.take_deferred();
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            if let Ok(mut c) = cloned.try_borrow_mut() {
                c.tracking_mouse = false;
                if c.ui.hover != HitTarget::None {
                    c.ui.hover = HitTarget::None;
                    c.render();
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let x = (lparam.0 & 0xFFFF) as i16 as f32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
            if let Ok(mut c) = cloned.try_borrow_mut() {
                c.handle_left_down(x, y);
                deferred = c.take_deferred();
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let x = (lparam.0 & 0xFFFF) as i16 as f32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
            if let Ok(mut c) = cloned.try_borrow_mut() {
                c.handle_left_up(x, y);
                deferred = c.take_deferred();
            }
            LRESULT(0)
        }
        WM_LBUTTONDBLCLK => {
            let x = (lparam.0 & 0xFFFF) as i16 as f32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
            if let Ok(mut c) = cloned.try_borrow_mut() {
                c.handle_double_click(x, y);
                deferred = c.take_deferred();
            }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            let x = (lparam.0 & 0xFFFF) as i16 as f32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
            if let Ok(mut c) = cloned.try_borrow_mut() {
                c.handle_right_up(x, y);
                deferred = c.take_deferred();
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) & 0xFFFF) as i16 as f32;
            if let Ok(mut c) = cloned.try_borrow_mut() {
                if WindowController::key_down(VK_CONTROL.0) {
                    const LADDER: [ViewMode; 8] = [
                        ViewMode::Details,
                        ViewMode::List,
                        ViewMode::SmallIcons,
                        ViewMode::Tiles,
                        ViewMode::Content,
                        ViewMode::MediumIcons,
                        ViewMode::LargeIcons,
                        ViewMode::ExtraLargeIcons,
                    ];
                    let cur = c.ui.tab().view_mode;
                    let idx = LADDER.iter().position(|&m| m == cur).unwrap_or(0) as isize;
                    let next = if delta > 0.0 {
                        (idx + 1).min((LADDER.len() - 1) as isize) as usize
                    } else if delta < 0.0 {
                        (idx - 1).max(0) as usize
                    } else {
                        idx as usize
                    };
                    c.ui.set_view_mode(LADDER[next]);
                    c.render();
                } else {
                    let mut pt = POINT {
                        x: (lparam.0 & 0xFFFF) as i16 as i32,
                        y: ((lparam.0 >> 16) & 0xFFFF) as i16 as i32,
                    };
                    unsafe {
                        let _ = ScreenToClient(hwnd, &mut pt);
                    }
                    let mx = c.to_dip(pt.x as f32);
                    let my = c.to_dip(pt.y as f32);
                    if c.ui.layout.tab_strip.contains(mx, my) {
                        if c.ui.layout.tab_max_first > 0 {
                            if delta > 0.0 {
                                c.ui.tab_first_visible = c.ui.tab_first_visible.saturating_sub(1);
                            } else if delta < 0.0 {
                                c.ui.tab_first_visible = (c.ui.tab_first_visible + 1)
                                    .min(c.ui.layout.tab_max_first);
                            }
                            c.render();
                        }
                    } else if c.ui.layout.sidebar_rect.contains(mx, my) {
                        let step = -delta * 0.45;
                        let max_sb = (c.ui.layout.sidebar_content_h
                            - c.ui.layout.sidebar_rect.h
                            + 16.0)
                            .max(0.0);
                        c.ui.sidebar_scroll_y = (c.ui.sidebar_scroll_y + step).clamp(0.0, max_sb);
                        c.render();
                    } else if c.ui.layout.pane2_rect.w > 0.0
                        && c.ui.layout.pane2_rect.contains(mx, my)
                    {
                        let step = -delta * 0.75;
                        let max_p2 = c.ui.layout.pane2_max_scroll;
                        c.ui.secondary_tab.scroll_y =
                            (c.ui.secondary_tab.scroll_y + step).clamp(0.0, max_p2);
                        c.render();
                    } else {
                        let step = -delta * 0.75;
                        let max_s = c.ui.layout.max_scroll;
                        let tab = c.ui.tab_mut();
                        tab.target_scroll_y = (tab.target_scroll_y + step).clamp(0.0, max_s);
                        c.ensure_scroll_timer();
                    }
                }
            }
            LRESULT(0)
        }
        WM_XBUTTONUP => {
            let xbutton = ((wparam.0 >> 16) & 0xFFFF) as u16;
            if let Ok(mut c) = cloned.try_borrow_mut() {
                if xbutton == 1 {
                    c.ui.go_back_active();
                    c.maybe_scan_network();
                } else if xbutton == 2 {
                    c.ui.go_forward_active();
                    c.maybe_scan_network();
                }
                c.render();
            }
            LRESULT(1)
        }
        WM_KEYDOWN => {
            let mut handled = false;
            if let Ok(mut c) = cloned.try_borrow_mut() {
                handled = c.handle_key_down(wparam.0 as u16, false);
                deferred = c.take_deferred();
            }
            if handled {
                LRESULT(0)
            } else {
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
        }
        WM_SYSKEYDOWN => {
            let mut handled = false;
            if let Ok(mut c) = cloned.try_borrow_mut() {
                handled = c.handle_key_down(wparam.0 as u16, true);
                deferred = c.take_deferred();
            }
            if handled {
                LRESULT(0)
            } else {
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
        }
        WM_SYSCHAR => LRESULT(0), // Suppress Windows beep on Alt+* shortcuts
        WM_CHAR => {
            if let Some(ch) = char::from_u32(wparam.0 as u32) {
                if let Ok(mut c) = cloned.try_borrow_mut() {
                    c.handle_char(ch);
                }
            }
            LRESULT(0)
        }
        WM_TIMER => {
            if wparam.0 == TIMER_SCROLL {
                if let Ok(mut c) = cloned.try_borrow_mut() {
                    let moving = c.ui.tick_scroll();
                    c.render();
                    if !moving {
                        c.scroll_timer_active = false;
                        let _ = windows::Win32::UI::WindowsAndMessaging::KillTimer(
                            Some(hwnd),
                            TIMER_SCROLL,
                        );
                    }
                }
            } else if wparam.0 == TIMER_CARET {
                if let Ok(mut c) = cloned.try_borrow_mut() {
                    let changed = match c.ui.focused_input {
                        FocusedInput::AddressBar => {
                            c.ui.address_input.caret_visible = !c.ui.address_input.caret_visible;
                            true
                        }
                        FocusedInput::SearchBox => {
                            c.ui.search_input.caret_visible = !c.ui.search_input.caret_visible;
                            true
                        }
                        FocusedInput::RenameBox | FocusedInput::TagRenameBox => {
                            c.ui.rename_input.caret_visible = !c.ui.rename_input.caret_visible;
                            true
                        }
                        FocusedInput::None => false,
                    };
                    if changed {
                        c.render();
                    }
                }
            } else if wparam.0 == TIMER_UPDATE_MSG {
                let _ = windows::Win32::UI::WindowsAndMessaging::KillTimer(
                    Some(hwnd),
                    TIMER_UPDATE_MSG,
                );
                if let Ok(mut c) = cloned.try_borrow_mut() {
                    if c.ui.update_ready_version.is_none() && !c.ui.update_checking {
                        c.ui.update_status_msg = None;
                        c.render();
                    }
                }
            }
            LRESULT(0)
        }
        WM_EXPLORER_DRAG_OVER => {
            if lparam.0 != 0 {
                let payload = *Box::from_raw(lparam.0 as *mut DragHoverPayload);
                if let Ok(mut c) = cloned.try_borrow_mut() {
                    c.handle_drag_over(payload);
                }
            }
            LRESULT(0)
        }
        WM_EXPLORER_DRAG_LEAVE => {
            if let Ok(mut c) = cloned.try_borrow_mut() {
                c.drag_hover_tab = None;
                if c.ui.drag_overlay.take().is_some() {
                    c.render();
                }
            }
            LRESULT(0)
        }
        WM_EXPLORER_DROP_FILES => {
            if lparam.0 != 0 {
                let payload = *Box::from_raw(lparam.0 as *mut DropPayload);
                if let Ok(mut c) = cloned.try_borrow_mut() {
                    c.handle_drop_payload(payload);
                    deferred = c.take_deferred();
                }
            }
            LRESULT(0)
        }
        WM_NETWORK_DISCOVERY_DONE => {
            if lparam.0 != 0 {
                let snap = *Box::from_raw(lparam.0 as *mut NetworkSnapshot);
                if let Ok(mut c) = cloned.try_borrow_mut() {
                    c.ui.network_items = snap.items;
                    c.ui.network_has_discovered_computers = snap.has_computers;
                    c.ui.network_scanning = false;
                    c.render();
                }
            }
            LRESULT(0)
        }
        WM_DIR_CHANGED => {
            if let Ok(mut c) = cloned.try_borrow_mut() {
                if c.ui.focused_input != FocusedInput::RenameBox && !c.ui.search_in_progress {
                    c.surface.clear_icon_cache();
                    let s = c.ui.explorer_settings;
                    c.ui.tab_mut().refresh(s);
                    c.ui.folder_sizes.clear();
                    c.render();
                }
            }
            LRESULT(0)
        }
        WM_ASYNC_SCAN_DONE => {
            if lparam.0 != 0 {
                let res = *Box::from_raw(lparam.0 as *mut AsyncScanResult);
                if let Ok(mut c) = cloned.try_borrow_mut() {
                    if res.generation == c.ui.search_generation {
                        c.ui.tab_mut().entries = res.entries;
                        c.ui.search_in_progress = false;
                        c.ui.search_used_everything = res.used_everything;
                        c.render();
                    }
                }
            }
            LRESULT(0)
        }
        WM_HASH_DONE => {
            if lparam.0 != 0 {
                let hashes = *Box::from_raw(lparam.0 as *mut FileHashes);
                if let Ok(mut c) = cloned.try_borrow_mut() {
                    if c.ui.hashing_path.as_ref() == Some(&hashes.path) {
                        c.ui.hashing_path = None;
                    }
                    c.ui.file_hashes.insert(hashes.path.clone(), hashes);
                    c.render();
                }
            }
            LRESULT(0)
        }
        WM_FOLDER_SIZE_DONE => {
            if lparam.0 != 0 {
                let info = *Box::from_raw(lparam.0 as *mut FolderSizeInfo);
                if let Ok(mut c) = cloned.try_borrow_mut() {
                    if c.ui.pending_folder_size.as_ref() == Some(&info.path) {
                        c.ui.pending_folder_size = None;
                    }
                    c.ui.folder_sizes.insert(info.path.clone(), info);
                    c.render();
                }
            }
            LRESULT(0)
        }
        WM_STARTUP_EXTRAS_DONE => {
            if lparam.0 != 0 {
                let extras = *Box::from_raw(lparam.0 as *mut StartupExtras);
                if let Ok(mut c) = cloned.try_borrow_mut() {
                    if c.ui.drives.is_empty() {
                        c.ui.drives = extras.drives;
                    }
                    c.ui.portable_devices = extras.portable_devices;
                    if !extras.new_templates.is_empty() {
                        c.ui.new_templates = extras.new_templates;
                    }
                    c.render();
                }
            }
            LRESULT(0)
        }
        WM_UPDATE_CHECK_DONE => {
            if lparam.0 != 0 {
                let outcome = *Box::from_raw(lparam.0 as *mut UpdateCheckOutcome);
                if let Ok(mut c) = cloned.try_borrow_mut() {
                    match outcome {
                        UpdateCheckOutcome::Ready {
                            version,
                            staged_dir,
                            manual,
                        } => {
                            c.ui.update_checking = false;
                            c.ui.update_ready_version = Some(version.clone());
                            c.ui.update_status_msg = Some(format!(
                                "{} (v{})",
                                crate::i18n::t("Update ready"),
                                version
                            ));
                            c.pending_update = Some((version.clone(), staged_dir));
                            if !c.standby_hidden || manual {
                                c.update_prompted = true;
                                c.ui.update_dialog_version = Some(version);
                            }
                            c.render();
                        }
                        UpdateCheckOutcome::UpToDate { current, manual } => {
                            c.ui.update_checking = false;
                            if manual {
                                c.ui.update_status_msg = Some(format!(
                                    "{} (v{})",
                                    crate::i18n::t("Up to date"),
                                    current
                                ));
                                let _ = SetTimer(Some(hwnd), TIMER_UPDATE_MSG, 5000, None);
                                c.render();
                            }
                        }
                        UpdateCheckOutcome::Failed { manual } => {
                            c.ui.update_checking = false;
                            if manual {
                                c.ui.update_status_msg =
                                    Some(crate::i18n::t("Update check failed").to_string());
                                let _ = SetTimer(Some(hwnd), TIMER_UPDATE_MSG, 5000, None);
                                c.render();
                            }
                        }
                    }
                }
            }
            LRESULT(0)
        }
        WM_CONTEXT_MENU_ACTION => {
            if lparam.0 != 0 {
                let res = *Box::from_raw(lparam.0 as *mut ContextMenuResult);
                if let Ok(mut c) = cloned.try_borrow_mut() {
                    c.handle_context_menu_result(res);
                    deferred = c.take_deferred();
                }
            }
            LRESULT(0)
        }
        crate::delegate_com::WM_DELEGATE_OPEN => {
            if lparam.0 != 0 {
                let path = *Box::from_raw(lparam.0 as *mut String);
                let trimmed = path.trim_matches(|c| c == '\r' || c == '\n' || c == '"');
                let lower = trimmed.to_ascii_lowercase();
                // Pass through unknown system virtual shell CLSIDs (e.g. Control Panel, Fonts) to explorer.exe
                if (lower.starts_with("::{") || lower.starts_with("shell:::{"))
                    && !lower.contains("20d04fe0-3aea-1069-a2d8-08002b30309d")
                    && !lower.contains("f02c1a0d-be21-4350-88b0-7367fc96ef3c")
                    && !lower.contains("e88865ea-0e1c-4e20-9aa6-edcd0212c87c")
                    && !lower.contains("f874310e-b6b7-47dc-bc84-b9e6b38f5903")
                    && !lower.contains("52205fd8-5dfb-447d-801a-d0b52f2e83e1")
                    && !lower.contains("645ff040-5081-101b-9f08-00aa002f954e")
                {
                    let _ = std::process::Command::new("explorer.exe")
                        .arg(trimmed)
                        .spawn();
                    return LRESULT(0);
                }
                let parts: Vec<String> = if trimmed.is_empty() {
                    Vec::new()
                } else {
                    vec![trimmed.to_string()]
                };
                let (loc, sel) = crate::parse_open_args(&parts);
                if let Ok(mut c) = cloned.try_borrow_mut() {
                    c.wake_from_ipc(loc, sel);
                }
            }
            LRESULT(0)
        }
        WM_COPYDATA => {
            if lparam.0 != 0 {
                let cds = &*(lparam.0 as *const COPYDATASTRUCT);
                if cds.dwData == crate::IPC_MAGIC_QUIT {
                    if let Some(base) = std::env::var_os("LOCALAPPDATA") {
                        let dir = std::path::PathBuf::from(base).join("Rustplorer");
                        let last_file = dir.join("last_visible_dir.txt");
                        if let Ok(c) = cloned.try_borrow() {
                            if !c.standby_hidden {
                                let loc_str = match &c.ui.tab().location {
                                    Location::Directory(p) => p.to_string_lossy().into_owned(),
                                    Location::ThisPc => "shell:::{20D04FE0-3AEA-1069-A2D8-08002B30309D}".to_string(),
                                    Location::Home => "shell:::{f874310e-b6b7-47dc-bc84-b9e6b38f5903}".to_string(),
                                    Location::Gallery => "shell:::{e88865ea-0e1c-4e20-9aa6-edcd0212c87c}".to_string(),
                                    Location::Network => "shell:::{F02C1A0D-BE21-4350-88B0-7367FC96EF3C}".to_string(),
                                    Location::NetworkHost(h) => format!("\\\\{}", h),
                                    Location::Tag(_) => "shell:::{f874310e-b6b7-47dc-bc84-b9e6b38f5903}".to_string(),
                                    Location::ShellFolder { .. } => "shell:::{20D04FE0-3AEA-1069-A2D8-08002B30309D}".to_string(),
                                };
                                let _ = std::fs::create_dir_all(&dir);
                                let _ = std::fs::write(&last_file, loc_str);
                            } else {
                                let _ = std::fs::remove_file(&last_file);
                            }
                        }
                    }
                    let _ = DestroyWindow(hwnd);
                    return LRESULT(1);
                }
                if cds.dwData == crate::IPC_MAGIC_OPEN {
                    let raw = if cds.cbData > 0 && !cds.lpData.is_null() {
                        let slice = std::slice::from_raw_parts(
                            cds.lpData as *const u8,
                            cds.cbData as usize,
                        );
                        String::from_utf8_lossy(slice).to_string()
                    } else {
                        String::new()
                    };
                    let parts: Vec<String> = raw
                        .lines()
                        .map(|s| s.to_string())
                        .filter(|s| !s.is_empty())
                        .collect();
                    let (loc, sel) = crate::parse_open_args(&parts);
                    if let Ok(mut c) = cloned.try_borrow_mut() {
                        c.wake_from_ipc(loc, sel);
                    }
                    return LRESULT(1);
                }
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            if let Ok(mut c) = cloned.try_borrow_mut() {
                c.enter_standby();
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    };

    if !deferred.is_empty() {
        execute_deferred(&cloned, hwnd, deferred);
    }

    result
}
