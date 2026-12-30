use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Instant;

use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;

use crate::background::{detect_git_branch, FileHashes, FolderSizeInfo};
use crate::dwm::{
    read_explorer_settings, with_alpha, write_explorer_show_hidden, ExplorerSettings,
    FluentPalette, ThemeMode,
};
use crate::i18n::{is_tr, t};
use crate::fs_engine::{
    date_group_bucket, detect_cloud_providers, detect_onedrive_path,
    enumerate_drives, enumerate_portable_devices, fold_search_text, format_size_exact,
    is_downloads_dir, is_video_file_ext, list_directory, list_gallery_images,
    list_tagged_entries, load_folder_views, load_quick_access, location_view_key,
    save_folder_views, save_quick_access,
    list_network_host_shares, list_shell_folder, list_subdirectories, path_breadcrumbs,
    query_media_details, sort_entries, sort_entries_grouped, CloudProvider, DriveInfo, FileEntry,
    FilterMode, TagStore,
    Location, MediaDetails, NetworkCategory, NetworkItem, NewTemplate, PortableDevice,
    QuickAccessItem, SearchOptions, SortColumn, SortOrder, ViewMode,
};
use crate::renderer::{GraphicsCore, TextStyle, WindowSurface};
use crate::shell_integration::has_clipboard_files;

pub const TAB_BAR_H: f32 = 38.0;
pub const NAV_BAR_H: f32 = 44.0;
pub const CMD_BAR_H: f32 = 42.0;
pub const STATUS_BAR_H: f32 = 28.0;
pub const HEADER_H: f32 = 30.0;
pub const ROW_H: f32 = 32.0;
pub const CAPTION_BTN_W: f32 = 46.0;
pub const DETAILS_PANE_W: f32 = 276.0;

// Segoe Fluent Icons codepoints
pub mod glyph {
    pub const BACK: &str = "\u{E72B}";
    pub const FORWARD: &str = "\u{E72A}";
    pub const UP: &str = "\u{E74A}";
    pub const REFRESH: &str = "\u{E72C}";
    pub const SEARCH: &str = "\u{E721}";
    pub const CLEAR: &str = "\u{E711}";
    pub const ADD: &str = "\u{E710}";
    pub const CHEVRON_DOWN: &str = "\u{E70D}";
    pub const CHEVRON_UP: &str = "\u{E70E}";
    pub const CHEVRON_RIGHT: &str = "\u{E76C}";
    pub const FOLDER: &str = "\u{E8B7}";
    pub const CLOUD: &str = "\u{E753}";
    pub const CUT: &str = "\u{E8C6}";
    pub const COPY: &str = "\u{E8C8}";
    pub const PASTE: &str = "\u{E77F}";
    pub const RENAME: &str = "\u{E8AC}";
    pub const SHARE: &str = "\u{E72D}";
    pub const DELETE: &str = "\u{E74D}";
    pub const SORT: &str = "\u{E8CB}";
    pub const VIEW: &str = "\u{E8A9}";
    pub const FILTER: &str = "\u{E71C}";
    pub const LIST_VIEW: &str = "\u{E8FD}";
    pub const GRID_VIEW: &str = "\u{F0E2}";
    pub const MINIMIZE: &str = "\u{E921}";
    pub const MAXIMIZE: &str = "\u{E922}";
    pub const RESTORE: &str = "\u{E923}";
    pub const CLOSE: &str = "\u{E8BB}";
    pub const PIN: &str = "\u{E718}";
    pub const CHECK: &str = "\u{E73E}";
    pub const DOCUMENT: &str = "\u{E8A5}";
    pub const DETAILS_PANE: &str = "\u{E8A1}";
    pub const SETTINGS: &str = "\u{E713}";
    pub const INFO: &str = "\u{E946}";
    pub const MAP_DRIVE: &str = "\u{E8CE}";
    pub const DISCONNECT: &str = "\u{E8CD}";
    pub const LINK: &str = "\u{E71B}";
    pub const MORE: &str = "\u{E712}";
    pub const STAR: &str = "\u{E734}";
    pub const STAR_FILLED: &str = "\u{E735}";
    pub const OPEN_WITH: &str = "\u{E7AC}";
    pub const TERMINAL: &str = "\u{E756}";
    pub const ZIP: &str = "\u{F012}";
    pub const NEW_WINDOW: &str = "\u{E8A7}";
    pub const FORMAT: &str = "\u{EDA2}";
    pub const EJECT: &str = "\u{F847}";
    pub const SPLIT_PANE: &str = "\u{E78B}";
    pub const EXTRACT: &str = "\u{E8DE}";
    pub const CODE: &str = "\u{E943}";
    pub const HASH: &str = "\u{E8D7}";
    pub const SHIELD: &str = "\u{EA18}";
    pub const UNDO: &str = "\u{E7A7}";
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    #[inline]
    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }

    #[inline]
    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    #[inline]
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }

    #[inline]
    pub fn to_d2d(self) -> D2D_RECT_F {
        D2D_RECT_F {
            left: self.x,
            top: self.y,
            right: self.x + self.w,
            bottom: self.y + self.h,
        }
    }

    pub fn from_points(x1: f32, y1: f32, x2: f32, y2: f32) -> Self {
        let min_x = x1.min(x2);
        let min_y = y1.min(y2);
        Self {
            x: min_x,
            y: min_y,
            w: (x2 - x1).abs(),
            h: (y2 - y1).abs(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SidebarKey {
    Home,
    Gallery,
    QuickAccessItem(usize),
    OneDrive,
    CloudProvider(usize),
    ThisPc,
    Drive(usize),
    TreeFolder { path: PathBuf, depth: u8 },
    PortableDevice(usize),
    Network,
    TagDot(u32),
    TagAdd,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PopoverCheckStyle {
    None,
    RadioDot,
    Checkmark,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolbarAction {
    New,
    Cut,
    Copy,
    Paste,
    Rename,
    Share,
    Delete,
    Sort,
    View,
    Filter,
    EmptyRecycleBin,
    RestoreRecycleBin,
    More,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropdownKind {
    None,
    NewMenu,
    SortMenu,
    ViewMenu,
    FilterMenu,
    MoreMenu,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusedInput {
    None,
    AddressBar,
    SearchBox,
    RenameBox,
    TagRenameBox,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PopoverItemAction {
    NewFromTemplate(usize),
    SortBy(SortColumn),
    SortOrder(SortOrder),
    ToggleGroupByDate,
    SetView(ViewMode),
    ToggleShowHidden,
    ToggleFileExtensions,
    ToggleSuperHidden,
    ToggleDetailsPane,
    SetFilter(FilterMode),
    SelectAll,
    SelectNone,
    InvertSelection,
    MapNetworkDrive,
    DisconnectNetworkDrive,
    Properties,
    FolderOptions,
    QuitCompletely,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HitTarget {
    None,
    // Caption & tabs
    MinimizeBtn,
    MaximizeBtn,
    CloseBtn,
    Tab(usize),
    TabClose(usize),
    NewTabBtn,
    TitleBarDragArea,
    // Navigation row
    NavBack,
    NavForward,
    NavUp,
    NavRefresh,
    BreadcrumbSegment(usize),
    AddressBarEmpty,
    SearchBox,
    SearchClear,
    // Command bar
    Toolbar(ToolbarAction),
    DualPaneToggle,
    DetailsPaneToggle,
    // Dual pane
    DualSplitter,
    Pane2Up,
    Pane2Item(usize),
    Pane2Area,
    // Details pane actions
    DetailsComputeHash,
    DetailsCopyHash(usize),
    // Quick Look overlay
    QuickLookClose,
    QuickLookBackdrop,
    // Sidebar
    SidebarSplitter,
    SidebarThisPcChevron,
    SidebarChevron(PathBuf),
    Sidebar(SidebarKey),
    // Content area
    ColHeader(SortColumn),
    ColResize(usize),
    FileItem(usize),
    DriveCard(usize),
    PortableDeviceCard(usize),
    HomeQuickCard(usize),
    HomeFavoriteRow(usize),
    HomeSharedRow(usize),
    SearchOptSubfolders,
    SearchOptSystem,
    SearchOptKind,
    SearchOptSize,
    SearchOptDate,
    NetworkCard(usize),
    NetworkBannerAction,
    NetworkBannerDismiss,
    NetworkMapDrive,
    NetworkDisconnectDrive,
    NetworkAddLocation,
    NetworkConnectUnc,
    NetworkSharingCenter,
    ScrollbarThumb,
    ScrollbarTrack,
    ContentEmpty,
    // Status bar
    StatusDetailsBtn,
    StatusGridBtn,
    StatusUpdateBtn,
    StatusRestoreBtn,
    UpdateDialogInstall,
    UpdateDialogLater,
    UpdateDialogBackdrop,
    RestoreDialogConfirm,
    RestoreDialogCancel,
    RestoreDialogBackdrop,
    // In-window popover
    PopoverItem(usize),
}

#[derive(Debug, Clone)]
pub struct TextInputState {
    pub text: String,
    pub cursor: usize,
    pub sel_anchor: Option<usize>,
    pub caret_visible: bool,
}

impl TextInputState {
    pub fn new(initial: impl Into<String>) -> Self {
        let text = initial.into();
        let len = text.chars().count();
        Self {
            text,
            cursor: len,
            sel_anchor: None,
            caret_visible: true,
        }
    }

    pub fn select_all(&mut self) {
        let len = self.text.chars().count();
        self.sel_anchor = Some(0);
        self.cursor = len;
        self.caret_visible = true;
    }

    pub fn select_filename_stem(&mut self, is_dir: bool) {
        let len = self.text.chars().count();
        let stem_end = if is_dir {
            len
        } else {
            self.text
                .rfind('.')
                .filter(|&dot| dot > 0)
                .map(|dot| self.text[..dot].chars().count())
                .unwrap_or(len)
        };
        self.sel_anchor = Some(0);
        self.cursor = stem_end;
        self.caret_visible = true;
    }

    fn sel_range(&self) -> Option<(usize, usize)> {
        self.sel_anchor.and_then(|a| {
            if a == self.cursor {
                None
            } else {
                Some((a.min(self.cursor), a.max(self.cursor)))
            }
        })
    }

    pub fn selected_text(&self) -> Option<String> {
        let (s, e) = self.sel_range()?;
        Some(self.text.chars().skip(s).take(e - s).collect())
    }

    pub fn delete_selection(&mut self) -> bool {
        if let Some((s, e)) = self.sel_range() {
            let before: String = self.text.chars().take(s).collect();
            let after: String = self.text.chars().skip(e).collect();
            self.text = format!("{}{}", before, after);
            self.cursor = s;
            self.sel_anchor = None;
            self.caret_visible = true;
            return true;
        }
        false
    }

    pub fn insert_str(&mut self, s: &str) {
        self.delete_selection();
        let before: String = self.text.chars().take(self.cursor).collect();
        let after: String = self.text.chars().skip(self.cursor).collect();
        let added = s.chars().count();
        self.text = format!("{}{}{}", before, s, after);
        self.cursor += added;
        self.sel_anchor = None;
        self.caret_visible = true;
    }

    pub fn backspace(&mut self) {
        if self.delete_selection() {
            return;
        }
        if self.cursor > 0 {
            let before: String = self.text.chars().take(self.cursor - 1).collect();
            let after: String = self.text.chars().skip(self.cursor).collect();
            self.text = format!("{}{}", before, after);
            self.cursor -= 1;
            self.caret_visible = true;
        }
    }

    pub fn delete_forward(&mut self) {
        if self.delete_selection() {
            return;
        }
        let len = self.text.chars().count();
        if self.cursor < len {
            let before: String = self.text.chars().take(self.cursor).collect();
            let after: String = self.text.chars().skip(self.cursor + 1).collect();
            self.text = format!("{}{}", before, after);
            self.caret_visible = true;
        }
    }

    pub fn move_left(&mut self, shift: bool) {
        if shift && self.sel_anchor.is_none() {
            self.sel_anchor = Some(self.cursor);
        } else if !shift {
            if let Some((s, _)) = self.sel_range() {
                self.cursor = s;
                self.sel_anchor = None;
                self.caret_visible = true;
                return;
            }
            self.sel_anchor = None;
        }
        if self.cursor > 0 {
            self.cursor -= 1;
        }
        self.caret_visible = true;
    }

    pub fn move_right(&mut self, shift: bool) {
        let len = self.text.chars().count();
        if shift && self.sel_anchor.is_none() {
            self.sel_anchor = Some(self.cursor);
        } else if !shift {
            if let Some((_, e)) = self.sel_range() {
                self.cursor = e;
                self.sel_anchor = None;
                self.caret_visible = true;
                return;
            }
            self.sel_anchor = None;
        }
        if self.cursor < len {
            self.cursor += 1;
        }
        self.caret_visible = true;
    }

    pub fn move_home(&mut self, shift: bool) {
        if shift && self.sel_anchor.is_none() {
            self.sel_anchor = Some(self.cursor);
        } else if !shift {
            self.sel_anchor = None;
        }
        self.cursor = 0;
        self.caret_visible = true;
    }

    pub fn move_end(&mut self, shift: bool) {
        let len = self.text.chars().count();
        if shift && self.sel_anchor.is_none() {
            self.sel_anchor = Some(self.cursor);
        } else if !shift {
            self.sel_anchor = None;
        }
        self.cursor = len;
        self.caret_visible = true;
    }
}

pub struct TabState {
    pub location: Location,
    pub title: String,
    pub history: Vec<Location>,
    pub history_idx: usize,
    pub entries: Vec<FileEntry>,
    pub selected: HashSet<usize>,
    pub focused_idx: Option<usize>,
    pub anchor_idx: Option<usize>,
    pub scroll_y: f32,
    pub target_scroll_y: f32,
    pub search_query: String,
    pub search_opts: SearchOptions,
    pub sort_col: SortColumn,
    pub sort_order: SortOrder,
    pub group_by_date: bool,
    pub view_mode: ViewMode,
    pub filter_mode: FilterMode,
}

impl TabState {
    pub fn new(
        location: Location,
        settings: ExplorerSettings,
        folder_views: &HashMap<String, ViewMode>,
    ) -> Self {
        let title = location.display_title();
        let is_gallery = matches!(location, Location::Gallery);
        let is_dl = matches!(&location, Location::Directory(d) if is_downloads_dir(d));
        let saved_view = location_view_key(&location).and_then(|k| folder_views.get(&k).copied());
        let (sort_col, sort_order, default_view, group_by_date) = if is_gallery {
            (SortColumn::DateModified, SortOrder::Descending, ViewMode::LargeIcons, false)
        } else if matches!(location, Location::ThisPc) {
            (SortColumn::Name, SortOrder::Ascending, ViewMode::Tiles, false)
        } else if is_dl {
            (SortColumn::DateModified, SortOrder::Descending, ViewMode::Details, true)
        } else {
            (SortColumn::Name, SortOrder::Ascending, ViewMode::Details, false)
        };
        let view_mode = saved_view.unwrap_or(default_view);
        let search_opts = SearchOptions::default();
        let mut entries = match &location {
            Location::Directory(dir) => list_directory(
                dir,
                settings,
                "",
                &search_opts,
                FilterMode::All,
                sort_col,
                sort_order,
            ),
            Location::Gallery => list_gallery_images(settings.show_hidden, "", sort_col, sort_order),
            Location::NetworkHost(host) => list_network_host_shares(
                host,
                settings.show_hidden,
                "",
                sort_col,
                sort_order,
            ),
            Location::ShellFolder { pidl_bytes, .. } => {
                list_shell_folder(pidl_bytes, "", sort_col, sort_order)
            }
            _ => Vec::new(),
        };
        if group_by_date {
            sort_entries_grouped(&mut entries, sort_col, sort_order);
        }
        Self {
            title,
            history: vec![location.clone()],
            history_idx: 0,
            location,
            entries,
            selected: HashSet::new(),
            focused_idx: None,
            anchor_idx: None,
            scroll_y: 0.0,
            target_scroll_y: 0.0,
            search_query: String::new(),
            search_opts,
            sort_col,
            sort_order,
            group_by_date,
            view_mode,
            filter_mode: FilterMode::All,
        }
    }

    pub fn refresh(&mut self, settings: ExplorerSettings) {
        self.title = self.location.display_title();
        self.entries = match &self.location {
            Location::Directory(dir) => list_directory(
                dir,
                settings,
                &self.search_query,
                &self.search_opts,
                self.filter_mode,
                self.sort_col,
                self.sort_order,
            ),
            Location::Gallery => list_gallery_images(
                settings.show_hidden,
                &self.search_query,
                self.sort_col,
                self.sort_order,
            ),
            Location::NetworkHost(host) => list_network_host_shares(
                host,
                settings.show_hidden,
                &self.search_query,
                self.sort_col,
                self.sort_order,
            ),
            Location::ShellFolder { pidl_bytes, .. } => list_shell_folder(
                pidl_bytes,
                &self.search_query,
                self.sort_col,
                self.sort_order,
            ),
            _ => Vec::new(),
        };
        if self.group_by_date && matches!(self.location, Location::Directory(_) | Location::Gallery) {
            sort_entries_grouped(&mut self.entries, self.sort_col, self.sort_order);
        }
        self.selected.retain(|&i| i < self.entries.len());
        if let Some(f) = self.focused_idx {
            if f >= self.entries.len() {
                self.focused_idx = None;
            }
        }
    }

    pub fn navigate(
        &mut self,
        location: Location,
        push_history: bool,
        settings: ExplorerSettings,
        folder_views: &HashMap<String, ViewMode>,
    ) {
        if push_history {
            // Avoid pushing duplicate consecutive history entry
            if self.history.get(self.history_idx) == Some(&location) {
                return;
            }
            self.history.truncate(self.history_idx + 1);
            self.history.push(location.clone());
            self.history_idx = self.history.len() - 1;
        }
        let saved_view = location_view_key(&location).and_then(|k| folder_views.get(&k).copied());
        if matches!(location, Location::Gallery) {
            self.view_mode = saved_view.unwrap_or(ViewMode::LargeIcons);
            self.sort_col = SortColumn::DateModified;
            self.sort_order = SortOrder::Descending;
            self.group_by_date = false;
        } else if matches!(location, Location::ThisPc) {
            self.view_mode = saved_view.unwrap_or(ViewMode::Tiles);
            self.sort_col = SortColumn::Name;
            self.sort_order = SortOrder::Ascending;
            self.group_by_date = false;
        } else if matches!(&location, Location::Directory(d) if is_downloads_dir(d)) {
            self.view_mode = saved_view.unwrap_or(ViewMode::Details);
            self.sort_col = SortColumn::DateModified;
            self.sort_order = SortOrder::Descending;
            self.group_by_date = true;
        } else {
            self.view_mode = saved_view.unwrap_or(ViewMode::Details);
            self.sort_col = SortColumn::Name;
            self.sort_order = SortOrder::Ascending;
            self.group_by_date = false;
        }
        self.location = location;
        self.search_query.clear();
        self.search_opts = SearchOptions::default();
        self.selected.clear();
        self.focused_idx = None;
        self.anchor_idx = None;
        self.scroll_y = 0.0;
        self.target_scroll_y = 0.0;
        self.refresh(settings);
    }

    pub fn can_go_back(&self) -> bool {
        self.history_idx > 0
    }

    pub fn can_go_forward(&self) -> bool {
        self.history_idx + 1 < self.history.len()
    }

    pub fn go_back(
        &mut self,
        settings: ExplorerSettings,
        folder_views: &HashMap<String, ViewMode>,
    ) -> bool {
        if self.can_go_back() {
            self.history_idx -= 1;
            let loc = self.history[self.history_idx].clone();
            self.navigate(loc, false, settings, folder_views);
            return true;
        }
        false
    }

    pub fn go_forward(
        &mut self,
        settings: ExplorerSettings,
        folder_views: &HashMap<String, ViewMode>,
    ) -> bool {
        if self.can_go_forward() {
            self.history_idx += 1;
            let loc = self.history[self.history_idx].clone();
            self.navigate(loc, false, settings, folder_views);
            return true;
        }
        false
    }

    pub fn selected_paths(&self) -> Vec<PathBuf> {
        let mut indices: Vec<usize> = self.selected.iter().copied().collect();
        indices.sort_unstable();
        indices
            .into_iter()
            .filter_map(|i| self.entries.get(i).map(|e| e.path.clone()))
            .collect()
    }
}

pub struct PopoverRow {
    pub rect: Rect,
    pub label: String,
    pub glyph: &'static str,
    pub icon_key: Option<String>,
    pub checked: bool,
    pub check_style: PopoverCheckStyle,
    pub action: PopoverItemAction,
}

#[derive(Default)]
pub struct LayoutCache {
    pub width: f32,
    pub min_btn: Rect,
    pub max_btn: Rect,
    pub close_btn: Rect,
    pub tabs: Vec<(Rect, Rect)>,
    pub tab_viewport: Rect,
    pub tab_max_first: usize,
    pub tab_step_w: f32,
    pub new_tab_btn: Rect,
    pub tab_strip: Rect,
    pub nav_back: Rect,
    pub nav_forward: Rect,
    pub nav_up: Rect,
    pub nav_refresh: Rect,
    pub address_bar: Rect,
    pub breadcrumbs: Vec<(Rect, String, Location)>,
    pub search_box: Rect,
    pub search_clear: Rect,
    pub toolbar: Vec<(Rect, ToolbarAction, bool)>,
    pub dual_btn: Rect,
    pub details_btn: Rect,
    pub details_hash_btn: Rect,
    pub details_hash_rows: Vec<(Rect, String, &'static str)>,
    pub quick_look_rect: Rect,
    pub quick_look_close: Rect,
    pub pane2_rect: Rect,
    pub dual_splitter: Rect,
    pub pane2_header: Rect,
    pub pane2_up_btn: Rect,
    pub pane2_viewport: Rect,
    pub pane2_items: Vec<(usize, Rect)>,
    pub pane2_max_scroll: f32,
    pub sidebar_rect: Rect,
    pub sidebar_splitter: Rect,
    pub sidebar_items: Vec<(Rect, SidebarKey)>,
    pub sidebar_chevrons: Vec<(Rect, HitTarget)>,
    pub sidebar_content_h: f32,
    pub content_card: Rect,
    pub details_pane_rect: Rect,
    pub header_rect: Rect,
    pub header_cols: Vec<(Rect, SortColumn, &'static str)>,
    pub col_resizers: Vec<(Rect, usize)>,
    pub list_viewport: Rect,
    pub grid_cols: usize,
    pub scrollbar_track: Rect,
    pub scrollbar_thumb: Rect,
    pub max_scroll: f32,
    pub item_rects: Vec<(usize, Rect)>,
    pub group_headers: Vec<(f32, String, usize)>,
    pub drive_cards: Vec<(usize, Rect)>,
    pub portable_cards: Vec<(usize, Rect)>,
    pub this_pc_header_rect: Rect,
    pub home_cards: Vec<(usize, Rect)>,
    pub home_favorite_rows: Vec<(usize, Rect)>,
    pub home_shared_rows: Vec<(usize, Rect)>,
    pub home_favorites_header_y: f32,
    pub home_shared_header_y: f32,
    pub search_bar_rect: Rect,
    pub search_pills: Vec<(Rect, HitTarget, String, bool)>,
    pub network_cards: Vec<(usize, Rect)>,
    pub network_group_headers: Vec<(f32, &'static str)>,
    pub network_banner_rect: Rect,
    pub network_banner_action: Rect,
    pub network_banner_dismiss: Rect,
    pub network_action_btns: Vec<(Rect, HitTarget, &'static str, &'static str)>,
    pub network_header_y: f32,
    pub status_rect: Rect,
    pub status_details_btn: Rect,
    pub status_grid_btn: Rect,
    pub status_update_btn: Rect,
    pub status_restore_btn: Rect,
    pub update_dialog_rect: Rect,
    pub update_dialog_install: Rect,
    pub update_dialog_later: Rect,
    pub update_dialog_close: Rect,
    pub restore_dialog_rect: Rect,
    pub restore_dialog_confirm: Rect,
    pub restore_dialog_cancel: Rect,
    pub restore_dialog_close: Rect,
    pub popover_rect: Rect,
    pub popover_items: Vec<PopoverRow>,
}

#[derive(Clone)]
pub struct QuickLookState {
    pub path: PathBuf,
    pub name: String,
    pub ext: String,
    pub is_dir: bool,
    pub size: u64,
    pub text_preview: Option<String>,
}

#[derive(Debug, Clone)]
pub struct DragOverlay {
    pub cursor_x: f32,
    pub cursor_y: f32,
    pub target_rect: Rect,
    pub target_name: String,
    pub is_subfolder: bool,
    pub is_move: bool,
}

pub struct ExplorerUi {
    pub mode: ThemeMode,
    pub palette: FluentPalette,
    pub is_maximized: bool,
    pub tabs: Vec<TabState>,
    pub active_tab: usize,
    pub dual_pane: bool,
    pub pane2_focused: bool,
    pub secondary_tab: TabState,
    pub dual_split_ratio: f32,
    pub resizing_dual_split: bool,
    pub quick_look: Option<QuickLookState>,
    pub drag_overlay: Option<DragOverlay>,
    pub folder_views: HashMap<String, ViewMode>,
    pub file_hashes: HashMap<PathBuf, FileHashes>,
    pub hashing_path: Option<PathBuf>,
    pub copied_hash_label: Option<(&'static str, Instant)>,
    pub folder_sizes: HashMap<PathBuf, FolderSizeInfo>,
    pub pending_folder_size: Option<PathBuf>,
    pub git_branch: Option<String>,
    pub search_in_progress: bool,
    pub search_generation: u64,
    pub search_used_everything: bool,
    pub explorer_settings: ExplorerSettings,
    pub details_pane_open: bool,

    pub quick_access: Vec<QuickAccessItem>,
    pub drives: Vec<DriveInfo>,
    pub portable_devices: Vec<PortableDevice>,
    pub network_items: Vec<NetworkItem>,
    pub network_scanning: bool,
    pub network_has_discovered_computers: bool,
    pub network_banner_dismissed: bool,
    pub new_templates: Vec<NewTemplate>,
    pub onedrive_path: Option<PathBuf>,
    pub cloud_providers: Vec<CloudProvider>,
    pub tag_store: TagStore,
    pub this_pc_expanded: bool,
    pub selected_drive: Option<usize>,
    pub selected_portable: Option<usize>,
    pub expanded_dirs: HashSet<PathBuf>,
    pub sidebar_dir_children: HashMap<PathBuf, Vec<(String, PathBuf)>>,
    pub sidebar_scroll_y: f32,
    pub favorites: Vec<PathBuf>,
    pub media_details_cache: HashMap<PathBuf, MediaDetails>,

    pub sidebar_width: f32,
    pub col_widths: [f32; 4],

    pub hover: HitTarget,
    pub pressed: Option<HitTarget>,
    pub dropdown: DropdownKind,
    pub focused_input: FocusedInput,
    pub address_input: TextInputState,
    pub search_input: TextInputState,
    pub rename_input: TextInputState,
    pub rename_index: Option<usize>,
    pub rename_tag_id: Option<u32>,

    pub marquee_start: Option<(f32, f32)>,
    pub marquee_current: Option<(f32, f32)>,
    pub cut_paths: HashSet<PathBuf>,

    pub tab_drag_index: Option<usize>,
    pub tab_drag_start_x: f32,
    pub tab_drag_offset_x: f32,

    pub tab_first_visible: usize,
    pub ensure_active_tab_visible: bool,
    pub tab_pan_active: bool,
    pub tab_pan_start_x: f32,
    pub tab_pan_start_first: usize,
    pub tab_pan_moved: bool,
    pub tab_pan_click_idx: Option<usize>,

    pub resizing_sidebar: bool,
    pub resizing_col: Option<(usize, f32, f32)>,
    pub dragging_scrollbar: Option<(f32, f32)>,

    pub type_ahead: String,
    pub type_ahead_time: Instant,

    pub update_checking: bool,
    pub update_status_msg: Option<String>,
    pub update_ready_version: Option<String>,
    pub update_dialog_version: Option<String>,
    pub restore_dialog_open: bool,

    pub layout: LayoutCache,
}

impl ExplorerUi {
    pub fn new(mode: ThemeMode, initial_location: Location) -> Self {
        let palette = FluentPalette::from_system(mode);
        let explorer_settings = read_explorer_settings();
        let quick_access = load_quick_access();
        let drives = if matches!(initial_location, Location::ThisPc) {
            enumerate_drives()
        } else {
            Vec::new()
        };
        let portable_devices = Vec::new();
        let network_items = Vec::new();
        let new_templates = vec![
            NewTemplate {
                label: t("Folder").to_string(),
                icon_key: "__DIR__".to_string(),
                kind: crate::fs_engine::NewTemplateKind::Folder,
            },
            NewTemplate {
                label: t("Text Document").to_string(),
                icon_key: ".txt".to_string(),
                kind: crate::fs_engine::NewTemplateKind::Bytes {
                    default_stem: if is_tr() {
                        "Yeni Metin Belgesi".to_string()
                    } else {
                        "New Text Document".to_string()
                    },
                    ext: ".txt".to_string(),
                    content: Vec::new(),
                },
            },
        ];
        let onedrive_path = detect_onedrive_path();
        let cloud_providers = detect_cloud_providers(onedrive_path.as_deref(), &drives);
        let tag_store = TagStore::load();
        let folder_views = load_folder_views();
        let first_tab = TabState::new(initial_location.clone(), explorer_settings, &folder_views);
        let secondary_tab = TabState::new(Location::Home, explorer_settings, &folder_views);
        let git_branch = initial_location.as_dir().and_then(detect_git_branch);

        Self {
            mode,
            palette,
            is_maximized: false,
            tabs: vec![first_tab],
            active_tab: 0,
            dual_pane: false,
            pane2_focused: false,
            secondary_tab,
            dual_split_ratio: 0.5,
            resizing_dual_split: false,
            quick_look: None,
            drag_overlay: None,
            folder_views,
            file_hashes: HashMap::new(),
            hashing_path: None,
            copied_hash_label: None,
            folder_sizes: HashMap::new(),
            pending_folder_size: None,
            git_branch,
            search_in_progress: false,
            search_generation: 0,
            search_used_everything: false,
            explorer_settings,
            details_pane_open: false,
            quick_access,
            drives,
            portable_devices,
            network_items,
            network_scanning: false,
            network_has_discovered_computers: false,
            network_banner_dismissed: false,
            new_templates,
            onedrive_path,
            cloud_providers,
            tag_store,
            this_pc_expanded: true,
            selected_drive: None,
            selected_portable: None,
            expanded_dirs: HashSet::new(),
            sidebar_dir_children: HashMap::new(),
            sidebar_scroll_y: 0.0,
            favorites: load_favorites(),
            media_details_cache: HashMap::new(),
            sidebar_width: 224.0,
            col_widths: [360.0, 155.0, 150.0, 96.0],
            hover: HitTarget::None,
            pressed: None,
            dropdown: DropdownKind::None,
            focused_input: FocusedInput::None,
            address_input: TextInputState::new(""),
            search_input: TextInputState::new(""),
            rename_input: TextInputState::new(""),
            rename_index: None,
            rename_tag_id: None,
            marquee_start: None,
            marquee_current: None,
            cut_paths: HashSet::new(),
            tab_drag_index: None,
            tab_drag_start_x: 0.0,
            tab_drag_offset_x: 0.0,
            tab_first_visible: 0,
            ensure_active_tab_visible: false,
            tab_pan_active: false,
            tab_pan_start_x: 0.0,
            tab_pan_start_first: 0,
            tab_pan_moved: false,
            tab_pan_click_idx: None,
            resizing_sidebar: false,
            resizing_col: None,
            dragging_scrollbar: None,
            type_ahead: String::new(),
            type_ahead_time: Instant::now(),
            update_checking: false,
            update_status_msg: None,
            update_ready_version: None,
            update_dialog_version: None,
            restore_dialog_open: false,
            layout: LayoutCache::default(),
        }
    }

    pub fn update_theme(&mut self, mode: ThemeMode) {
        self.mode = mode;
        self.palette = FluentPalette::from_system(mode);
    }

    pub fn tab(&self) -> &TabState {
        &self.tabs[self.active_tab]
    }

    pub fn tab_mut(&mut self) -> &mut TabState {
        &mut self.tabs[self.active_tab]
    }

    pub fn new_tab(&mut self, location: Location) {
        let settings = self.explorer_settings;
        self.tabs.push(TabState::new(location, settings, &self.folder_views));
        self.active_tab = self.tabs.len() - 1;
        self.ensure_active_tab_visible = true;
        self.search_input = TextInputState::new("");
        self.focused_input = FocusedInput::None;
        self.rename_index = None;
        self.dropdown = DropdownKind::None;
    }

    pub fn close_tab(&mut self, idx: usize) -> bool {
        if self.tabs.len() <= 1 {
            return false;
        }
        if idx < self.tabs.len() {
            self.tabs.remove(idx);
            if self.active_tab >= self.tabs.len() {
                self.active_tab = self.tabs.len() - 1;
            } else if idx < self.active_tab {
                self.active_tab -= 1;
            }
            self.ensure_active_tab_visible = true;
            self.search_input = TextInputState::new(self.tab().search_query.clone());
            self.rename_index = None;
            self.dropdown = DropdownKind::None;
        }
        true
    }

    pub fn switch_tab(&mut self, idx: usize) {
        if idx < self.tabs.len() && idx != self.active_tab {
            self.active_tab = idx;
            self.ensure_active_tab_visible = true;
            self.search_input = TextInputState::new(self.tab().search_query.clone());
            self.focused_input = FocusedInput::None;
            self.rename_index = None;
            self.dropdown = DropdownKind::None;
        }
    }

    pub fn navigate_active(&mut self, loc: Location) {
        let settings = self.explorer_settings;
        self.git_branch = loc.as_dir().and_then(detect_git_branch);
        let views = &self.folder_views;
        self.tabs[self.active_tab].navigate(loc, true, settings, views);
        self.selected_drive = None;
        self.selected_portable = None;
        self.search_in_progress = false;
        self.search_input = TextInputState::new("");
        self.rename_index = None;
        self.focused_input = FocusedInput::None;
        self.dropdown = DropdownKind::None;
    }

    pub fn navigate_secondary(&mut self, loc: Location) {
        let settings = self.explorer_settings;
        let views = &self.folder_views;
        self.secondary_tab.navigate(loc, true, settings, views);
    }

    pub fn go_back_active(&mut self) -> bool {
        let settings = self.explorer_settings;
        let views = &self.folder_views;
        self.tabs[self.active_tab].go_back(settings, views)
    }

    pub fn go_forward_active(&mut self) -> bool {
        let settings = self.explorer_settings;
        let views = &self.folder_views;
        self.tabs[self.active_tab].go_forward(settings, views)
    }

    pub fn refresh_all(&mut self) {
        self.explorer_settings = read_explorer_settings();
        self.drives = enumerate_drives();
        self.cloud_providers = detect_cloud_providers(self.onedrive_path.as_deref(), &self.drives);
        self.portable_devices = enumerate_portable_devices();
        self.media_details_cache.clear();
        self.folder_sizes.clear();
        self.git_branch = self.tab().location.as_dir().and_then(detect_git_branch);
        let show_hidden = self.explorer_settings.show_hidden;
        let show_super = self.explorer_settings.show_super_hidden;
        let expanded: Vec<PathBuf> = self.expanded_dirs.iter().cloned().collect();
        for dir in expanded {
            let children = list_subdirectories(&dir, show_hidden, show_super);
            self.sidebar_dir_children.insert(dir, children);
        }
        let settings = self.explorer_settings;
        self.tab_mut().refresh(settings);
        if self.dual_pane {
            self.secondary_tab.refresh(settings);
        }
    }

    pub fn reset_for_standby(&mut self) {
        let settings = self.explorer_settings;
        self.tabs = vec![TabState::new(Location::Home, settings, &self.folder_views)];
        self.active_tab = 0;
        self.tab_first_visible = 0;
        self.ensure_active_tab_visible = false;
        self.tab_pan_active = false;
        self.tab_pan_moved = false;
        self.tab_pan_click_idx = None;
        self.dual_pane = false;
        self.pane2_focused = false;
        self.quick_look = None;
        self.dropdown = DropdownKind::None;
        self.focused_input = FocusedInput::None;
        self.rename_index = None;
        self.search_in_progress = false;
        self.search_input = TextInputState::new("");
        self.selected_drive = None;
        self.selected_portable = None;
        self.git_branch = None;
        self.media_details_cache.clear();
        self.folder_sizes.clear();
        self.file_hashes.clear();
        self.pending_folder_size = None;
        self.hashing_path = None;
    }

    pub fn toggle_dual_pane(&mut self) {
        self.dual_pane = !self.dual_pane;
        self.pane2_focused = false;
        if self.dual_pane {
            let loc = self.tab().location.clone();
            self.secondary_tab = TabState::new(loc, self.explorer_settings, &self.folder_views);
        }
    }

    pub fn open_quick_look(&mut self) {
        let idx = self
            .tab()
            .focused_idx
            .or_else(|| self.tab().selected.iter().copied().min());
        let Some(idx) = idx else {
            return;
        };
        let Some(entry) = self.tab().entries.get(idx).cloned() else {
            return;
        };
        self.quick_look = Some(build_quick_look_state(&entry));
    }

    pub fn step_quick_look(&mut self, delta: isize) {
        let len = self.tab().entries.len();
        if len == 0 {
            return;
        }
        let cur = self
            .tab()
            .focused_idx
            .or_else(|| self.tab().selected.iter().copied().min())
            .unwrap_or(0) as isize;
        let next = (cur + delta).clamp(0, len as isize - 1) as usize;
        self.tab_mut().selected.clear();
        self.tab_mut().selected.insert(next);
        self.tab_mut().focused_idx = Some(next);
        self.tab_mut().anchor_idx = Some(next);
        self.ensure_item_visible(next);
        if let Some(entry) = self.tab().entries.get(next).cloned() {
            self.quick_look = Some(build_quick_look_state(&entry));
        }
    }

    pub fn toggle_sidebar_dir(&mut self, path: &Path) {
        if self.expanded_dirs.contains(path) {
            self.expanded_dirs.remove(path);
        } else {
            let children = list_subdirectories(
                path,
                self.explorer_settings.show_hidden,
                self.explorer_settings.show_super_hidden,
            );
            self.sidebar_dir_children.insert(path.to_path_buf(), children);
            self.expanded_dirs.insert(path.to_path_buf());
        }
    }

    pub fn toggle_favorite(&mut self, path: &Path) {
        if let Some(pos) = self.favorites.iter().position(|p| p == path) {
            self.favorites.remove(pos);
        } else {
            self.favorites.push(path.to_path_buf());
        }
        save_favorites(&self.favorites);
    }

    pub fn is_favorite(&self, path: &Path) -> bool {
        self.favorites.iter().any(|p| p == path)
    }

    pub fn sync_explorer_settings(&mut self) -> bool {
        let latest = read_explorer_settings();
        if latest != self.explorer_settings {
            self.explorer_settings = latest;
            self.tab_mut().refresh(latest);
            true
        } else {
            false
        }
    }

    pub fn toggle_hidden(&mut self) {
        self.explorer_settings.show_hidden = !self.explorer_settings.show_hidden;
        write_explorer_show_hidden(self.explorer_settings.show_hidden);
        let settings = self.explorer_settings;
        self.tab_mut().refresh(settings);
    }

    pub fn toggle_pin_quick_access(&mut self, path: &Path) {
        if let Some(pos) = self.quick_access.iter().position(|q| q.path == path) {
            self.quick_access.remove(pos);
        } else if path.is_dir() {
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .filter(|s| !s.is_empty())
                .map(|s| s.to_string())
                .unwrap_or_else(|| path.to_string_lossy().to_string());
            self.quick_access.push(QuickAccessItem {
                name,
                path: path.to_path_buf(),
                glyph: glyph::FOLDER,
                pinned: true,
            });
        }
        save_quick_access(&self.quick_access);
    }

    pub fn is_pinned(&self, path: &Path) -> bool {
        self.quick_access.iter().any(|q| q.path == path)
    }

    pub fn begin_address_edit(&mut self) {
        let raw = match &self.tab().location {
            Location::Home => "Home".to_string(),
            Location::Gallery => "Gallery".to_string(),
            Location::ThisPc => "This PC".to_string(),
            Location::Network => "Network".to_string(),
            Location::NetworkHost(h) => format!("\\\\{}", h),
            Location::Tag(_) => t("Tags").to_string(),
            Location::ShellFolder { display_name, .. } => display_name.clone(),
            Location::Directory(p) => p.to_string_lossy().to_string(),
        };
        self.address_input = TextInputState::new(raw);
        self.address_input.select_all();
        self.focused_input = FocusedInput::AddressBar;
        self.dropdown = DropdownKind::None;
    }

    pub fn begin_search_edit(&mut self) {
        self.search_input = TextInputState::new(self.tab().search_query.clone());
        self.search_input.select_all();
        self.focused_input = FocusedInput::SearchBox;
        self.dropdown = DropdownKind::None;
    }

    pub fn begin_rename(&mut self) {
        let Some(idx) = self
            .tab()
            .focused_idx
            .or_else(|| self.tab().selected.iter().copied().min())
        else {
            return;
        };
        let Some(entry) = self.tab().entries.get(idx) else {
            return;
        };
        let name = entry.name.clone();
        let is_dir = entry.is_dir;
        self.rename_index = Some(idx);
        self.rename_input = TextInputState::new(name);
        self.rename_input.select_filename_stem(is_dir);
        self.focused_input = FocusedInput::RenameBox;
        self.dropdown = DropdownKind::None;
    }

    pub fn begin_tag_rename(&mut self, tag_id: u32) {
        let Some(name) = self.tag_store.name_for_id(tag_id).map(|s| s.to_string()) else {
            return;
        };
        self.rename_tag_id = Some(tag_id);
        self.rename_index = None;
        self.rename_input = TextInputState::new(name);
        self.rename_input.select_all();
        self.focused_input = FocusedInput::TagRenameBox;
        self.dropdown = DropdownKind::None;
    }

    pub fn cancel_input(&mut self) {
        self.focused_input = FocusedInput::None;
        self.rename_index = None;
        self.rename_tag_id = None;
    }

    pub fn apply_search(&mut self) {
        let q = self.search_input.text.clone();
        let settings = self.explorer_settings;
        let tab = self.tab_mut();
        tab.search_query = q;
        tab.scroll_y = 0.0;
        tab.target_scroll_y = 0.0;
        tab.refresh(settings);
    }

    pub fn apply_sort(&mut self, col: SortColumn) {
        let tab = self.tab_mut();
        if tab.sort_col == col {
            tab.sort_order = tab.sort_order.toggle();
        } else {
            tab.sort_col = col;
            tab.sort_order = SortOrder::Ascending;
        }
        sort_entries(&mut tab.entries, tab.sort_col, tab.sort_order);
    }

    pub fn set_view_mode(&mut self, mode: ViewMode) {
        let key_opt = {
            let tab = self.tab_mut();
            tab.view_mode = mode;
            tab.scroll_y = 0.0;
            tab.target_scroll_y = 0.0;
            location_view_key(&tab.location)
        };
        if let Some(key) = key_opt {
            self.folder_views.insert(key, mode);
            save_folder_views(&self.folder_views);
        }
    }

    pub fn refresh_active_tab(&mut self) {
        let settings = self.explorer_settings;
        if let Location::Tag(tag_id) = self.tab().location {
            let sort_col = self.tab().sort_col;
            let sort_order = self.tab().sort_order;
            let search_query = self.tab().search_query.clone();
            let custom_title = self
                .tag_store
                .name_for_id(tag_id)
                .map(|s| s.to_string())
                .unwrap_or_else(|| Location::Tag(tag_id).display_title());
            let entries = list_tagged_entries(
                &self.tag_store,
                tag_id,
                sort_col,
                sort_order,
                &search_query,
            );
            let tab = self.tab_mut();
            tab.title = custom_title;
            tab.entries = entries;
            tab.selected.retain(|&i| i < tab.entries.len());
        } else {
            self.tab_mut().refresh(settings);
        }
    }

    pub fn handle_type_ahead(&mut self, ch: char) {
        if !matches!(
            self.tab().location,
            Location::Directory(_) | Location::Gallery | Location::NetworkHost(_) | Location::Tag(_)
        ) {
            return;
        }
        if self.type_ahead_time.elapsed().as_millis() > 900 {
            self.type_ahead.clear();
        }
        self.type_ahead.push_str(&fold_search_text(&ch.to_string()));
        self.type_ahead_time = Instant::now();

        let needle = self.type_ahead.clone();
        if let Some(pos) = self
            .tab()
            .entries
            .iter()
            .position(|e| fold_search_text(&e.name).starts_with(&needle))
        {
            self.tab_mut().selected.clear();
            self.tab_mut().selected.insert(pos);
            self.tab_mut().focused_idx = Some(pos);
            self.tab_mut().anchor_idx = Some(pos);
            self.ensure_item_visible(pos);
        }
    }

    fn grid_cell_size(&self, mode: ViewMode, vp_w: f32) -> (f32, f32) {
        let avail_w = (vp_w - 24.0).max(160.0);
        let fluid = |base_w: f32, h: f32| -> (f32, f32) {
            let cols = (avail_w / base_w).floor().max(1.0);
            (avail_w / cols, h)
        };
        match mode {
            ViewMode::ExtraLargeIcons => fluid(224.0, 248.0),
            ViewMode::LargeIcons => fluid(142.0, 156.0),
            ViewMode::MediumIcons => fluid(104.0, 114.0),
            ViewMode::SmallIcons => fluid(210.0, 28.0),
            ViewMode::List => fluid(220.0, 26.0),
            ViewMode::Tiles => fluid(250.0, 62.0),
            ViewMode::Content => ((vp_w - 22.0).max(200.0), 52.0),
            ViewMode::Details => ((vp_w - 20.0).max(200.0), ROW_H),
        }
    }

    pub fn ensure_item_visible(&mut self, idx: usize) {
        let vh = self.layout.list_viewport.h;
        if vh <= 0.0 {
            return;
        }
        let view_mode = self.tab().view_mode;
        let (cell_w, cell_h) = self.grid_cell_size(view_mode, self.layout.list_viewport.w);
        let cols = if view_mode == ViewMode::Details || view_mode == ViewMode::Content {
            1
        } else {
            ((self.layout.list_viewport.w - 16.0) / cell_w)
                .floor()
                .max(1.0) as usize
        };
        let row = idx / cols;
        let pad_top = if view_mode == ViewMode::Details { 0.0 } else { 8.0 };
        let item_top = pad_top + row as f32 * cell_h;
        let item_bottom = item_top + cell_h;
        let max_scroll = self.layout.max_scroll;
        let tab = self.tab_mut();
        if item_top < tab.target_scroll_y {
            tab.target_scroll_y = item_top;
        } else if item_bottom > tab.target_scroll_y + vh {
            tab.target_scroll_y = item_bottom - vh;
        }
        tab.target_scroll_y = tab.target_scroll_y.clamp(0.0, max_scroll);
    }

    pub fn tick_scroll(&mut self) -> bool {
        let max_s = self.layout.max_scroll;
        let tab = self.tab_mut();
        tab.target_scroll_y = tab.target_scroll_y.clamp(0.0, max_s);
        let diff = tab.target_scroll_y - tab.scroll_y;
        if diff.abs() < 0.35 {
            let changed = diff.abs() > 0.001;
            tab.scroll_y = tab.target_scroll_y;
            return changed;
        }
        tab.scroll_y += diff * 0.34;
        true
    }

    pub fn compute_layout(&mut self, width: f32, height: f32, core: &GraphicsCore) {
        let mut l = LayoutCache {
            width,
            grid_cols: 1,
            ..Default::default()
        };

        // Caption buttons
        l.close_btn = Rect::new(width - CAPTION_BTN_W, 0.0, CAPTION_BTN_W, TAB_BAR_H);
        l.max_btn = Rect::new(width - CAPTION_BTN_W * 2.0, 0.0, CAPTION_BTN_W, TAB_BAR_H);
        l.min_btn = Rect::new(width - CAPTION_BTN_W * 3.0, 0.0, CAPTION_BTN_W, TAB_BAR_H);

        // Tab strip
        let tab_start_x = 8.0;
        let viewport_right = (l.min_btn.x - 42.0).max(tab_start_x + 80.0);
        let viewport_w = (viewport_right - tab_start_x).max(80.0);
        l.tab_viewport = Rect::new(tab_start_x, 0.0, viewport_w, TAB_BAR_H);

        let gap = 2.0;
        let min_tab_w = 112.0;
        let max_visible = (((viewport_w + gap) / (min_tab_w + gap)).floor() as usize).max(1);
        let visible_count = self.tabs.len().min(max_visible).max(1);
        let tab_w = ((viewport_w - gap * (visible_count as f32 - 1.0)) / visible_count as f32)
            .min(226.0)
            .max(60.0);
        let max_first = self.tabs.len().saturating_sub(max_visible);
        l.tab_max_first = max_first;
        l.tab_step_w = tab_w + gap;

        self.tab_first_visible = self.tab_first_visible.min(max_first);
        if self.ensure_active_tab_visible {
            if self.active_tab < self.tab_first_visible {
                self.tab_first_visible = self.active_tab;
            } else if self.active_tab >= self.tab_first_visible + max_visible {
                self.tab_first_visible = (self.active_tab + 1)
                    .saturating_sub(max_visible)
                    .min(max_first);
            }
            self.ensure_active_tab_visible = false;
        }

        let vis_start = self.tab_first_visible;
        let vis_end = (vis_start + visible_count).min(self.tabs.len());
        let tab_y = 6.0;
        let tab_h = TAB_BAR_H - 6.0;

        for i in 0..self.tabs.len() {
            if i < vis_start || i >= vis_end {
                l.tabs.push((Rect::default(), Rect::default()));
                continue;
            }
            let slot = i - vis_start;
            let mut tx = tab_start_x + slot as f32 * (tab_w + gap);
            if self.tab_drag_index == Some(i) {
                tx += self.tab_drag_offset_x;
            }
            let rect = Rect::new(tx, tab_y, tab_w, tab_h);
            let close_r = Rect::new(rect.right() - 28.0, rect.y + 5.0, 22.0, 22.0);
            l.tabs.push((rect, close_r));
        }

        let shown_count = vis_end.saturating_sub(vis_start);
        let shown_w = shown_count as f32 * tab_w + (shown_count.saturating_sub(1) as f32) * gap;
        let new_tab_x = (tab_start_x + shown_w + 6.0).min(viewport_right + 6.0);
        l.new_tab_btn = Rect::new(new_tab_x, tab_y + 2.0, 28.0, 28.0);
        l.tab_strip = Rect::new(0.0, 0.0, l.min_btn.x, TAB_BAR_H);

        // Navigation row
        let nav_y = TAB_BAR_H;
        let btn_y = nav_y + 7.0;
        l.nav_back = Rect::new(10.0, btn_y, 30.0, 30.0);
        l.nav_forward = Rect::new(44.0, btn_y, 30.0, 30.0);
        l.nav_up = Rect::new(78.0, btn_y, 30.0, 30.0);
        l.nav_refresh = Rect::new(112.0, btn_y, 30.0, 30.0);

        let search_w = (width * 0.22).clamp(180.0, 260.0);
        l.search_box = Rect::new(width - search_w - 12.0, btn_y, search_w, 30.0);
        l.search_clear = Rect::new(l.search_box.right() - 28.0, btn_y + 3.0, 24.0, 24.0);

        let addr_x = 152.0;
        let addr_w = (l.search_box.x - addr_x - 10.0).max(120.0);
        l.address_bar = Rect::new(addr_x, btn_y, addr_w, 30.0);

        let segs = path_breadcrumbs(&self.tab().location);
        let mut bx = l.address_bar.x + 44.0;
        for (label, loc) in segs {
            let tw = core.measure_text_width(&label, TextStyle::Caption) + 14.0;
            if bx + tw > l.address_bar.right() - 8.0 {
                break;
            }
            l.breadcrumbs
                .push((Rect::new(bx, l.address_bar.y + 2.0, tw, 26.0), label, loc));
            bx += tw + 14.0;
        }

        // Command bar
        let cmd_y = TAB_BAR_H + NAV_BAR_H;
        let tb_y = cmd_y + 5.0;
        let tb_h = 32.0;
        let p2_active = self.dual_pane && self.pane2_focused;
        let has_sel = if p2_active {
            !self.secondary_tab.selected.is_empty()
        } else {
            !self.tab().selected.is_empty()
        };
        let has_one_sel = if p2_active {
            self.secondary_tab.selected.len() == 1
        } else {
            self.tab().selected.len() == 1
        };
        let is_dir = if p2_active {
            self.secondary_tab.location.as_dir().is_some()
        } else {
            self.tab().location.as_dir().is_some()
        };
        let can_paste = is_dir && has_clipboard_files();

        let mut tx = 10.0;
        l.toolbar
            .push((Rect::new(tx, tb_y, 88.0, tb_h), ToolbarAction::New, is_dir));
        tx += 102.0;

        for (action, enabled) in [
            (ToolbarAction::Cut, has_sel),
            (ToolbarAction::Copy, has_sel),
            (ToolbarAction::Paste, can_paste),
            (ToolbarAction::Rename, has_one_sel),
            (ToolbarAction::Share, has_sel),
            (ToolbarAction::Delete, has_sel),
        ] {
            l.toolbar.push((Rect::new(tx, tb_y, 38.0, tb_h), action, enabled));
            tx += 40.0;
        }
        tx += 14.0;

        let (sort_w, view_w, filter_w, details_w) = if is_tr() {
            (86.0, 108.0, 86.0, 106.0)
        } else {
            (82.0, 82.0, 84.0, 86.0)
        };
        for (action, w) in [
            (ToolbarAction::Sort, sort_w),
            (ToolbarAction::View, view_w),
            (ToolbarAction::Filter, filter_w),
        ] {
            if tx + w < width - (details_w + 24.0) {
                l.toolbar.push((Rect::new(tx, tb_y, w, tb_h), action, true));
                tx += w + 4.0;
            }
        }
        let is_recycle_bin = matches!(
            &self.tab().location,
            Location::ShellFolder { display_name, .. } if display_name == t("Recycle Bin")
        );
        if is_recycle_bin {
            let has_items = !self.tab().entries.is_empty();
            let empty_lbl = t("Empty bin");
            let restore_lbl = t("Restore items");
            let empty_w = (core.measure_text_width(empty_lbl, TextStyle::Caption) + 34.0).max(90.0);
            let restore_w =
                (core.measure_text_width(restore_lbl, TextStyle::Caption) + 34.0).max(76.0);
            if tx + empty_w + 40.0 < width - (details_w + 56.0) {
                l.toolbar.push((
                    Rect::new(tx, tb_y, empty_w, tb_h),
                    ToolbarAction::EmptyRecycleBin,
                    has_items,
                ));
                tx += empty_w + 4.0;
            }
            if tx + restore_w + 40.0 < width - (details_w + 56.0) {
                l.toolbar.push((
                    Rect::new(tx, tb_y, restore_w, tb_h),
                    ToolbarAction::RestoreRecycleBin,
                    has_items,
                ));
                tx += restore_w + 4.0;
            }
        }
        if tx + 36.0 < width - (details_w + 24.0) {
            l.toolbar
                .push((Rect::new(tx, tb_y, 36.0, tb_h), ToolbarAction::More, true));
        }

        // Working right-aligned Dual Pane + Details pane toggle buttons
        if width > 560.0 {
            l.details_btn = Rect::new(width - details_w - 12.0, tb_y, details_w, tb_h);
            l.dual_btn = Rect::new(l.details_btn.x - 36.0, tb_y, 32.0, tb_h);
        }

        // Main body bounds
        let body_y = cmd_y + CMD_BAR_H;
        let status_y = (height - STATUS_BAR_H).max(body_y);
        let body_h = (status_y - body_y).max(0.0);

        let sb_w = self.sidebar_width.clamp(150.0, (width * 0.4).max(200.0));
        l.sidebar_rect = Rect::new(0.0, body_y, sb_w, body_h);
        l.sidebar_splitter = Rect::new(sb_w - 3.0, body_y, 6.0, body_h);

        let mut sy = body_y + 8.0 - self.sidebar_scroll_y;
        let sy_start = sy;
        let sb_item_h = 30.0;
        let sb_pad = 8.0;
        let sb_iw = sb_w - sb_pad * 2.0;

        l.sidebar_items
            .push((Rect::new(sb_pad, sy, sb_iw, sb_item_h), SidebarKey::Home));
        sy += sb_item_h + 1.0;
        l.sidebar_items
            .push((Rect::new(sb_pad, sy, sb_iw, sb_item_h), SidebarKey::Gallery));
        sy += sb_item_h + 10.0;

        for i in 0..self.quick_access.len() {
            l.sidebar_items.push((
                Rect::new(sb_pad, sy, sb_iw, sb_item_h),
                SidebarKey::QuickAccessItem(i),
            ));
            sy += sb_item_h + 1.0;
        }

        sy += 10.0;
        if self.onedrive_path.is_some() {
            l.sidebar_items.push((
                Rect::new(sb_pad, sy, sb_iw, sb_item_h),
                SidebarKey::OneDrive,
            ));
            sy += sb_item_h + 2.0;
        }
        for i in 0..self.cloud_providers.len() {
            l.sidebar_items.push((
                Rect::new(sb_pad, sy, sb_iw, sb_item_h),
                SidebarKey::CloudProvider(i),
            ));
            sy += sb_item_h + 2.0;
        }

        let pc_rect = Rect::new(sb_pad, sy, sb_iw, sb_item_h);
        l.sidebar_chevrons.push((
            Rect::new(pc_rect.x + 2.0, pc_rect.y + 4.0, 20.0, pc_rect.h - 8.0),
            HitTarget::SidebarThisPcChevron,
        ));
        l.sidebar_items.push((pc_rect, SidebarKey::ThisPc));
        sy += sb_item_h + 1.0;

        if self.this_pc_expanded {
            fn push_tree_children(
                parent: &Path,
                depth: u8,
                sb_pad: f32,
                sb_iw: f32,
                sb_item_h: f32,
                sy: &mut f32,
                expanded_dirs: &HashSet<PathBuf>,
                children_map: &HashMap<PathBuf, Vec<(String, PathBuf)>>,
                items: &mut Vec<(Rect, SidebarKey)>,
                chevrons: &mut Vec<(Rect, HitTarget)>,
            ) {
                if depth > 5 {
                    return;
                }
                let Some(children) = children_map.get(parent) else {
                    return;
                };
                for (_name, child_path) in children {
                    let r = Rect::new(sb_pad, *sy, sb_iw, sb_item_h);
                    let indent = 14.0 + depth as f32 * 14.0;
                    chevrons.push((
                        Rect::new(r.x + indent, r.y + 4.0, 18.0, r.h - 8.0),
                        HitTarget::SidebarChevron(child_path.clone()),
                    ));
                    items.push((
                        r,
                        SidebarKey::TreeFolder {
                            path: child_path.clone(),
                            depth,
                        },
                    ));
                    *sy += sb_item_h + 1.0;
                    if expanded_dirs.contains(child_path) {
                        push_tree_children(
                            child_path,
                            depth + 1,
                            sb_pad,
                            sb_iw,
                            sb_item_h,
                            sy,
                            expanded_dirs,
                            children_map,
                            items,
                            chevrons,
                        );
                    }
                }
            }

            for i in 0..self.drives.len() {
                let r = Rect::new(sb_pad, sy, sb_iw, sb_item_h);
                let root = self.drives[i].root.clone();
                l.sidebar_chevrons.push((
                    Rect::new(r.x + 12.0, r.y + 4.0, 18.0, r.h - 8.0),
                    HitTarget::SidebarChevron(root.clone()),
                ));
                l.sidebar_items.push((r, SidebarKey::Drive(i)));
                sy += sb_item_h + 1.0;

                if self.expanded_dirs.contains(&root) {
                    push_tree_children(
                        &root,
                        1,
                        sb_pad,
                        sb_iw,
                        sb_item_h,
                        &mut sy,
                        &self.expanded_dirs,
                        &self.sidebar_dir_children,
                        &mut l.sidebar_items,
                        &mut l.sidebar_chevrons,
                    );
                }
            }
            for i in 0..self.portable_devices.len() {
                l.sidebar_items.push((
                    Rect::new(sb_pad, sy, sb_iw, sb_item_h),
                    SidebarKey::PortableDevice(i),
                ));
                sy += sb_item_h + 1.0;
            }
        }

        sy += 6.0;
        l.sidebar_items
            .push((Rect::new(sb_pad, sy, sb_iw, sb_item_h), SidebarKey::Network));
        sy += sb_item_h + 10.0;

        // Vertical macOS-style color tags (4 default, up to 8 total) below Network
        for tag in &self.tag_store.tags {
            l.sidebar_items.push((
                Rect::new(sb_pad, sy, sb_iw, sb_item_h),
                SidebarKey::TagDot(tag.id),
            ));
            sy += sb_item_h + 1.0;
        }
        if self.tag_store.tags.len() < crate::fs_engine::TAG_PALETTE.len() {
            l.sidebar_items.push((
                Rect::new(sb_pad, sy, sb_iw, sb_item_h),
                SidebarKey::TagAdd,
            ));
            sy += sb_item_h + 1.0;
        }
        sy += 12.0;

        l.sidebar_content_h = (sy - sy_start).max(0.0);
        let max_sb_scroll = (l.sidebar_content_h - body_h + 16.0).max(0.0);
        if self.sidebar_scroll_y > max_sb_scroll {
            self.sidebar_scroll_y = max_sb_scroll;
        }

        // Details pane splits off the right edge when open; Dual Pane splits remaining area
        let show_details = self.details_pane_open && width - sb_w > 460.0;
        let pane_w = if show_details { DETAILS_PANE_W } else { 0.0 };
        let cx = sb_w;
        let total_cw = (width - cx - pane_w).max(100.0);
        let cw = if self.dual_pane && total_cw > 420.0 {
            let left_w = (total_cw * self.dual_split_ratio.clamp(0.28, 0.72)).round();
            let right_x = cx + left_w;
            let right_w = (total_cw - left_w).max(160.0);
            l.dual_splitter = Rect::new(right_x - 3.0, body_y, 6.0, body_h);
            l.pane2_rect = Rect::new(right_x, body_y, right_w, body_h);
            l.pane2_header = Rect::new(right_x + 1.0, body_y + 1.0, right_w - 2.0, 34.0);
            l.pane2_up_btn = Rect::new(right_x + 6.0, body_y + 5.0, 26.0, 26.0);
            l.pane2_viewport = Rect::new(
                right_x + 1.0,
                body_y + 36.0,
                right_w - 2.0,
                (body_h - 38.0).max(0.0),
            );
            let p2_scroll = self.secondary_tab.scroll_y;
            let p2_count = self.secondary_tab.entries.len();
            let p2_total_h = p2_count as f32 * ROW_H + 12.0;
            l.pane2_max_scroll = (p2_total_h - l.pane2_viewport.h).max(0.0);
            for idx in 0..p2_count {
                let ry = l.pane2_viewport.y + 4.0 + idx as f32 * ROW_H - p2_scroll;
                if ry + ROW_H >= l.pane2_viewport.y - 32.0 && ry <= l.pane2_viewport.bottom() + 32.0 {
                    l.pane2_items.push((
                        idx,
                        Rect::new(l.pane2_viewport.x + 6.0, ry, l.pane2_viewport.w - 12.0, ROW_H - 2.0),
                    ));
                }
            }
            left_w
        } else {
            total_cw
        };
        l.content_card = Rect::new(cx, body_y, cw, body_h);
        if show_details {
            l.details_pane_rect = Rect::new(cx + total_cw, body_y, pane_w, body_h);
        }

        if self.quick_look.is_some() {
            let ql_w = (width * 0.72).clamp(440.0, 920.0);
            let ql_h = (height * 0.78).clamp(320.0, 680.0);
            let ql_x = ((width - ql_w) * 0.5).max(16.0);
            let ql_y = ((height - ql_h) * 0.5).max(16.0);
            l.quick_look_rect = Rect::new(ql_x, ql_y, ql_w, ql_h);
            l.quick_look_close = Rect::new(ql_x + ql_w - 38.0, ql_y + 10.0, 28.0, 28.0);
        }

        if self.update_dialog_version.is_some() {
            let uw = 420.0f32.min((width - 32.0).max(280.0));
            let uh = 214.0f32;
            let ux = ((width - uw) * 0.5).max(16.0);
            let uy = ((height - uh) * 0.5).max(16.0);
            l.update_dialog_rect = Rect::new(ux, uy, uw, uh);
            l.update_dialog_close = Rect::new(ux + uw - 36.0, uy + 10.0, 26.0, 26.0);
            l.update_dialog_install = Rect::new(ux + uw - 146.0, uy + uh - 44.0, 126.0, 32.0);
            l.update_dialog_later = Rect::new(ux + uw - 252.0, uy + uh - 44.0, 96.0, 32.0);
        }

        if self.restore_dialog_open {
            let uw = 420.0f32.min((width - 32.0).max(280.0));
            let uh = 206.0f32;
            let ux = ((width - uw) * 0.5).max(16.0);
            let uy = ((height - uh) * 0.5).max(16.0);
            l.restore_dialog_rect = Rect::new(ux, uy, uw, uh);
            l.restore_dialog_close = Rect::new(ux + uw - 36.0, uy + 10.0, 26.0, 26.0);
            l.restore_dialog_confirm = Rect::new(ux + uw - 136.0, uy + uh - 44.0, 116.0, 32.0);
            l.restore_dialog_cancel = Rect::new(ux + uw - 242.0, uy + uh - 44.0, 96.0, 32.0);
        }

        // Status bar
        l.status_rect = Rect::new(0.0, status_y, width, STATUS_BAR_H);
        l.status_grid_btn = Rect::new(width - 34.0, status_y + 3.0, 26.0, 22.0);
        l.status_details_btn = Rect::new(width - 62.0, status_y + 3.0, 26.0, 22.0);
        l.status_update_btn = Rect::new(width - 92.0, status_y + 3.0, 26.0, 22.0);
        l.status_restore_btn = Rect::new(width - 120.0, status_y + 3.0, 26.0, 22.0);

        let loc = self.tab().location.clone();
        let view_mode = self.tab().view_mode;

        let show_search_strip = matches!(loc, Location::Directory(_))
            && (self.focused_input == FocusedInput::SearchBox
                || !self.tab().search_query.trim().is_empty()
                || self.tab().search_opts.include_system
                || self.tab().search_opts.kind != crate::fs_engine::SearchKind::All
                || self.tab().search_opts.min_size != crate::fs_engine::SearchSize::Any
                || self.tab().search_opts.date != crate::fs_engine::SearchDate::Any);
        let search_strip_h = if show_search_strip { 36.0 } else { 0.0 };
        if show_search_strip {
            let sr = Rect::new(cx + 1.0, body_y + 1.0, cw - 2.0, search_strip_h);
            l.search_bar_rect = sr;
            let opts = self.tab().search_opts;
            let pills: [(HitTarget, String, bool); 5] = [
                (
                    HitTarget::SearchOptSubfolders,
                    format!(
                        "{}: {}",
                        t("Subfolders"),
                        if opts.include_subfolders { t("On") } else { t("Off") }
                    ),
                    opts.include_subfolders,
                ),
                (
                    HitTarget::SearchOptSystem,
                    format!(
                        "{}: {}",
                        t("System files"),
                        if opts.include_system { t("On") } else { t("Off") }
                    ),
                    opts.include_system,
                ),
                (
                    HitTarget::SearchOptKind,
                    format!("{}: {}", t("Kind"), opts.kind.label()),
                    opts.kind != crate::fs_engine::SearchKind::All,
                ),
                (
                    HitTarget::SearchOptSize,
                    format!("{}: {}", t("Size"), opts.min_size.label()),
                    opts.min_size != crate::fs_engine::SearchSize::Any,
                ),
                (
                    HitTarget::SearchOptDate,
                    format!("{}: {}", t("Date"), opts.date.label()),
                    opts.date != crate::fs_engine::SearchDate::Any,
                ),
            ];
            let mut px = sr.x + 12.0;
            for (target, label, active) in pills {
                let pw = (core.measure_text_width(&label, TextStyle::Caption) + 20.0).max(76.0);
                if px + pw < sr.right() - 8.0 {
                    l.search_pills
                        .push((Rect::new(px, sr.y + 5.0, pw, 25.0), target, label, active));
                    px += pw + 8.0;
                }
            }
        }
        let content_top = body_y + search_strip_h;

        if matches!(
            loc,
            Location::Directory(_)
                | Location::Gallery
                | Location::NetworkHost(_)
                | Location::Tag(_)
                | Location::ShellFolder { .. }
        ) && view_mode == ViewMode::Details
        {
            l.header_rect = Rect::new(cx + 1.0, content_top + 1.0, cw - 2.0, HEADER_H);
            let mut hx = cx + 8.0;
            let col3_label = if show_search_strip { t("Folder") } else { t("Type") };
            let col3_w = if show_search_strip {
                let rem = cw - self.col_widths[0] - self.col_widths[1] - self.col_widths[3] - 28.0;
                self.col_widths[2].max(rem.clamp(290.0, 520.0))
            } else {
                self.col_widths[2]
            };
            let cols = [
                (SortColumn::Name, t("Name"), self.col_widths[0]),
                (SortColumn::DateModified, t("Date modified"), self.col_widths[1]),
                (SortColumn::FileType, col3_label, col3_w),
                (SortColumn::Size, t("Size"), self.col_widths[3]),
            ];
            for (idx, (col, label, w)) in cols.iter().enumerate() {
                let r = Rect::new(hx, content_top + 1.0, *w, HEADER_H);
                l.header_cols.push((r, *col, *label));
                if idx < 3 {
                    l.col_resizers.push((
                        Rect::new(hx + *w - 4.0, content_top + 1.0, 8.0, HEADER_H),
                        idx,
                    ));
                }
                hx += *w;
            }
            l.list_viewport = Rect::new(
                cx + 1.0,
                content_top + HEADER_H + 2.0,
                cw - 2.0,
                (body_h - search_strip_h - HEADER_H - 3.0).max(0.0),
            );
        } else {
            l.list_viewport = Rect::new(
                cx + 1.0,
                content_top + 1.0,
                cw - 2.0,
                (body_h - search_strip_h - 2.0).max(0.0),
            );
        }

        // Scrollable content & visible item rects
        let scroll_y = self.tab().scroll_y;
        let vp = l.list_viewport;
        let total_content_h;

        match loc {
            Location::Home => {
                let mut gy = vp.y + 44.0 - scroll_y;
                let gx_start = vp.x + 20.0;
                let avail_w = (vp.w - 40.0).max(200.0);
                let gap = 12.0;
                let max_cols = if avail_w >= 1120.0 { 4.0 } else { 3.0 };
                let cols = ((avail_w + gap) / (236.0 + gap))
                    .floor()
                    .clamp(1.0, max_cols) as usize;
                let card_w = ((avail_w - gap * (cols as f32 - 1.0)) / cols as f32).max(160.0);
                let card_h = 66.0;
                for i in 0..self.quick_access.len() {
                    let row = i / cols;
                    let col = i % cols;
                    let r = Rect::new(
                        gx_start + col as f32 * (card_w + gap),
                        gy + row as f32 * (card_h + gap),
                        card_w,
                        card_h,
                    );
                    l.home_cards.push((i, r));
                }
                let qa_rows = ((self.quick_access.len() + cols - 1) / cols) as f32;
                gy += qa_rows * (card_h + gap) + 28.0;

                // Section 2: Favorites
                l.home_favorites_header_y = gy;
                gy += 30.0;
                let row_h = 34.0;
                if self.favorites.is_empty() {
                    gy += 32.0;
                } else {
                    for i in 0..self.favorites.len() {
                        l.home_favorite_rows
                            .push((i, Rect::new(gx_start, gy, avail_w, row_h)));
                        gy += row_h + 2.0;
                    }
                }
                gy += 24.0;

                // Section 3: Shared
                l.home_shared_header_y = gy;
                gy += 30.0;
                let shared_indices: Vec<usize> = self
                    .network_items
                    .iter()
                    .enumerate()
                    .filter(|(_, item)| item.category == NetworkCategory::NetworkLocation)
                    .map(|(i, _)| i)
                    .collect();
                if shared_indices.is_empty() {
                    gy += 32.0;
                } else {
                    for idx in shared_indices {
                        l.home_shared_rows
                            .push((idx, Rect::new(gx_start, gy, avail_w, row_h)));
                        gy += row_h + 2.0;
                    }
                }
                total_content_h = (gy + scroll_y - vp.y + 24.0).max(160.0);
            }
            Location::ThisPc => {
                let total_devs = self.drives.len() + self.portable_devices.len();
                if matches!(view_mode, ViewMode::Details | ViewMode::List) {
                    let row_w = (vp.w - 24.0).max(200.0);
                    let row_h = 34.0;
                    let gap = 2.0;
                    l.this_pc_header_rect = Rect::new(vp.x + 12.0, vp.y + 38.0 - scroll_y, row_w, 26.0);
                    let start_y = vp.y + 68.0 - scroll_y;
                    for pos in 0..total_devs {
                        let r = Rect::new(
                            vp.x + 12.0,
                            start_y + pos as f32 * (row_h + gap),
                            row_w,
                            row_h,
                        );
                        if pos < self.drives.len() {
                            l.drive_cards.push((pos, r));
                        } else {
                            l.portable_cards.push((pos - self.drives.len(), r));
                        }
                    }
                    total_content_h = 68.0 + total_devs.max(1) as f32 * (row_h + gap) + 24.0;
                } else {
                    let gx_start = vp.x + 20.0;
                    let gy = vp.y + 44.0 - scroll_y;
                    let avail_w = (vp.w - 40.0).max(200.0);
                    let gap = 14.0;
                    let dcols = ((avail_w + gap) / (260.0 + gap)).floor().max(1.0) as usize;
                    let dcard_w = ((avail_w - gap * (dcols as f32 - 1.0)) / dcols as f32)
                        .clamp(220.0, 360.0);
                    let dcard_h = if matches!(view_mode, ViewMode::LargeIcons | ViewMode::ExtraLargeIcons) {
                        86.0
                    } else {
                        78.0
                    };
                    for pos in 0..total_devs {
                        let row = pos / dcols;
                        let col = pos % dcols;
                        let r = Rect::new(
                            gx_start + col as f32 * (dcard_w + gap),
                            gy + row as f32 * (dcard_h + gap),
                            dcard_w,
                            dcard_h,
                        );
                        if pos < self.drives.len() {
                            l.drive_cards.push((pos, r));
                        } else {
                            l.portable_cards.push((pos - self.drives.len(), r));
                        }
                    }
                    let d_rows = ((total_devs.max(1) + dcols - 1) / dcols) as f32;
                    total_content_h = 44.0 + d_rows * (dcard_h + gap) + 24.0;
                }
            }
            Location::Network => {
                let gx_start = vp.x + 20.0;
                let mut gy = vp.y + 12.0 - scroll_y;
                let inner_w = (vp.w - 40.0).max(200.0);

                // Network discovery status banner when no LAN computers were discovered
                if !self.network_banner_dismissed
                    && !self.network_has_discovered_computers
                    && !self.network_scanning
                {
                    let banner_h = 44.0;
                    l.network_banner_rect = Rect::new(gx_start, gy, inner_w, banner_h);
                    l.network_banner_dismiss =
                        Rect::new(gx_start + inner_w - 30.0, gy + 10.0, 24.0, 24.0);
                    l.network_banner_action =
                        Rect::new(gx_start + inner_w - 166.0, gy + 8.0, 128.0, 28.0);
                    gy += banner_h + 12.0;
                }

                // Native Windows Network action toolbar strip (wraps smoothly)
                let actions: &[(HitTarget, &str, &str, f32)] = &[
                    (HitTarget::NetworkMapDrive, glyph::MAP_DRIVE, t("Map network drive"), if is_tr() { 166.0 } else { 148.0 }),
                    (HitTarget::NetworkDisconnectDrive, glyph::DISCONNECT, t("Disconnect drive"), if is_tr() { 142.0 } else { 136.0 }),
                    (HitTarget::NetworkAddLocation, glyph::ADD, t("Add network location"), if is_tr() { 158.0 } else { 158.0 }),
                    (HitTarget::NetworkConnectUnc, glyph::LINK, t("Connect \\\\server"), if is_tr() { 146.0 } else { 136.0 }),
                    (HitTarget::NetworkSharingCenter, glyph::SETTINGS, t("Sharing Center"), if is_tr() { 142.0 } else { 124.0 }),
                ];
                let btn_h = 30.0;
                let btn_gap = 8.0;
                let mut bx = gx_start;
                for (target, icon, label, bw) in actions {
                    if bx > gx_start && bx + *bw > gx_start + inner_w {
                        bx = gx_start;
                        gy += btn_h + 8.0;
                    }
                    l.network_action_btns
                        .push((Rect::new(bx, gy, *bw, btn_h), target.clone(), *icon, *label));
                    bx += *bw + btn_gap;
                }
                gy += btn_h + 16.0;

                l.network_header_y = gy;

                // Group cards in Windows 11 Explorer order
                let card_w = 264.0;
                let card_h = 68.0;
                let gap = 14.0;
                let cols = ((vp.w - 40.0 + gap) / (card_w + gap)).floor().max(1.0) as usize;
                let groups = [
                    (NetworkCategory::Computer, t("Computer")),
                    (NetworkCategory::MediaDevice, t("Media Devices")),
                    (NetworkCategory::NetworkInfrastructure, t("Network Infrastructure")),
                    (NetworkCategory::NetworkLocation, t("Network locations")),
                ];
                for (cat, title) in groups {
                    let idxs: Vec<usize> = self
                        .network_items
                        .iter()
                        .enumerate()
                        .filter(|(_, item)| item.category == cat)
                        .map(|(i, _)| i)
                        .collect();
                    if idxs.is_empty() {
                        continue;
                    }
                    l.network_group_headers.push((gy, title));
                    gy += 30.0;
                    for (pos, idx) in idxs.iter().enumerate() {
                        let row = pos / cols;
                        let col = pos % cols;
                        let r = Rect::new(
                            gx_start + col as f32 * (card_w + gap),
                            gy + row as f32 * (card_h + gap),
                            card_w,
                            card_h,
                        );
                        l.network_cards.push((*idx, r));
                    }
                    let rows = ((idxs.len() + cols - 1) / cols) as f32;
                    gy += rows * (card_h + gap) + 18.0;
                }

                total_content_h = (gy + scroll_y - vp.y + 20.0).max(160.0);
            }
            Location::Directory(_)
            | Location::Gallery
            | Location::NetworkHost(_)
            | Location::Tag(_)
            | Location::ShellFolder { .. } => {
                let count = self.tab().entries.len();
                let (cell_w, cell_h) = self.grid_cell_size(view_mode, vp.w);
                let use_groups = self.tab().group_by_date
                    && matches!(loc, Location::Directory(_) | Location::Gallery)
                    && count > 0;
                let group_hdr_h = 32.0f32;

                if use_groups {
                    let cols = match view_mode {
                        ViewMode::Details | ViewMode::Content => 1usize,
                        _ => ((vp.w - 16.0) / cell_w).floor().max(1.0) as usize,
                    };
                    l.grid_cols = cols;

                    let mut runs: Vec<(&'static str, usize, usize)> = Vec::new();
                    let entries_ref = &self.tab().entries;
                    let mut i = 0;
                    while i < entries_ref.len() {
                        let (bucket, label) = date_group_bucket(entries_ref[i].modified_ft);
                        let start = i;
                        while i < entries_ref.len()
                            && date_group_bucket(entries_ref[i].modified_ft).0 == bucket
                        {
                            i += 1;
                        }
                        runs.push((label, start, i));
                    }

                    let mut cur_y = vp.y + 6.0 - scroll_y;
                    let row_step = match view_mode {
                        ViewMode::Details => ROW_H,
                        _ => cell_h,
                    };
                    for (label, start, end) in runs {
                        let grp_count = end - start;
                        if cur_y + group_hdr_h >= vp.y - 40.0 && cur_y <= vp.bottom() + 40.0 {
                            l.group_headers.push((cur_y, label.to_string(), grp_count));
                        }
                        cur_y += group_hdr_h;

                        match view_mode {
                            ViewMode::Details => {
                                for idx in start..end {
                                    let ry = cur_y + (idx - start) as f32 * row_step;
                                    if ry + ROW_H >= vp.y - 32.0 && ry <= vp.bottom() + 32.0 {
                                        l.item_rects.push((
                                            idx,
                                            Rect::new(vp.x + 6.0, ry, vp.w - 20.0, ROW_H - 2.0),
                                        ));
                                    }
                                }
                                cur_y += grp_count as f32 * row_step + 8.0;
                            }
                            ViewMode::Content => {
                                for idx in start..end {
                                    let ry = cur_y + (idx - start) as f32 * row_step;
                                    if ry + cell_h >= vp.y - 32.0 && ry <= vp.bottom() + 32.0 {
                                        l.item_rects.push((
                                            idx,
                                            Rect::new(
                                                vp.x + 8.0,
                                                ry,
                                                (vp.w - 24.0).max(160.0),
                                                cell_h - 4.0,
                                            ),
                                        ));
                                    }
                                }
                                cur_y += grp_count as f32 * row_step + 10.0;
                            }
                            _ => {
                                let rows = (grp_count + cols - 1) / cols;
                                for pos in 0..grp_count {
                                    let row = pos / cols;
                                    let col = pos % cols;
                                    let ry = cur_y + row as f32 * cell_h;
                                    if ry + cell_h >= vp.y - 32.0 && ry <= vp.bottom() + 32.0 {
                                        l.item_rects.push((
                                            start + pos,
                                            Rect::new(
                                                vp.x + 10.0 + col as f32 * cell_w,
                                                ry,
                                                cell_w - 6.0,
                                                cell_h - 4.0,
                                            ),
                                        ));
                                    }
                                }
                                cur_y += rows as f32 * cell_h + 10.0;
                            }
                        }
                    }
                    total_content_h = (cur_y + scroll_y - vp.y + 8.0).max(0.0);
                } else {
                    match view_mode {
                        ViewMode::Details => {
                            l.grid_cols = 1;
                            total_content_h = count as f32 * ROW_H + 8.0;
                            let first = (scroll_y / ROW_H).floor().max(0.0) as usize;
                            let visible = ((vp.h / ROW_H).ceil() as usize) + 2;
                            let end = (first + visible).min(count);
                            for i in first..end {
                                let y = vp.y + i as f32 * ROW_H - scroll_y;
                                l.item_rects
                                    .push((i, Rect::new(vp.x + 6.0, y, vp.w - 20.0, ROW_H - 2.0)));
                            }
                        }
                        ViewMode::Content => {
                            l.grid_cols = 1;
                            total_content_h = 16.0 + count as f32 * cell_h;
                            let first = ((scroll_y - 8.0) / cell_h).floor().max(0.0) as usize;
                            let visible = ((vp.h / cell_h).ceil() as usize) + 2;
                            let end = (first + visible).min(count);
                            for i in first..end {
                                let y = vp.y + 8.0 + i as f32 * cell_h - scroll_y;
                                l.item_rects
                                    .push((i, Rect::new(vp.x + 8.0, y, (vp.w - 24.0).max(160.0), cell_h - 4.0)));
                            }
                        }
                        _ => {
                            let cols = ((vp.w - 16.0) / cell_w).floor().max(1.0) as usize;
                            l.grid_cols = cols;
                            let rows = (count + cols - 1) / cols;
                            total_content_h = 16.0 + rows as f32 * cell_h;
                            let first_row = ((scroll_y - 8.0) / cell_h).floor().max(0.0) as usize;
                            let vis_rows = ((vp.h / cell_h).ceil() as usize) + 2;
                            let end_row = (first_row + vis_rows).min(rows);
                            for row in first_row..end_row {
                                for col in 0..cols {
                                    let i = row * cols + col;
                                    if i >= count {
                                        break;
                                    }
                                    let r = Rect::new(
                                        vp.x + 10.0 + col as f32 * cell_w,
                                        vp.y + 8.0 + row as f32 * cell_h - scroll_y,
                                        cell_w - 6.0,
                                        cell_h - 4.0,
                                    );
                                    l.item_rects.push((i, r));
                                }
                            }
                        }
                    }
                }
            }
        }

        l.max_scroll = (total_content_h - vp.h).max(0.0);
        if l.max_scroll > 0.0 && vp.h > 20.0 {
            let track_x = vp.right() - 10.0;
            l.scrollbar_track = Rect::new(track_x, vp.y + 4.0, 8.0, vp.h - 8.0);
            let ratio = (vp.h / total_content_h).clamp(0.08, 1.0);
            let thumb_h = (l.scrollbar_track.h * ratio).max(28.0);
            let scroll_ratio = (scroll_y / l.max_scroll).clamp(0.0, 1.0);
            let thumb_y = l.scrollbar_track.y + (l.scrollbar_track.h - thumb_h) * scroll_ratio;
            l.scrollbar_thumb = Rect::new(track_x + 2.0, thumb_y, 5.0, thumb_h);
        }

        // In-window command bar dropdown popover
        if self.dropdown != DropdownKind::None {
            let anchor_action = match self.dropdown {
                DropdownKind::NewMenu => ToolbarAction::New,
                DropdownKind::SortMenu => ToolbarAction::Sort,
                DropdownKind::ViewMenu => ToolbarAction::View,
                DropdownKind::FilterMenu => ToolbarAction::Filter,
                DropdownKind::MoreMenu => ToolbarAction::More,
                DropdownKind::None => ToolbarAction::New,
            };
            if let Some((ar, _, _)) = l.toolbar.iter().find(|(_, a, _)| *a == anchor_action) {
                let raw_items: Vec<(String, &'static str, Option<String>, bool, PopoverCheckStyle, PopoverItemAction)> =
                    match self.dropdown {
                        DropdownKind::NewMenu => self
                            .new_templates
                            .iter()
                            .enumerate()
                            .map(|(idx, t)| {
                                (
                                    t.label.clone(),
                                    "",
                                    Some(t.icon_key.clone()),
                                    false,
                                    PopoverCheckStyle::None,
                                    PopoverItemAction::NewFromTemplate(idx),
                                )
                            })
                            .collect(),
                        DropdownKind::SortMenu => {
                            let tab = self.tab();
                            vec![
                                (t("Name").into(), "", None, tab.sort_col == SortColumn::Name, PopoverCheckStyle::RadioDot, PopoverItemAction::SortBy(SortColumn::Name)),
                                (t("Date modified").into(), "", None, tab.sort_col == SortColumn::DateModified, PopoverCheckStyle::RadioDot, PopoverItemAction::SortBy(SortColumn::DateModified)),
                                (t("Date created").into(), "", None, tab.sort_col == SortColumn::DateCreated, PopoverCheckStyle::RadioDot, PopoverItemAction::SortBy(SortColumn::DateCreated)),
                                (t("Type").into(), "", None, tab.sort_col == SortColumn::FileType, PopoverCheckStyle::RadioDot, PopoverItemAction::SortBy(SortColumn::FileType)),
                                (t("Size").into(), "", None, tab.sort_col == SortColumn::Size, PopoverCheckStyle::RadioDot, PopoverItemAction::SortBy(SortColumn::Size)),
                                (t("Extension").into(), "", None, tab.sort_col == SortColumn::Extension, PopoverCheckStyle::RadioDot, PopoverItemAction::SortBy(SortColumn::Extension)),
                                (t("Ascending").into(), "", None, tab.sort_order == SortOrder::Ascending, PopoverCheckStyle::RadioDot, PopoverItemAction::SortOrder(SortOrder::Ascending)),
                                (t("Descending").into(), "", None, tab.sort_order == SortOrder::Descending, PopoverCheckStyle::RadioDot, PopoverItemAction::SortOrder(SortOrder::Descending)),
                                (t("Group by Date modified").into(), "", None, tab.group_by_date, PopoverCheckStyle::Checkmark, PopoverItemAction::ToggleGroupByDate),
                            ]
                        }
                        DropdownKind::ViewMenu => {
                            let tab = self.tab();
                            vec![
                                (t("Extra large icons").into(), glyph::GRID_VIEW, None, tab.view_mode == ViewMode::ExtraLargeIcons, PopoverCheckStyle::RadioDot, PopoverItemAction::SetView(ViewMode::ExtraLargeIcons)),
                                (t("Large icons").into(), glyph::GRID_VIEW, None, tab.view_mode == ViewMode::LargeIcons, PopoverCheckStyle::RadioDot, PopoverItemAction::SetView(ViewMode::LargeIcons)),
                                (t("Medium icons").into(), glyph::GRID_VIEW, None, tab.view_mode == ViewMode::MediumIcons, PopoverCheckStyle::RadioDot, PopoverItemAction::SetView(ViewMode::MediumIcons)),
                                (t("Small icons").into(), glyph::GRID_VIEW, None, tab.view_mode == ViewMode::SmallIcons, PopoverCheckStyle::RadioDot, PopoverItemAction::SetView(ViewMode::SmallIcons)),
                                (t("List").into(), glyph::LIST_VIEW, None, tab.view_mode == ViewMode::List, PopoverCheckStyle::RadioDot, PopoverItemAction::SetView(ViewMode::List)),
                                (t("Details").into(), glyph::LIST_VIEW, None, tab.view_mode == ViewMode::Details, PopoverCheckStyle::RadioDot, PopoverItemAction::SetView(ViewMode::Details)),
                                (t("Tiles").into(), glyph::GRID_VIEW, None, tab.view_mode == ViewMode::Tiles, PopoverCheckStyle::RadioDot, PopoverItemAction::SetView(ViewMode::Tiles)),
                                (t("Content").into(), glyph::LIST_VIEW, None, tab.view_mode == ViewMode::Content, PopoverCheckStyle::RadioDot, PopoverItemAction::SetView(ViewMode::Content)),
                                (t("Details pane").into(), glyph::DETAILS_PANE, None, self.details_pane_open, PopoverCheckStyle::Checkmark, PopoverItemAction::ToggleDetailsPane),
                                (t("Hidden items").into(), "", None, self.explorer_settings.show_hidden, PopoverCheckStyle::Checkmark, PopoverItemAction::ToggleShowHidden),
                                (t("File name extensions").into(), "", None, !self.explorer_settings.hide_file_ext, PopoverCheckStyle::Checkmark, PopoverItemAction::ToggleFileExtensions),
                                (t("Protected OS files").into(), "", None, self.explorer_settings.show_super_hidden, PopoverCheckStyle::Checkmark, PopoverItemAction::ToggleSuperHidden),
                            ]
                        }
                        DropdownKind::FilterMenu => {
                            let tab = self.tab();
                            vec![
                                (t("All items").into(), "", None, tab.filter_mode == FilterMode::All, PopoverCheckStyle::RadioDot, PopoverItemAction::SetFilter(FilterMode::All)),
                                (t("Folders only").into(), "", None, tab.filter_mode == FilterMode::FoldersOnly, PopoverCheckStyle::RadioDot, PopoverItemAction::SetFilter(FilterMode::FoldersOnly)),
                                (t("Documents").into(), "", None, tab.filter_mode == FilterMode::Documents, PopoverCheckStyle::RadioDot, PopoverItemAction::SetFilter(FilterMode::Documents)),
                                (t("Images").into(), "", None, tab.filter_mode == FilterMode::Images, PopoverCheckStyle::RadioDot, PopoverItemAction::SetFilter(FilterMode::Images)),
                                (t("Source code").into(), "", None, tab.filter_mode == FilterMode::Code, PopoverCheckStyle::RadioDot, PopoverItemAction::SetFilter(FilterMode::Code)),
                                (t("Large files (>10 MB)").into(), "", None, tab.filter_mode == FilterMode::LargeFiles, PopoverCheckStyle::RadioDot, PopoverItemAction::SetFilter(FilterMode::LargeFiles)),
                            ]
                        }
                        DropdownKind::MoreMenu => {
                            vec![
                                (t("Select all").into(), "", None, false, PopoverCheckStyle::None, PopoverItemAction::SelectAll),
                                (t("Select none").into(), "", None, false, PopoverCheckStyle::None, PopoverItemAction::SelectNone),
                                (t("Invert selection").into(), "", None, false, PopoverCheckStyle::None, PopoverItemAction::InvertSelection),
                                (t("Map network drive").into(), glyph::MAP_DRIVE, None, false, PopoverCheckStyle::None, PopoverItemAction::MapNetworkDrive),
                                (t("Disconnect network drive").into(), glyph::DISCONNECT, None, false, PopoverCheckStyle::None, PopoverItemAction::DisconnectNetworkDrive),
                                (t("Properties").into(), glyph::DOCUMENT, None, false, PopoverCheckStyle::None, PopoverItemAction::Properties),
                                (t("Options").into(), glyph::SETTINGS, None, false, PopoverCheckStyle::None, PopoverItemAction::FolderOptions),
                                (t("Quit completely").into(), glyph::CLOSE, None, false, PopoverCheckStyle::None, PopoverItemAction::QuitCompletely),
                            ]
                        }
                        DropdownKind::None => Vec::new(),
                    };

                let row_h = 30.0;
                let pw = match self.dropdown {
                    DropdownKind::NewMenu => 248.0,
                    DropdownKind::ViewMenu => 228.0,
                    DropdownKind::SortMenu => 214.0,
                    _ => 206.0,
                };
                let max_h = (height - ar.bottom() - 12.0).max(160.0);
                let ph = (raw_items.len() as f32 * row_h + 12.0).min(max_h);
                let px = ar.x.min(width - pw - 8.0);
                let py = ar.bottom() + 4.0;
                l.popover_rect = Rect::new(px, py, pw, ph);
                for (i, (label, g, icon_key, checked, check_style, act)) in raw_items.into_iter().enumerate() {
                    let ir = Rect::new(px + 6.0, py + 6.0 + i as f32 * row_h, pw - 12.0, row_h - 2.0);
                    if ir.bottom() <= l.popover_rect.bottom() - 2.0 {
                        l.popover_items.push(PopoverRow {
                            rect: ir,
                            label,
                            glyph: g,
                            icon_key,
                            checked,
                            check_style,
                            action: act,
                        });
                    }
                }
            }
        }

        self.layout = l;
    }

    pub fn hit_test(&self, x: f32, y: f32) -> HitTarget {
        let l = &self.layout;

        if self.restore_dialog_open {
            if l.restore_dialog_confirm.contains(x, y) {
                return HitTarget::RestoreDialogConfirm;
            }
            if l.restore_dialog_cancel.contains(x, y) || l.restore_dialog_close.contains(x, y) {
                return HitTarget::RestoreDialogCancel;
            }
            if !l.restore_dialog_rect.contains(x, y) {
                return HitTarget::RestoreDialogBackdrop;
            }
            return HitTarget::None;
        }

        if self.update_dialog_version.is_some() {
            if l.update_dialog_install.contains(x, y) {
                return HitTarget::UpdateDialogInstall;
            }
            if l.update_dialog_later.contains(x, y) || l.update_dialog_close.contains(x, y) {
                return HitTarget::UpdateDialogLater;
            }
            if !l.update_dialog_rect.contains(x, y) {
                return HitTarget::UpdateDialogBackdrop;
            }
            return HitTarget::None;
        }

        if self.quick_look.is_some() {
            if l.quick_look_close.contains(x, y) {
                return HitTarget::QuickLookClose;
            }
            if !l.quick_look_rect.contains(x, y) {
                return HitTarget::QuickLookBackdrop;
            }
            return HitTarget::None;
        }

        if self.dropdown != DropdownKind::None && l.popover_rect.contains(x, y) {
            for (i, row) in l.popover_items.iter().enumerate() {
                if row.rect.contains(x, y) {
                    return HitTarget::PopoverItem(i);
                }
            }
            return HitTarget::None;
        }

        if l.close_btn.contains(x, y) {
            return HitTarget::CloseBtn;
        }
        if l.max_btn.contains(x, y) {
            return HitTarget::MaximizeBtn;
        }
        if l.min_btn.contains(x, y) {
            return HitTarget::MinimizeBtn;
        }
        if l.new_tab_btn.contains(x, y) {
            return HitTarget::NewTabBtn;
        }
        if l.tab_viewport.contains(x, y) {
            for (i, (tr, cr)) in l.tabs.iter().enumerate().rev() {
                if tr.w <= 0.0 {
                    continue;
                }
                if cr.contains(x, y) {
                    return HitTarget::TabClose(i);
                }
                if tr.contains(x, y) {
                    return HitTarget::Tab(i);
                }
            }
        }
        if l.tab_strip.contains(x, y) {
            return HitTarget::TitleBarDragArea;
        }

        if l.nav_back.contains(x, y) {
            return HitTarget::NavBack;
        }
        if l.nav_forward.contains(x, y) {
            return HitTarget::NavForward;
        }
        if l.nav_up.contains(x, y) {
            return HitTarget::NavUp;
        }
        if l.nav_refresh.contains(x, y) {
            return HitTarget::NavRefresh;
        }
        if l.search_box.contains(x, y) {
            if !self.search_input.text.is_empty() && l.search_clear.contains(x, y) {
                return HitTarget::SearchClear;
            }
            return HitTarget::SearchBox;
        }
        if l.address_bar.contains(x, y) {
            if self.focused_input != FocusedInput::AddressBar {
                for (i, (br, _, _)) in l.breadcrumbs.iter().enumerate() {
                    if br.contains(x, y) {
                        return HitTarget::BreadcrumbSegment(i);
                    }
                }
            }
            return HitTarget::AddressBarEmpty;
        }

        if l.dual_btn.w > 0.0 && l.dual_btn.contains(x, y) {
            return HitTarget::DualPaneToggle;
        }
        if l.details_btn.w > 0.0 && l.details_btn.contains(x, y) {
            return HitTarget::DetailsPaneToggle;
        }
        if self.layout.details_pane_rect.w > 0.0 && self.layout.details_pane_rect.contains(x, y) {
            if l.details_hash_btn.w > 0.0 && l.details_hash_btn.contains(x, y) {
                return HitTarget::DetailsComputeHash;
            }
            for (i, (hr, _, _)) in l.details_hash_rows.iter().enumerate() {
                if hr.contains(x, y) {
                    return HitTarget::DetailsCopyHash(i);
                }
            }
        }
        if l.pane2_rect.w > 0.0 {
            if l.dual_splitter.contains(x, y) {
                return HitTarget::DualSplitter;
            }
            if l.pane2_up_btn.contains(x, y) {
                return HitTarget::Pane2Up;
            }
            if l.pane2_viewport.contains(x, y) {
                for (idx, r) in &l.pane2_items {
                    if r.contains(x, y) {
                        return HitTarget::Pane2Item(*idx);
                    }
                }
                return HitTarget::Pane2Area;
            }
        }
        for (r, act, enabled) in &l.toolbar {
            if *enabled && r.contains(x, y) {
                return HitTarget::Toolbar(*act);
            }
        }

        if l.sidebar_splitter.contains(x, y) {
            return HitTarget::SidebarSplitter;
        }
        if l.sidebar_rect.contains(x, y) {
            for (r, target) in &l.sidebar_chevrons {
                if r.contains(x, y) {
                    return target.clone();
                }
            }
            for (r, key) in &l.sidebar_items {
                if r.contains(x, y) {
                    return HitTarget::Sidebar(key.clone());
                }
            }
        }

        if l.status_details_btn.contains(x, y) {
            return HitTarget::StatusDetailsBtn;
        }
        if l.status_grid_btn.contains(x, y) {
            return HitTarget::StatusGridBtn;
        }
        if l.status_update_btn.contains(x, y) {
            return HitTarget::StatusUpdateBtn;
        }
        if l.status_restore_btn.contains(x, y) {
            return HitTarget::StatusRestoreBtn;
        }

        for (r, idx) in &l.col_resizers {
            if r.contains(x, y) {
                return HitTarget::ColResize(*idx);
            }
        }
        for (r, col, _) in &l.header_cols {
            if r.contains(x, y) {
                return HitTarget::ColHeader(*col);
            }
        }

        if l.max_scroll > 0.0 {
            if l.scrollbar_thumb.contains(x, y) {
                return HitTarget::ScrollbarThumb;
            }
            if l.scrollbar_track.contains(x, y) {
                return HitTarget::ScrollbarTrack;
            }
        }

        for (r, target, _, _) in &l.search_pills {
            if r.contains(x, y) {
                return target.clone();
            }
        }
        if l.list_viewport.contains(x, y) {
            for (i, r) in &l.home_cards {
                if r.contains(x, y) {
                    return HitTarget::HomeQuickCard(*i);
                }
            }
            for (i, r) in &l.home_favorite_rows {
                if r.contains(x, y) {
                    return HitTarget::HomeFavoriteRow(*i);
                }
            }
            for (i, r) in &l.home_shared_rows {
                if r.contains(x, y) {
                    return HitTarget::HomeSharedRow(*i);
                }
            }
            for (i, r) in &l.drive_cards {
                if r.contains(x, y) {
                    return HitTarget::DriveCard(*i);
                }
            }
            for (i, r) in &l.portable_cards {
                if r.contains(x, y) {
                    return HitTarget::PortableDeviceCard(*i);
                }
            }
            if l.network_banner_rect.w > 0.0 {
                if l.network_banner_dismiss.contains(x, y) {
                    return HitTarget::NetworkBannerDismiss;
                }
                if l.network_banner_action.contains(x, y) {
                    return HitTarget::NetworkBannerAction;
                }
            }
            for (r, target, _, _) in &l.network_action_btns {
                if r.contains(x, y) {
                    return target.clone();
                }
            }
            for (i, r) in &l.network_cards {
                if r.contains(x, y) {
                    return HitTarget::NetworkCard(*i);
                }
            }
            for (i, r) in &l.item_rects {
                if r.contains(x, y) {
                    return HitTarget::FileItem(*i);
                }
            }
            return HitTarget::ContentEmpty;
        }

        HitTarget::None
    }

    pub fn marquee_rect(&self) -> Option<Rect> {
        let (x1, y1) = self.marquee_start?;
        let (x2, y2) = self.marquee_current?;
        if (x2 - x1).abs() < 3.0 && (y2 - y1).abs() < 3.0 {
            return None;
        }
        Some(Rect::from_points(x1, y1, x2, y2))
    }

    pub fn select_by_marquee(&mut self) {
        let Some(mr) = self.marquee_rect() else {
            return;
        };
        let mut hits = HashSet::new();
        for (i, r) in &self.layout.item_rects {
            let intersects =
                !(r.right() < mr.x || r.x > mr.right() || r.bottom() < mr.y || r.y > mr.bottom());
            if intersects {
                hits.insert(*i);
            }
        }
        let first = hits.iter().copied().min();
        let tab = self.tab_mut();
        tab.selected = hits;
        tab.focused_idx = first;
    }

    pub fn render(&mut self, surface: &mut WindowSurface, core: &GraphicsCore) {
        let w = surface.width_dip();
        let h = surface.height_dip();
        self.compute_layout(w, h, core);
        let p = self.palette;

        surface.begin_frame();

        // Pure translucent surfaces matching `Translucent Explorer11`
        surface.fill_rect(Rect::new(0.0, TAB_BAR_H, w, NAV_BAR_H).to_d2d(), p.nav_bar_bg);
        surface.fill_rect(
            Rect::new(0.0, TAB_BAR_H + NAV_BAR_H, w, CMD_BAR_H).to_d2d(),
            p.command_bar_bg,
        );
        surface.draw_line(
            0.0,
            TAB_BAR_H + NAV_BAR_H + CMD_BAR_H,
            w,
            TAB_BAR_H + NAV_BAR_H + CMD_BAR_H,
            p.divider,
            1.0,
        );

        self.render_tabs(surface, core);
        self.render_caption_buttons(surface, core);
        self.render_nav_bar(surface, core);
        self.render_command_bar(surface, core);
        self.render_sidebar(surface, core);
        self.render_content(surface, core);
        if self.layout.pane2_rect.w > 0.0 {
            self.render_dual_pane2(surface, core);
        }
        if self.layout.details_pane_rect.w > 0.0 {
            self.render_details_pane(surface, core);
        }
        self.render_status_bar(surface, core);

        if self.drag_overlay.is_some() {
            self.render_drag_overlay(surface, core, w, h);
        }
        if self.quick_look.is_some() {
            self.render_quick_look(surface, core);
        }
        if self.update_dialog_version.is_some() {
            self.render_update_dialog(surface, core);
        }
        if self.restore_dialog_open {
            self.render_restore_dialog(surface, core);
        }
        if self.dropdown != DropdownKind::None {
            self.render_popover(surface, core);
        }

        let _ = surface.end_frame();
    }

    fn render_tabs(&mut self, surface: &mut WindowSurface, core: &GraphicsCore) {
        let p = self.palette;
        let tabs_info: Vec<(Rect, Rect, String, Location, bool)> = self
            .layout
            .tabs
            .iter()
            .enumerate()
            .map(|(i, (tr, cr))| {
                (
                    *tr,
                    *cr,
                    self.tabs[i].title.clone(),
                    self.tabs[i].location.clone(),
                    i == self.active_tab,
                )
            })
            .collect();

        let vp = self.layout.tab_viewport;
        surface.push_clip(Rect::new(vp.x - 2.0, 0.0, vp.w + 4.0, TAB_BAR_H).to_d2d());
        for pass_active in [false, true] {
            for (i, (tr, cr, title, loc, is_active)) in tabs_info.iter().enumerate() {
                if *is_active != pass_active || tr.w <= 0.0 {
                    continue;
                }
                let is_hover = self.hover == HitTarget::Tab(i) || self.hover == HitTarget::TabClose(i);
                if *is_active {
                    let ext = Rect::new(tr.x, tr.y, tr.w, tr.h + 10.0);
                    surface.fill_rounded_rect(ext.to_d2d(), 8.0, p.active_tab_bg);
                    surface.stroke_rounded_rect(ext.to_d2d(), 8.0, p.divider, 1.0);
                } else if is_hover {
                    surface.fill_rounded_rect(
                        Rect::new(tr.x, tr.y + 2.0, tr.w, tr.h - 4.0).to_d2d(),
                        7.0,
                        p.hover_bg,
                    );
                } else if i + 1 != self.active_tab && i + 1 < tabs_info.len() {
                    surface.draw_line(
                        tr.right() + 1.0,
                        tr.y + 9.0,
                        tr.right() + 1.0,
                        tr.bottom() - 9.0,
                        p.divider,
                        1.0,
                    );
                }

                let icon_rect = Rect::new(tr.x + 10.0, tr.y + 8.0, 16.0, 16.0);
                let icon_key = location_icon_key(loc);
                surface.draw_shell_icon(&icon_key, false, icon_rect.to_d2d(), 1.0, core);

                let title_rect = Rect::new(tr.x + 32.0, tr.y, (tr.w - 62.0).max(20.0), tr.h);
                surface.draw_text(
                    title,
                    title_rect.to_d2d(),
                    if *is_active { TextStyle::SemiBold } else { TextStyle::Caption },
                    if *is_active { p.text_primary } else { p.text_secondary },
                    core,
                );

                if *is_active || is_hover {
                    if self.hover == HitTarget::TabClose(i) {
                        surface.fill_rounded_rect(cr.to_d2d(), 4.0, p.hover_bg);
                    }
                    surface.draw_text(
                        glyph::CLOSE,
                        cr.to_d2d(),
                        TextStyle::Glyph10,
                        p.text_secondary,
                        core,
                    );
                }
            }
        }
        surface.pop_clip();

        let w = self.layout.width;
        if let Some((tr, _, _, _, _)) = tabs_info.get(self.active_tab) {
            if tr.w > 0.0 {
                if tr.x > 0.0 {
                    surface.draw_line(0.0, TAB_BAR_H + 0.5, tr.x, TAB_BAR_H + 0.5, p.stroke_card, 1.0);
                }
                if tr.right() < w {
                    surface.draw_line(tr.right(), TAB_BAR_H + 0.5, w, TAB_BAR_H + 0.5, p.stroke_card, 1.0);
                }
            } else {
                surface.draw_line(0.0, TAB_BAR_H + 0.5, w, TAB_BAR_H + 0.5, p.stroke_card, 1.0);
            }
        }

        let ntr = self.layout.new_tab_btn;
        let nt_pressed = self.pressed == Some(HitTarget::NewTabBtn);
        if nt_pressed {
            surface.fill_rounded_rect(ntr.to_d2d(), 5.0, p.pressed_bg);
            surface.stroke_rounded_rect(ntr.to_d2d(), 5.0, p.stroke_control, 1.0);
        } else if self.hover == HitTarget::NewTabBtn {
            surface.fill_rounded_rect(ntr.to_d2d(), 5.0, p.hover_bg);
        }
        let nt_draw = Rect::new(ntr.x, ntr.y + if nt_pressed { 1.0 } else { 0.0 }, ntr.w, ntr.h);
        surface.draw_text(glyph::ADD, nt_draw.to_d2d(), TextStyle::Glyph12, p.text_primary, core);
    }

    fn render_caption_buttons(&self, surface: &WindowSurface, core: &GraphicsCore) {
        let p = self.palette;
        let l = &self.layout;

        if self.hover == HitTarget::MinimizeBtn {
            surface.fill_rect(l.min_btn.to_d2d(), p.hover_bg);
        }
        surface.draw_text(glyph::MINIMIZE, l.min_btn.to_d2d(), TextStyle::Glyph10, p.text_primary, core);

        if self.hover == HitTarget::MaximizeBtn {
            surface.fill_rect(l.max_btn.to_d2d(), p.hover_bg);
        }
        let max_g = if self.is_maximized {
            glyph::RESTORE
        } else {
            glyph::MAXIMIZE
        };
        surface.draw_text(max_g, l.max_btn.to_d2d(), TextStyle::Glyph10, p.text_primary, core);

        let close_fg = if self.hover == HitTarget::CloseBtn {
            let bg = if self.pressed == Some(HitTarget::CloseBtn) {
                p.close_pressed_bg
            } else {
                p.close_hover_bg
            };
            surface.fill_rect(l.close_btn.to_d2d(), bg);
            windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F {
                r: 1.0,
                g: 1.0,
                b: 1.0,
                a: 1.0,
            }
        } else {
            p.text_primary
        };
        surface.draw_text(glyph::CLOSE, l.close_btn.to_d2d(), TextStyle::Glyph10, close_fg, core);
    }

    fn render_nav_bar(&mut self, surface: &mut WindowSurface, core: &GraphicsCore) {
        let p = self.palette;
        let tab_back = self.tab().can_go_back();
        let tab_fwd = self.tab().can_go_forward();
        let tab_up = self.tab().location.parent().is_some();
        let tab_loc = self.tab().location.clone();
        let tab_title = self.tab().title.clone();

        let nav_btns = [
            (self.layout.nav_back, HitTarget::NavBack, glyph::BACK, tab_back),
            (self.layout.nav_forward, HitTarget::NavForward, glyph::FORWARD, tab_fwd),
            (self.layout.nav_up, HitTarget::NavUp, glyph::UP, tab_up),
            (self.layout.nav_refresh, HitTarget::NavRefresh, glyph::REFRESH, true),
        ];

        for (r, target, g, enabled) in nav_btns {
            let is_pressed = enabled && self.pressed == Some(target.clone());
            if is_pressed {
                surface.fill_rounded_rect(r.to_d2d(), 5.0, p.accent_wash);
                surface.stroke_rounded_rect(r.to_d2d(), 5.0, p.stroke_control, 1.0);
            } else if enabled && self.hover == target {
                surface.fill_rounded_rect(r.to_d2d(), 5.0, p.hover_bg);
            }
            let draw_r = Rect::new(r.x, r.y + if is_pressed { 1.0 } else { 0.0 }, r.w, r.h);
            let color = if enabled { p.text_primary } else { p.text_disabled };
            surface.draw_text(g, draw_r.to_d2d(), TextStyle::Glyph12, color, core);
        }

        let ab = self.layout.address_bar;
        let addr_focused = self.focused_input == FocusedInput::AddressBar;
        surface.fill_rounded_rect(
            ab.to_d2d(),
            6.0,
            if addr_focused { p.input_bg_focused } else { p.input_bg },
        );
        surface.stroke_rounded_rect(
            ab.to_d2d(),
            6.0,
            if addr_focused { p.accent } else { p.stroke_control },
            1.0,
        );

        let lead_icon = Rect::new(ab.x + 8.0, ab.y + 7.0, 16.0, 16.0);
        let lead_key = location_icon_key(&tab_loc);
        surface.draw_shell_icon(&lead_key, false, lead_icon.to_d2d(), 1.0, core);

        if addr_focused {
            self.render_text_input(
                surface,
                core,
                &self.address_input,
                Rect::new(ab.x + 28.0, ab.y, ab.w - 36.0, ab.h),
                TextStyle::Caption,
                "",
                true,
            );
        } else {
            surface.draw_text(
                glyph::CHEVRON_RIGHT,
                Rect::new(ab.x + 28.0, ab.y + 2.0, 12.0, 26.0).to_d2d(),
                TextStyle::Glyph10,
                p.text_secondary,
                core,
            );
            let crumbs = self.layout.breadcrumbs.clone();
            for (i, (br, label, _)) in crumbs.iter().enumerate() {
                if self.hover == HitTarget::BreadcrumbSegment(i) {
                    surface.fill_rounded_rect(br.to_d2d(), 4.0, p.hover_bg);
                }
                surface.draw_text(
                    label,
                    Rect::new(br.x + 7.0, br.y, br.w - 14.0, br.h).to_d2d(),
                    TextStyle::Caption,
                    p.text_primary,
                    core,
                );
                let chev = Rect::new(br.right() + 1.0, br.y, 12.0, br.h);
                surface.draw_text(
                    glyph::CHEVRON_RIGHT,
                    chev.to_d2d(),
                    TextStyle::Glyph10,
                    p.text_secondary,
                    core,
                );
            }
        }

        let sb = self.layout.search_box;
        let search_focused = self.focused_input == FocusedInput::SearchBox;
        surface.fill_rounded_rect(
            sb.to_d2d(),
            6.0,
            if search_focused { p.input_bg_focused } else { p.input_bg },
        );
        surface.stroke_rounded_rect(
            sb.to_d2d(),
            6.0,
            if search_focused { p.accent } else { p.stroke_control },
            1.0,
        );

        let placeholder = if is_tr() {
            format!("{} klasöründe ara", tab_title)
        } else {
            format!("Search {}", tab_title)
        };
        self.render_text_input(
            surface,
            core,
            &self.search_input,
            Rect::new(sb.x + 12.0, sb.y, sb.w - 42.0, sb.h),
            TextStyle::Caption,
            &placeholder,
            search_focused,
        );

        if !self.search_input.text.is_empty() {
            if self.hover == HitTarget::SearchClear {
                surface.fill_rounded_rect(self.layout.search_clear.to_d2d(), 4.0, p.hover_bg);
            }
            surface.draw_text(
                glyph::CLEAR,
                self.layout.search_clear.to_d2d(),
                TextStyle::Glyph10,
                p.text_secondary,
                core,
            );
        } else {
            let si = Rect::new(sb.right() - 28.0, sb.y + 6.0, 18.0, 18.0);
            surface.draw_text(glyph::SEARCH, si.to_d2d(), TextStyle::Glyph12, p.text_secondary, core);
        }
    }

    fn render_command_bar(&self, surface: &WindowSurface, core: &GraphicsCore) {
        let p = self.palette;
        let l = &self.layout;

        let div_top = TAB_BAR_H + NAV_BAR_H + 10.0;
        let div_bot = TAB_BAR_H + NAV_BAR_H + 32.0;
        if let Some((new_r, _, _)) = l.toolbar.iter().find(|(_, a, _)| *a == ToolbarAction::New) {
            surface.draw_line(new_r.right() + 7.0, div_top, new_r.right() + 7.0, div_bot, p.divider, 1.0);
        }
        if let Some((del_r, _, _)) = l.toolbar.iter().find(|(_, a, _)| *a == ToolbarAction::Delete) {
            surface.draw_line(del_r.right() + 7.0, div_top, del_r.right() + 7.0, div_bot, p.divider, 1.0);
        }

        let draw_twotone_clip = |g: &str, rect: Rect, style: TextStyle, clip: Option<Rect>, enabled: bool| {
            let base = if enabled { p.text_primary } else { p.text_disabled };
            surface.draw_text(g, rect.to_d2d(), style, base, core);
            if enabled {
                if let Some(cr) = clip {
                    surface.push_clip(cr.to_d2d());
                    surface.draw_text(g, rect.to_d2d(), style, p.accent, core);
                    surface.pop_clip();
                }
            }
        };

        for (r, action, enabled) in &l.toolbar {
            let is_hover = *enabled && self.hover == HitTarget::Toolbar(*action);
            let is_pressed = *enabled && self.pressed == Some(HitTarget::Toolbar(*action));
            let is_open = matches!(
                (*action, self.dropdown),
                (ToolbarAction::New, DropdownKind::NewMenu)
                    | (ToolbarAction::Sort, DropdownKind::SortMenu)
                    | (ToolbarAction::View, DropdownKind::ViewMenu)
                    | (ToolbarAction::Filter, DropdownKind::FilterMenu)
                    | (ToolbarAction::More, DropdownKind::MoreMenu)
            );
            if is_pressed {
                surface.fill_rounded_rect(r.to_d2d(), 5.0, p.accent_wash);
                surface.stroke_rounded_rect(r.to_d2d(), 5.0, p.stroke_control, 1.0);
            } else if is_hover || is_open {
                surface.fill_rounded_rect(r.to_d2d(), 5.0, p.hover_bg);
            }
            let dy = if is_pressed { 1.0 } else { 0.0 };
            let dr = Rect::new(r.x, r.y + dy, r.w, r.h);

            let fg = if *enabled { p.text_primary } else { p.text_disabled };
            match action {
                ToolbarAction::New => {
                    let circle = Rect::new(dr.x + 9.0, dr.y + 7.0, 18.0, 18.0);
                    let accent_fg = if *enabled { p.accent } else { p.text_disabled };
                    surface.stroke_rounded_rect(circle.to_d2d(), 9.0, accent_fg, 1.3);
                    surface.draw_text(glyph::ADD, circle.to_d2d(), TextStyle::Glyph10, accent_fg, core);
                    surface.draw_text(t("New"), Rect::new(dr.x + 33.0, dr.y, 38.0, dr.h).to_d2d(), TextStyle::Caption, fg, core);
                    surface.draw_text(glyph::CHEVRON_DOWN, Rect::new(dr.right() - 20.0, dr.y, 16.0, dr.h).to_d2d(), TextStyle::Glyph10, p.text_secondary, core);
                }
                ToolbarAction::Cut => {
                    let handle_clip = Rect::new(dr.x, dr.y + dr.h * 0.54, dr.w, dr.h * 0.46);
                    draw_twotone_clip(glyph::CUT, dr, TextStyle::Glyph14, Some(handle_clip), *enabled);
                }
                ToolbarAction::Copy => surface.draw_text(glyph::COPY, dr.to_d2d(), TextStyle::Glyph14, fg, core),
                ToolbarAction::Paste => {
                    let paste_fg = if *enabled { p.accent } else { p.text_disabled };
                    surface.draw_text(glyph::PASTE, dr.to_d2d(), TextStyle::Glyph14, paste_fg, core);
                }
                ToolbarAction::Rename => surface.draw_text(glyph::RENAME, dr.to_d2d(), TextStyle::Glyph14, fg, core),
                ToolbarAction::Share => surface.draw_text(glyph::SHARE, dr.to_d2d(), TextStyle::Glyph14, fg, core),
                ToolbarAction::Delete => surface.draw_text(glyph::DELETE, dr.to_d2d(), TextStyle::Glyph14, fg, core),
                ToolbarAction::EmptyRecycleBin => {
                    surface.draw_text(glyph::DELETE, Rect::new(dr.x + 8.0, dr.y, 18.0, dr.h).to_d2d(), TextStyle::Glyph14, fg, core);
                    surface.draw_text(t("Empty bin"), Rect::new(dr.x + 28.0, dr.y, (dr.w - 34.0).max(24.0), dr.h).to_d2d(), TextStyle::Caption, fg, core);
                }
                ToolbarAction::RestoreRecycleBin => {
                    let ic_col = if *enabled { p.accent } else { p.text_disabled };
                    surface.draw_text(glyph::UNDO, Rect::new(dr.x + 8.0, dr.y, 18.0, dr.h).to_d2d(), TextStyle::Glyph14, ic_col, core);
                    surface.draw_text(t("Restore items"), Rect::new(dr.x + 28.0, dr.y, (dr.w - 34.0).max(24.0), dr.h).to_d2d(), TextStyle::Caption, fg, core);
                }
                ToolbarAction::More => surface.draw_text(glyph::MORE, dr.to_d2d(), TextStyle::Glyph14, p.text_primary, core),
                ToolbarAction::Sort | ToolbarAction::View | ToolbarAction::Filter => {
                    let g_rect = Rect::new(dr.x + 6.0, dr.y, 20.0, dr.h);
                    let (g, label, clip) = match action {
                        ToolbarAction::Sort => (
                            glyph::SORT,
                            t("Sort"),
                            Some(Rect::new(g_rect.x + g_rect.w * 0.52, g_rect.y, g_rect.w * 0.48, g_rect.h)),
                        ),
                        ToolbarAction::View => (
                            glyph::VIEW,
                            t("View"),
                            Some(Rect::new(g_rect.x + g_rect.w * 0.53, g_rect.y + g_rect.h * 0.52, g_rect.w * 0.47, g_rect.h * 0.48)),
                        ),
                        _ => (glyph::FILTER, t("Filter"), None),
                    };
                    draw_twotone_clip(g, g_rect, TextStyle::Glyph14, clip, true);
                    surface.draw_text(label, Rect::new(dr.x + 30.0, dr.y, (dr.w - 48.0).max(24.0), dr.h).to_d2d(), TextStyle::Caption, fg, core);
                    surface.draw_text(glyph::CHEVRON_DOWN, Rect::new(dr.right() - 18.0, dr.y, 14.0, dr.h).to_d2d(), TextStyle::Glyph10, p.text_secondary, core);
                }
            }
        }

        // Right-aligned Dual Pane + Details pane toggle buttons
        let db_tog = l.dual_btn;
        if db_tog.w > 0.0 {
            let active = self.dual_pane;
            let hover = self.hover == HitTarget::DualPaneToggle;
            let pressed = self.pressed == Some(HitTarget::DualPaneToggle);
            if pressed {
                surface.fill_rounded_rect(db_tog.to_d2d(), 5.0, p.accent_wash);
                surface.stroke_rounded_rect(db_tog.to_d2d(), 5.0, p.stroke_control, 1.0);
            } else if active {
                surface.fill_rounded_rect(db_tog.to_d2d(), 5.0, p.selected_bg);
                surface.stroke_rounded_rect(db_tog.to_d2d(), 5.0, p.stroke_control, 1.0);
            } else if hover {
                surface.fill_rounded_rect(db_tog.to_d2d(), 5.0, p.hover_bg);
            }
            surface.draw_text(
                glyph::SPLIT_PANE,
                Rect::new(db_tog.x, db_tog.y + if pressed { 1.0 } else { 0.0 }, db_tog.w, db_tog.h).to_d2d(),
                TextStyle::Glyph14,
                if active { p.accent } else { p.text_primary },
                core,
            );
        }
        let det = l.details_btn;
        if det.w > 0.0 {
            let active = self.details_pane_open;
            let hover = self.hover == HitTarget::DetailsPaneToggle;
            let det_pressed = self.pressed == Some(HitTarget::DetailsPaneToggle);
            if det_pressed {
                surface.fill_rounded_rect(det.to_d2d(), 5.0, p.accent_wash);
                surface.stroke_rounded_rect(det.to_d2d(), 5.0, p.stroke_control, 1.0);
            } else if active {
                surface.fill_rounded_rect(det.to_d2d(), 5.0, p.selected_bg);
                surface.stroke_rounded_rect(det.to_d2d(), 5.0, p.stroke_control, 1.0);
            } else if hover {
                surface.fill_rounded_rect(det.to_d2d(), 5.0, p.hover_bg);
            }
            let ddy = if det_pressed { 1.0 } else { 0.0 };
            surface.draw_text(glyph::DETAILS_PANE, Rect::new(det.x + 8.0, det.y + ddy, 18.0, det.h).to_d2d(), TextStyle::Glyph14, if active { p.accent } else { p.text_primary }, core);
            surface.draw_text(t("Details"), Rect::new(det.x + 30.0, det.y + ddy, (det.w - 34.0).max(30.0), det.h).to_d2d(), TextStyle::Caption, p.text_primary, core);
        }
    }

    fn render_sidebar(&mut self, surface: &mut WindowSurface, core: &GraphicsCore) {
        let p = self.palette;
        let sb_rect = self.layout.sidebar_rect;
        surface.fill_rect(sb_rect.to_d2d(), p.sidebar_bg);
        surface.push_clip(sb_rect.to_d2d());

        let cur_loc = self.tab().location.clone();
        let items: Vec<(Rect, SidebarKey)> = self.layout.sidebar_items.clone();

        for (r, key) in items {
            let is_hover = self.hover == HitTarget::Sidebar(key.clone());
            let is_active = match (&key, &cur_loc) {
                (SidebarKey::Home, Location::Home) => true,
                (SidebarKey::Gallery, Location::Gallery) => true,
                (SidebarKey::ThisPc, Location::ThisPc) => true,
                (SidebarKey::Network, Location::Network | Location::NetworkHost(_)) => true,
                (SidebarKey::QuickAccessItem(i), Location::Directory(d)) => {
                    self.quick_access.get(*i).map(|q| &q.path == d).unwrap_or(false)
                }
                (SidebarKey::OneDrive, Location::Directory(d)) => {
                    self.onedrive_path.as_ref().map(|o| o == d).unwrap_or(false)
                }
                (SidebarKey::CloudProvider(i), Location::Directory(d)) => {
                    self.cloud_providers.get(*i).map(|c| &c.path == d).unwrap_or(false)
                }
                (SidebarKey::TagDot(tid), Location::Tag(id)) => tid == id,
                (SidebarKey::Drive(i), Location::Directory(d)) => {
                    self.drives.get(*i).map(|dr| &dr.root == d).unwrap_or(false)
                }
                (SidebarKey::TreeFolder { path, .. }, Location::Directory(d)) => path == d,
                (SidebarKey::PortableDevice(i), Location::ShellFolder { trail, .. }) => {
                    if let (Some(pd), Some((_, root_pidl))) =
                        (self.portable_devices.get(*i), trail.first())
                    {
                        &pd.pidl_bytes == root_pidl
                    } else {
                        false
                    }
                }
                _ => false,
            };

            if is_active {
                surface.fill_rounded_rect(r.to_d2d(), 5.0, p.selected_bg);
                let pill = Rect::new(r.x + 1.0, r.y + 7.0, 3.0, r.h - 14.0);
                surface.fill_rounded_rect(pill.to_d2d(), 1.5, p.accent);
            } else if is_hover {
                surface.fill_rounded_rect(r.to_d2d(), 5.0, p.hover_bg);
            }

            let icon_x = r.x + 22.0;
            let text_x = r.x + 46.0;
            let child_icon_x = r.x + 32.0;
            let child_text_x = r.x + 56.0;

            match key {
                SidebarKey::Home => {
                    surface.draw_shell_icon("__HOME__", false, Rect::new(icon_x, r.y + 7.0, 16.0, 16.0).to_d2d(), 1.0, core);
                    surface.draw_text(t("Home"), Rect::new(text_x, r.y, (r.right() - text_x - 6.0).max(20.0), r.h).to_d2d(), if is_active { TextStyle::SemiBold } else { TextStyle::Caption }, p.text_primary, core);
                }
                SidebarKey::Gallery => {
                    surface.draw_shell_icon("__GALLERY__", false, Rect::new(icon_x, r.y + 7.0, 16.0, 16.0).to_d2d(), 1.0, core);
                    surface.draw_text(t("Gallery"), Rect::new(text_x, r.y, (r.right() - text_x - 6.0).max(20.0), r.h).to_d2d(), if is_active { TextStyle::SemiBold } else { TextStyle::Caption }, p.text_primary, core);
                }
                SidebarKey::QuickAccessItem(i) => {
                    if let Some(item) = self.quick_access.get(i).cloned() {
                        if i == 0 {
                            surface.draw_line(r.x + 8.0, r.y - 5.0, r.right() - 8.0, r.y - 5.0, p.divider, 1.0);
                        }
                        let icon_key = format!("__PATH__:{}", item.path.to_string_lossy());
                        surface.draw_shell_icon(&icon_key, false, Rect::new(child_icon_x, r.y + 7.0, 16.0, 16.0).to_d2d(), 1.0, core);
                        surface.draw_text(&item.name, Rect::new(child_text_x, r.y, (r.right() - child_text_x - 22.0).max(20.0), r.h).to_d2d(), if is_active { TextStyle::SemiBold } else { TextStyle::Caption }, p.text_primary, core);
                        if item.pinned {
                            surface.draw_text(glyph::PIN, Rect::new(r.right() - 20.0, r.y, 14.0, r.h).to_d2d(), TextStyle::Glyph10, p.text_disabled, core);
                        }
                    }
                }
                SidebarKey::OneDrive => {
                    surface.draw_line(r.x + 8.0, r.y - 5.0, r.right() - 8.0, r.y - 5.0, p.divider, 1.0);
                    if let Some(od_path) = self.onedrive_path.clone() {
                        let icon_key = format!("__PATH__:{}", od_path.to_string_lossy());
                        surface.draw_shell_icon(&icon_key, false, Rect::new(icon_x, r.y + 7.0, 16.0, 16.0).to_d2d(), 1.0, core);
                    } else {
                        surface.draw_text(glyph::CLOUD, Rect::new(icon_x, r.y, 18.0, r.h).to_d2d(), TextStyle::Glyph14, p.text_primary, core);
                    }
                    surface.draw_text("OneDrive", Rect::new(text_x, r.y, (r.right() - text_x - 6.0).max(20.0), r.h).to_d2d(), if is_active { TextStyle::SemiBold } else { TextStyle::Caption }, p.text_primary, core);
                }
                SidebarKey::CloudProvider(i) => {
                    if let Some(cp) = self.cloud_providers.get(i).cloned() {
                        if i == 0 && self.onedrive_path.is_none() {
                            surface.draw_line(r.x + 8.0, r.y - 5.0, r.right() - 8.0, r.y - 5.0, p.divider, 1.0);
                        }
                        let s = cp.path.to_string_lossy();
                        let icon_key = if s.len() <= 3 && s.as_bytes().get(1) == Some(&b':') {
                            format!("__DRIVE__:{}", s)
                        } else {
                            format!("__PATH__:{}", s)
                        };
                        surface.draw_shell_icon(&icon_key, false, Rect::new(icon_x, r.y + 7.0, 16.0, 16.0).to_d2d(), 1.0, core);
                        surface.draw_text(&cp.name, Rect::new(text_x, r.y, (r.right() - text_x - 6.0).max(20.0), r.h).to_d2d(), if is_active { TextStyle::SemiBold } else { TextStyle::Caption }, p.text_primary, core);
                    }
                }
                SidebarKey::ThisPc => {
                    let chev = if self.this_pc_expanded { glyph::CHEVRON_DOWN } else { glyph::CHEVRON_RIGHT };
                    if self.hover == HitTarget::SidebarThisPcChevron {
                        surface.fill_rounded_rect(Rect::new(r.x + 2.0, r.y + 4.0, 20.0, r.h - 8.0).to_d2d(), 4.0, p.hover_bg);
                    }
                    surface.draw_text(chev, Rect::new(r.x + 6.0, r.y, 12.0, r.h).to_d2d(), TextStyle::Glyph10, p.text_secondary, core);
                    surface.draw_shell_icon("__THIS_PC__", false, Rect::new(icon_x, r.y + 7.0, 16.0, 16.0).to_d2d(), 1.0, core);
                    surface.draw_text(t("This PC"), Rect::new(text_x, r.y, (r.right() - text_x - 6.0).max(20.0), r.h).to_d2d(), if is_active { TextStyle::SemiBold } else { TextStyle::Caption }, p.text_primary, core);
                }
                SidebarKey::Drive(i) => {
                    if let Some(d) = self.drives.get(i).cloned() {
                        let chev_target = HitTarget::SidebarChevron(d.root.clone());
                        if self.hover == chev_target {
                            surface.fill_rounded_rect(Rect::new(r.x + 12.0, r.y + 4.0, 18.0, r.h - 8.0).to_d2d(), 4.0, p.hover_bg);
                        }
                        let chev = if self.expanded_dirs.contains(&d.root) {
                            glyph::CHEVRON_DOWN
                        } else {
                            glyph::CHEVRON_RIGHT
                        };
                        surface.draw_text(chev, Rect::new(r.x + 15.0, r.y, 12.0, r.h).to_d2d(), TextStyle::Glyph10, p.text_secondary, core);
                        let key = format!("__DRIVE__:{}", d.root.to_string_lossy());
                        surface.draw_shell_icon(&key, false, Rect::new(child_icon_x, r.y + 7.0, 16.0, 16.0).to_d2d(), 1.0, core);
                        surface.draw_text(&d.display_name, Rect::new(child_text_x, r.y + 1.0, (r.right() - child_text_x - 8.0).max(20.0), 18.0).to_d2d(), if is_active { TextStyle::SemiBold } else { TextStyle::Caption }, p.text_primary, core);
                        if d.total_bytes > 0 {
                            let bar = Rect::new(child_text_x, r.y + 21.0, (r.right() - child_text_x - 10.0).max(20.0), 3.0);
                            surface.fill_rounded_rect(bar.to_d2d(), 1.5, p.meter_track);
                            if d.used_ratio >= 0.005 {
                                let fill_col = if d.used_ratio > 0.90 { p.meter_warn } else { p.meter_fill };
                                surface.fill_rounded_rect(Rect::new(bar.x, bar.y, bar.w * d.used_ratio.clamp(0.0, 1.0), bar.h).to_d2d(), 1.5, fill_col);
                            }
                        }
                    }
                }
                SidebarKey::TreeFolder { path, depth } => {
                    let indent = 14.0 + depth as f32 * 14.0;
                    let chev_target = HitTarget::SidebarChevron(path.clone());
                    if self.hover == chev_target {
                        surface.fill_rounded_rect(Rect::new(r.x + indent, r.y + 4.0, 18.0, r.h - 8.0).to_d2d(), 4.0, p.hover_bg);
                    }
                    let chev = if self.expanded_dirs.contains(&path) {
                        glyph::CHEVRON_DOWN
                    } else {
                        glyph::CHEVRON_RIGHT
                    };
                    surface.draw_text(chev, Rect::new(r.x + indent + 3.0, r.y, 12.0, r.h).to_d2d(), TextStyle::Glyph10, p.text_secondary, core);
                    let f_icon_x = r.x + indent + 20.0;
                    let f_text_x = f_icon_x + 22.0;
                    let icon_key = format!("__PATH__:{}", path.to_string_lossy());
                    surface.draw_shell_icon(&icon_key, false, Rect::new(f_icon_x, r.y + 7.0, 16.0, 16.0).to_d2d(), 1.0, core);
                    let name = path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .filter(|s| !s.is_empty())
                        .unwrap_or("Folder");
                    surface.draw_text(name, Rect::new(f_text_x, r.y, (r.right() - f_text_x - 8.0).max(20.0), r.h).to_d2d(), if is_active { TextStyle::SemiBold } else { TextStyle::Caption }, p.text_primary, core);
                }
                SidebarKey::PortableDevice(i) => {
                    if let Some(pd) = self.portable_devices.get(i).cloned() {
                        let icon_r = Rect::new(child_icon_x, r.y + 7.0, 16.0, 16.0);
                        if !surface.draw_shell_thumbnail(Path::new(&pd.parsing_path), "", 32, icon_r.to_d2d(), 1.0, core) {
                            surface.draw_shell_icon("__THIS_PC__", false, icon_r.to_d2d(), 1.0, core);
                        }
                        surface.draw_text(&pd.name, Rect::new(child_text_x, r.y, (r.right() - child_text_x - 8.0).max(20.0), r.h).to_d2d(), if is_active { TextStyle::SemiBold } else { TextStyle::Caption }, p.text_primary, core);
                    }
                }
                SidebarKey::Network => {
                    surface.draw_line(r.x + 8.0, r.y - 4.0, r.right() - 8.0, r.y - 4.0, p.divider, 1.0);
                    surface.draw_shell_icon("__NETWORK__", false, Rect::new(icon_x, r.y + 7.0, 16.0, 16.0).to_d2d(), 1.0, core);
                    surface.draw_text(t("Network"), Rect::new(text_x, r.y, (r.right() - text_x - 6.0).max(20.0), r.h).to_d2d(), if is_active { TextStyle::SemiBold } else { TextStyle::Caption }, p.text_primary, core);
                }
                SidebarKey::TagDot(tid) => {
                    if self.tag_store.tags.first().map(|t| t.id) == Some(tid) {
                        surface.draw_line(r.x + 8.0, r.y - 5.0, r.right() - 8.0, r.y - 5.0, p.divider, 1.0);
                    }
                    if let Some(tag) = self.tag_store.tags.iter().find(|t| t.id == tid).cloned() {
                        let dot_x = icon_x + 2.0;
                        let dot_y = r.y + (r.h - 11.0) * 0.5;
                        surface.fill_rounded_rect(
                            Rect::new(dot_x, dot_y, 11.0, 11.0).to_d2d(),
                            5.5,
                            tag_rgb_color(tag.color, 1.0),
                        );
                        if self.focused_input == FocusedInput::TagRenameBox
                            && self.rename_tag_id == Some(tid)
                        {
                            let edit_r = Rect::new(
                                text_x - 2.0,
                                r.y + 4.0,
                                (r.right() - text_x - 4.0).max(40.0),
                                r.h - 8.0,
                            );
                            surface.fill_rounded_rect(edit_r.to_d2d(), 4.0, p.input_bg_focused);
                            surface.stroke_rounded_rect(edit_r.to_d2d(), 4.0, p.accent, 1.0);
                            self.render_text_input(
                                surface,
                                core,
                                &self.rename_input,
                                Rect::new(edit_r.x + 5.0, edit_r.y, edit_r.w - 10.0, edit_r.h),
                                TextStyle::Caption,
                                "",
                                true,
                            );
                        } else {
                            surface.draw_text(
                                &tag.name,
                                Rect::new(text_x, r.y, (r.right() - text_x - 6.0).max(20.0), r.h)
                                    .to_d2d(),
                                if is_active { TextStyle::SemiBold } else { TextStyle::Caption },
                                p.text_primary,
                                core,
                            );
                        }
                    }
                }
                SidebarKey::TagAdd => {
                    surface.draw_text(
                        "+",
                        Rect::new(icon_x - 1.0, r.y - 1.0, 16.0, r.h).to_d2d(),
                        TextStyle::BodyCenterWrap,
                        p.text_secondary,
                        core,
                    );
                    surface.draw_text(
                        t("Add tag"),
                        Rect::new(text_x, r.y, (r.right() - text_x - 6.0).max(20.0), r.h).to_d2d(),
                        TextStyle::Caption,
                        p.text_secondary,
                        core,
                    );
                }
            }
        }

        surface.pop_clip();
    }

    fn render_content(&mut self, surface: &mut WindowSurface, core: &GraphicsCore) {
        let p = self.palette;
        let cc = self.layout.content_card;
        let vp = self.layout.list_viewport;

        surface.fill_rect(cc.to_d2d(), p.content_bg);
        surface.draw_line(cc.x + 0.5, cc.y, cc.x + 0.5, cc.bottom(), p.divider, 1.0);

        if self.layout.search_bar_rect.w > 0.0 {
            let sr = self.layout.search_bar_rect;
            surface.draw_line(sr.x, sr.bottom(), sr.right(), sr.bottom(), p.divider, 1.0);
            for (pr, target, label, active) in &self.layout.search_pills {
                let hover = self.hover == *target;
                let pressed = self.pressed.as_ref() == Some(target);
                let bg = if pressed {
                    p.pressed_bg
                } else if *active {
                    p.accent_wash
                } else if hover {
                    p.hover_bg
                } else {
                    p.input_bg
                };
                let border = if *active { p.accent } else { p.stroke_control };
                surface.fill_rounded_rect(pr.to_d2d(), 12.0, bg);
                surface.stroke_rounded_rect(pr.to_d2d(), 12.0, border, 1.0);
                surface.draw_text(
                    label,
                    Rect::new(pr.x + 10.0, pr.y + if pressed { 1.0 } else { 0.0 }, (pr.w - 20.0).max(20.0), pr.h).to_d2d(),
                    TextStyle::Caption,
                    p.text_primary,
                    core,
                );
            }
        }

        let loc = self.tab().location.clone();
        match loc {
            Location::Home => self.render_home_view(surface, core),
            Location::ThisPc => self.render_this_pc_view(surface, core),
            Location::Network => self.render_network_view(surface, core),
            Location::Directory(_)
            | Location::Gallery
            | Location::NetworkHost(_)
            | Location::Tag(_)
            | Location::ShellFolder { .. } => {
                match self.tab().view_mode {
                    ViewMode::Details => {
                        self.render_details_header(surface, core);
                        self.render_details_rows(surface, core);
                    }
                    ViewMode::SmallIcons | ViewMode::List => self.render_compact_list(surface, core),
                    ViewMode::Tiles => self.render_tiles_view(surface, core),
                    ViewMode::Content => self.render_content_list_view(surface, core),
                    ViewMode::ExtraLargeIcons | ViewMode::LargeIcons | ViewMode::MediumIcons => {
                        self.render_icon_grid(surface, core)
                    }
                }
            }
        }

        if let Some(mr) = self.marquee_rect() {
            surface.push_clip(vp.to_d2d());
            surface.fill_rect(mr.to_d2d(), p.accent_wash);
            surface.stroke_rect(mr.to_d2d(), p.accent, 1.0);
            surface.pop_clip();
        }

        if self.layout.max_scroll > 0.0 {
            let thumb = self.layout.scrollbar_thumb;
            let color = if self.hover == HitTarget::ScrollbarThumb || self.dragging_scrollbar.is_some() {
                with_alpha(p.scrollbar_thumb, 0.72)
            } else {
                p.scrollbar_thumb
            };
            surface.fill_rounded_rect(thumb.to_d2d(), 2.5, color);
        }
    }

    fn render_details_pane(&mut self, surface: &mut WindowSurface, core: &GraphicsCore) {
        let p = self.palette;
        let dp = self.layout.details_pane_rect;
        surface.fill_rect(dp.to_d2d(), p.details_pane_bg);
        surface.draw_line(dp.x + 0.5, dp.y, dp.x + 0.5, dp.bottom(), p.divider, 1.0);
        surface.push_clip(dp.to_d2d());

        let selected_indices: Vec<usize> = {
            let mut v: Vec<usize> = self.tab().selected.iter().copied().collect();
            v.sort_unstable();
            v
        };

        let mut y = dp.y + 24.0;
        let pad_x = dp.x + 18.0;
        let inner_w = dp.w - 36.0;

        let draw_row = |surface: &WindowSurface, label: &str, value: &str, y: &mut f32| {
            surface.draw_text(label, Rect::new(pad_x, *y, inner_w, 16.0).to_d2d(), TextStyle::Caption, p.text_secondary, core);
            *y += 17.0;
            surface.draw_text(value, Rect::new(pad_x, *y, inner_w, 18.0).to_d2d(), TextStyle::Body, p.text_primary, core);
            *y += 28.0;
        };

        self.layout.details_hash_btn = Rect::default();
        self.layout.details_hash_rows.clear();

        if selected_indices.len() == 1 {
            if let Some(entry) = self.tabs[self.active_tab].entries.get(selected_indices[0]).cloned() {
                if entry.is_dir {
                    let ix = dp.x + (dp.w - 76.0) * 0.5;
                    surface.draw_shell_icon_large(&entry.path, &entry.icon_key, 96, Rect::new(ix, y, 76.0, 76.0).to_d2d(), 1.0, core);
                    y += 88.0;
                } else {
                    let preview_w = inner_w.min(200.0);
                    let pr = Rect::new(dp.x + (dp.w - preview_w) * 0.5, y, preview_w, 136.0);
                    if surface.draw_shell_thumbnail(&entry.path, &entry.extension, 256, pr.to_d2d(), 1.0, core) {
                        y += 148.0;
                    } else {
                        let ix = dp.x + (dp.w - 64.0) * 0.5;
                        surface.draw_shell_icon(&entry.icon_key, true, Rect::new(ix, y, 64.0, 64.0).to_d2d(), 1.0, core);
                        y += 76.0;
                    }
                }
                surface.draw_text(&entry.name, Rect::new(pad_x, y, inner_w, 24.0).to_d2d(), TextStyle::Title, p.text_primary, core);
                y += 24.0;
                surface.draw_text(&entry.type_name, Rect::new(pad_x, y, inner_w, 18.0).to_d2d(), TextStyle::Caption, p.text_secondary, core);
                y += 28.0;
                surface.draw_line(pad_x, y, dp.right() - 18.0, y, p.divider, 1.0);
                y += 16.0;

                if entry.is_dir {
                    if let Some(info) = self.folder_sizes.get(&entry.path).cloned() {
                        let prefix = if info.truncated { "≥ " } else { "" };
                        let val = format!(
                            "{}{} ({} {}, {} {})",
                            prefix,
                            format_size_exact(info.total_bytes),
                            info.files,
                            t("files"),
                            info.folders,
                            t("folders")
                        );
                        draw_row(surface, t("Total size"), &val, &mut y);
                    } else {
                        draw_row(surface, t("Total size"), t("Calculating..."), &mut y);
                    }
                } else {
                    draw_row(surface, t("Size"), &format!("{} ({} B)", format_size_exact(entry.size), entry.size), &mut y);

                    let media = self
                        .media_details_cache
                        .entry(entry.path.clone())
                        .or_insert_with(|| query_media_details(&entry.path, &entry.extension))
                        .clone();
                    if is_video_file_ext(&entry.extension) {
                        if let Some((w, h)) = media.dimensions {
                            draw_row(surface, t("Resolution"), &format!("{} × {}", w, h), &mut y);
                        }
                        if let Some(fps) = media.fps {
                            if fps > 0.0 {
                                let fps_str = if (fps - fps.round()).abs() < 0.01 {
                                    format!("{} fps", fps.round() as u32)
                                } else {
                                    format!("{:.2} fps", fps)
                                };
                                draw_row(surface, t("Frame rate"), &fps_str, &mut y);
                            }
                        }
                    } else if let Some((w, h)) = media.dimensions {
                        draw_row(surface, t("Dimensions"), &format!("{} × {}", w, h), &mut y);
                    }
                }
                draw_row(surface, t("Date modified"), &entry.modified_str, &mut y);
                draw_row(surface, t("Date created"), &entry.created_str, &mut y);
                if let Some(parent) = entry.path.parent() {
                    draw_row(surface, t("Location"), &parent.to_string_lossy(), &mut y);
                }
                let mut attrs = Vec::new();
                if entry.is_readonly {
                    attrs.push(t("Read-only"));
                }
                if entry.is_hidden {
                    attrs.push(t("Hidden"));
                }
                if !attrs.is_empty() {
                    draw_row(surface, t("Attributes"), &attrs.join(", "), &mut y);
                }

                // Native CNG BCrypt File Hash section (MD5 / SHA-1 / SHA-256)
                if !entry.is_dir {
                    surface.draw_line(pad_x, y, dp.right() - 18.0, y, p.divider, 1.0);
                    y += 12.0;
                    if let Some(hashes) = self.file_hashes.get(&entry.path).cloned() {
                        let copied_tag = self
                            .copied_hash_label
                            .filter(|(_, ts)| ts.elapsed().as_millis() < 1600)
                            .map(|(lbl, _)| lbl);
                        let pairs: [(&'static str, String); 3] = [
                            ("MD5", hashes.md5),
                            ("SHA-1", hashes.sha1),
                            ("SHA-256", hashes.sha256),
                        ];
                        for (idx, (lbl, val)) in pairs.into_iter().enumerate() {
                            let rr = Rect::new(pad_x - 4.0, y, inner_w + 8.0, 36.0);
                            if self.hover == HitTarget::DetailsCopyHash(idx) {
                                surface.fill_rounded_rect(rr.to_d2d(), 4.0, p.hover_bg);
                            }
                            let head = if copied_tag == Some(lbl) {
                                format!("{} — {}", lbl, t("Copied!"))
                            } else {
                                lbl.to_string()
                            };
                            surface.draw_text(&head, Rect::new(pad_x, y + 1.0, inner_w, 15.0).to_d2d(), TextStyle::Caption, if copied_tag == Some(lbl) { p.accent } else { p.text_secondary }, core);
                            surface.draw_text(&val, Rect::new(pad_x, y + 16.0, inner_w, 18.0).to_d2d(), TextStyle::Caption, p.text_primary, core);
                            self.layout.details_hash_rows.push((rr, val, lbl));
                            y += 38.0;
                        }
                    } else if self.hashing_path.as_ref() == Some(&entry.path) {
                        surface.draw_text(t("Calculating..."), Rect::new(pad_x, y, inner_w, 24.0).to_d2d(), TextStyle::Caption, p.text_secondary, core);
                    } else {
                        let btn = Rect::new(pad_x, y, inner_w, 28.0);
                        surface.fill_rounded_rect(
                            btn.to_d2d(),
                            5.0,
                            if self.hover == HitTarget::DetailsComputeHash { p.hover_bg } else { p.input_bg },
                        );
                        surface.stroke_rounded_rect(btn.to_d2d(), 5.0, p.stroke_control, 1.0);
                        surface.draw_text(glyph::HASH, Rect::new(btn.x + 8.0, btn.y, 18.0, btn.h).to_d2d(), TextStyle::Glyph12, p.accent, core);
                        surface.draw_text(t("Calculate hashes"), Rect::new(btn.x + 28.0, btn.y, btn.w - 34.0, btn.h).to_d2d(), TextStyle::Caption, p.text_primary, core);
                        self.layout.details_hash_btn = btn;
                    }
                }
            }
        } else if selected_indices.len() > 1 {
            let count = selected_indices.len();
            let total_bytes: u64 = selected_indices
                .iter()
                .filter_map(|&i| self.tab().entries.get(i))
                .filter(|e| !e.is_dir)
                .map(|e| e.size)
                .sum();
            let ix = dp.x + (dp.w - 56.0) * 0.5;
            surface.draw_shell_icon("__DIR__", true, Rect::new(ix, y, 56.0, 56.0).to_d2d(), 1.0, core);
            y += 68.0;
            if is_tr() {
                surface.draw_text(&format!("{} öğe seçili", count), Rect::new(pad_x, y, inner_w, 24.0).to_d2d(), TextStyle::Title, p.text_primary, core);
            } else {
                surface.draw_text(&format!("{} items selected", count), Rect::new(pad_x, y, inner_w, 24.0).to_d2d(), TextStyle::Title, p.text_primary, core);
            }
            y += 32.0;
            surface.draw_line(pad_x, y, dp.right() - 18.0, y, p.divider, 1.0);
            y += 16.0;
            if total_bytes > 0 {
                draw_row(surface, t("Total size"), &format_size_exact(total_bytes), &mut y);
            }
        } else {
            let loc = self.tab().location.clone();
            if matches!(loc, Location::ThisPc) {
                if let Some(i) = self.selected_drive {
                    if let Some(d) = self.drives.get(i).cloned() {
                        let ix = dp.x + (dp.w - 64.0) * 0.5;
                        let icon_k = format!("__DRIVE__:{}", d.root.to_string_lossy());
                        surface.draw_shell_icon(&icon_k, true, Rect::new(ix, y, 64.0, 64.0).to_d2d(), 1.0, core);
                        y += 76.0;
                        surface.draw_text(&d.display_name, Rect::new(pad_x, y, inner_w, 24.0).to_d2d(), TextStyle::Title, p.text_primary, core);
                        y += 24.0;
                        let kind_label = match d.drive_type {
                            2 => t("Removable Disk"),
                            4 => t("Network Drive"),
                            5 => t("CD Drive"),
                            _ => t("Local Disk"),
                        };
                        surface.draw_text(kind_label, Rect::new(pad_x, y, inner_w, 18.0).to_d2d(), TextStyle::Caption, p.text_secondary, core);
                        y += 24.0;
                        if d.total_bytes > 0 {
                            let bar = Rect::new(pad_x, y, inner_w, 10.0);
                            surface.fill_rounded_rect(bar.to_d2d(), 2.0, p.meter_track);
                            if d.used_ratio >= 0.005 {
                                let fill_col = if d.used_ratio > 0.90 { p.meter_warn } else { p.meter_fill };
                                surface.fill_rounded_rect(Rect::new(bar.x, bar.y, bar.w * d.used_ratio.clamp(0.0, 1.0), bar.h).to_d2d(), 2.0, fill_col);
                            }
                            y += 20.0;
                        }
                        surface.draw_line(pad_x, y, dp.right() - 18.0, y, p.divider, 1.0);
                        y += 14.0;
                        if !d.file_system.is_empty() {
                            draw_row(surface, t("File system"), &d.file_system, &mut y);
                        }
                        if d.total_bytes > 0 {
                            let used = d.total_bytes.saturating_sub(d.free_bytes);
                            draw_row(surface, t("Free space"), &format_size_exact(d.free_bytes), &mut y);
                            draw_row(surface, t("Used space"), &format_size_exact(used), &mut y);
                            draw_row(surface, t("Total capacity"), &format_size_exact(d.total_bytes), &mut y);
                        }
                        draw_row(surface, t("Path"), &d.root.to_string_lossy(), &mut y);
                        surface.pop_clip();
                        return;
                    }
                } else if let Some(i) = self.selected_portable {
                    if let Some(pd) = self.portable_devices.get(i).cloned() {
                        let ix = dp.x + (dp.w - 64.0) * 0.5;
                        let icon_r = Rect::new(ix, y, 64.0, 64.0);
                        if !surface.draw_shell_thumbnail(Path::new(&pd.parsing_path), "", 96, icon_r.to_d2d(), 1.0, core) {
                            surface.draw_shell_icon("__THIS_PC__", true, icon_r.to_d2d(), 1.0, core);
                        }
                        y += 76.0;
                        surface.draw_text(&pd.name, Rect::new(pad_x, y, inner_w, 24.0).to_d2d(), TextStyle::Title, p.text_primary, core);
                        y += 24.0;
                        surface.draw_text(&pd.description, Rect::new(pad_x, y, inner_w, 18.0).to_d2d(), TextStyle::Caption, p.text_secondary, core);
                        y += 28.0;
                        surface.draw_line(pad_x, y, dp.right() - 18.0, y, p.divider, 1.0);
                        y += 16.0;
                        draw_row(surface, t("Type"), t("Portable device"), &mut y);
                        surface.pop_clip();
                        return;
                    }
                }
            }
            let icon_key = match loc {
                Location::Home => "__HOME__",
                Location::Gallery => "__GALLERY__",
                Location::ThisPc => "__THIS_PC__",
                Location::ShellFolder { ref display_name, .. } => {
                    if display_name == t("Recycle Bin") {
                        "__RECYCLE_BIN__"
                    } else {
                        "__THIS_PC__"
                    }
                }
                Location::Network | Location::NetworkHost(_) => "__NETWORK__",
                Location::Tag(_) => "__HOME__",
                Location::Directory(_) => "__DIR__",
            };
            let title = self.tab().title.clone();
            let ix = dp.x + (dp.w - 72.0) * 0.5;
            if let Location::Directory(ref dir) = loc {
                surface.draw_shell_icon_large(dir, "__DIR__", 96, Rect::new(ix, y, 72.0, 72.0).to_d2d(), 1.0, core);
                y += 84.0;
            } else {
                let ix = dp.x + (dp.w - 64.0) * 0.5;
                surface.draw_shell_icon(icon_key, true, Rect::new(ix, y, 64.0, 64.0).to_d2d(), 1.0, core);
                y += 76.0;
            }
            surface.draw_text(&title, Rect::new(pad_x, y, inner_w, 24.0).to_d2d(), TextStyle::Title, p.text_primary, core);
            y += 28.0;
            surface.draw_line(pad_x, y, dp.right() - 18.0, y, p.divider, 1.0);
            y += 16.0;
            match loc {
                Location::Home => draw_row(surface, t("Pinned folders"), &self.quick_access.len().to_string(), &mut y),
                Location::Gallery => draw_row(surface, t("Photos & images"), &self.tab().entries.len().to_string(), &mut y),
                Location::ThisPc => draw_row(surface, t("Drives"), &self.drives.len().to_string(), &mut y),
                Location::Network => draw_row(surface, t("Network items"), &self.network_items.len().to_string(), &mut y),
                Location::NetworkHost(host) => {
                    draw_row(surface, t("Server"), &format!("\\\\{}", host), &mut y);
                    draw_row(surface, t("Shared folders"), &self.tab().entries.len().to_string(), &mut y);
                }
                Location::Tag(_) => {
                    draw_row(surface, t("Items"), &self.tab().entries.len().to_string(), &mut y);
                }
                Location::ShellFolder { display_name, .. } => {
                    draw_row(surface, t("Portable device"), &display_name, &mut y);
                    draw_row(surface, t("Items"), &self.tab().entries.len().to_string(), &mut y);
                }
                Location::Directory(dir) => {
                    draw_row(surface, t("Items"), &self.tab().entries.len().to_string(), &mut y);
                    draw_row(surface, t("Path"), &dir.to_string_lossy(), &mut y);
                }
            }
            surface.draw_text(
                t("Select an item to view its details."),
                Rect::new(pad_x, y + 6.0, inner_w, 36.0).to_d2d(),
                TextStyle::Caption,
                p.text_disabled,
                core,
            );
        }

        surface.pop_clip();
    }

    fn render_home_view(&mut self, surface: &mut WindowSurface, core: &GraphicsCore) {
        let p = self.palette;
        let vp = self.layout.list_viewport;
        surface.push_clip(vp.to_d2d());
        let scroll = self.tab().scroll_y;

        surface.draw_text(glyph::CHEVRON_DOWN, Rect::new(vp.x + 14.0, vp.y + 13.0 - scroll, 14.0, 22.0).to_d2d(), TextStyle::Glyph10, p.text_secondary, core);
        surface.draw_text(t("Quick access"), Rect::new(vp.x + 32.0, vp.y + 12.0 - scroll, 240.0, 24.0).to_d2d(), TextStyle::SemiBold, p.text_primary, core);

        let home_cards = self.layout.home_cards.clone();
        for (i, r) in &home_cards {
            if let Some(item) = self.quick_access.get(*i).cloned() {
                if self.hover == HitTarget::HomeQuickCard(*i) {
                    surface.fill_rounded_rect(r.to_d2d(), 5.0, p.hover_bg);
                    surface.stroke_rounded_rect(r.to_d2d(), 5.0, p.stroke_card, 1.0);
                }
                let icon_key = format!("__PATH__:{}", item.path.to_string_lossy());
                surface.draw_shell_icon(&icon_key, true, Rect::new(r.x + 12.0, r.y + 12.0, 36.0, 36.0).to_d2d(), 1.0, core);
                surface.draw_text(&item.name, Rect::new(r.x + 56.0, r.y + 12.0, r.w - 66.0, 20.0).to_d2d(), TextStyle::SemiBold, p.text_primary, core);
                surface.draw_text(t("Pinned folder"), Rect::new(r.x + 56.0, r.y + 32.0, r.w - 66.0, 16.0).to_d2d(), TextStyle::Caption, p.text_secondary, core);
            }
        }

        // Section 2: Favorites
        let fav_y = self.layout.home_favorites_header_y;
        surface.draw_text(glyph::CHEVRON_DOWN, Rect::new(vp.x + 14.0, fav_y + 1.0, 14.0, 22.0).to_d2d(), TextStyle::Glyph10, p.text_secondary, core);
        surface.draw_text(t("Favorites"), Rect::new(vp.x + 32.0, fav_y, 240.0, 24.0).to_d2d(), TextStyle::SemiBold, p.text_primary, core);
        if self.favorites.is_empty() {
            surface.draw_text(
                t("Pin favorite files here to access them quickly."),
                Rect::new(vp.x + 32.0, fav_y + 30.0, (vp.w - 60.0).max(160.0), 22.0).to_d2d(),
                TextStyle::Caption,
                p.text_disabled,
                core,
            );
        } else {
            let fav_rows = self.layout.home_favorite_rows.clone();
            for (i, r) in fav_rows {
                if let Some(fav_path) = self.favorites.get(i).cloned() {
                    if self.hover == HitTarget::HomeFavoriteRow(i) {
                        surface.fill_rounded_rect(r.to_d2d(), 5.0, p.hover_bg);
                    }
                    let icon_key = format!("__PATH__:{}", fav_path.to_string_lossy());
                    surface.draw_shell_icon(&icon_key, false, Rect::new(r.x + 10.0, r.y + 9.0, 16.0, 16.0).to_d2d(), 1.0, core);
                    let name = fav_path.file_name().and_then(|n| n.to_str()).unwrap_or("?");
                    surface.draw_text(name, Rect::new(r.x + 34.0, r.y, (r.w * 0.45).max(120.0), r.h).to_d2d(), TextStyle::Body, p.text_primary, core);
                    if let Some(parent) = fav_path.parent() {
                        surface.draw_text(&parent.to_string_lossy(), Rect::new(r.x + r.w * 0.48, r.y, (r.w * 0.50).max(100.0), r.h).to_d2d(), TextStyle::Caption, p.text_secondary, core);
                    }
                }
            }
        }

        // Section 3: Shared
        let sh_y = self.layout.home_shared_header_y;
        surface.draw_text(glyph::CHEVRON_DOWN, Rect::new(vp.x + 14.0, sh_y + 1.0, 14.0, 22.0).to_d2d(), TextStyle::Glyph10, p.text_secondary, core);
        surface.draw_text(t("Shared"), Rect::new(vp.x + 32.0, sh_y, 240.0, 24.0).to_d2d(), TextStyle::SemiBold, p.text_primary, core);
        let sh_rows = self.layout.home_shared_rows.clone();
        if sh_rows.is_empty() {
            surface.draw_text(
                t("No shared files or folders found."),
                Rect::new(vp.x + 32.0, sh_y + 30.0, (vp.w - 60.0).max(160.0), 22.0).to_d2d(),
                TextStyle::Caption,
                p.text_disabled,
                core,
            );
        } else {
            for (idx, r) in sh_rows {
                if let Some(item) = self.network_items.get(idx).cloned() {
                    if self.hover == HitTarget::HomeSharedRow(idx) {
                        surface.fill_rounded_rect(r.to_d2d(), 5.0, p.hover_bg);
                    }
                    surface.draw_shell_icon(&item.icon_key, false, Rect::new(r.x + 10.0, r.y + 9.0, 16.0, 16.0).to_d2d(), 1.0, core);
                    surface.draw_text(&item.name, Rect::new(r.x + 34.0, r.y, (r.w * 0.45).max(120.0), r.h).to_d2d(), TextStyle::Body, p.text_primary, core);
                    surface.draw_text(&item.parsing_path, Rect::new(r.x + r.w * 0.48, r.y, (r.w * 0.50).max(100.0), r.h).to_d2d(), TextStyle::Caption, p.text_secondary, core);
                }
            }
        }
        surface.pop_clip();
    }

    fn render_this_pc_view(&mut self, surface: &mut WindowSurface, core: &GraphicsCore) {
        let p = self.palette;
        let vp = self.layout.list_viewport;
        surface.push_clip(vp.to_d2d());
        let scroll = self.tab().scroll_y;

        surface.draw_text(glyph::CHEVRON_DOWN, Rect::new(vp.x + 14.0, vp.y + 13.0 - scroll, 14.0, 22.0).to_d2d(), TextStyle::Glyph10, p.text_secondary, core);
        surface.draw_text(t("Devices and drives"), Rect::new(vp.x + 32.0, vp.y + 12.0 - scroll, 260.0, 24.0).to_d2d(), TextStyle::SemiBold, p.text_primary, core);
        if matches!(self.tab().view_mode, ViewMode::Details | ViewMode::List) {
            let hr = self.layout.this_pc_header_rect;
            if hr.w > 0.0 {
                surface.draw_line(hr.x, hr.bottom(), hr.right(), hr.bottom(), p.divider, 1.0);
                let name_w = (hr.w * 0.34).max(150.0);
                let type_w = (hr.w * 0.17).max(90.0);
                let total_w = (hr.w * 0.14).max(76.0);
                let free_w = (hr.w * 0.14).max(76.0);
                let fs_w = (hr.w - name_w - type_w - total_w - free_w - 16.0).max(56.0);
                let mut cx = hr.x + 8.0;
                surface.draw_text(t("Name"), Rect::new(cx, hr.y, name_w, hr.h).to_d2d(), TextStyle::Caption, p.text_secondary, core);
                cx += name_w;
                surface.draw_text(t("Type"), Rect::new(cx, hr.y, type_w, hr.h).to_d2d(), TextStyle::Caption, p.text_secondary, core);
                cx += type_w;
                surface.draw_text(t("Total capacity"), Rect::new(cx, hr.y, total_w, hr.h).to_d2d(), TextStyle::Caption, p.text_secondary, core);
                cx += total_w;
                surface.draw_text(t("Free space"), Rect::new(cx, hr.y, free_w, hr.h).to_d2d(), TextStyle::Caption, p.text_secondary, core);
                cx += free_w;
                surface.draw_text(t("File system"), Rect::new(cx, hr.y, fs_w, hr.h).to_d2d(), TextStyle::Caption, p.text_secondary, core);
            }
        }
        self.render_drive_cards(surface, core);
        surface.pop_clip();
    }

    fn render_network_view(&mut self, surface: &mut WindowSurface, core: &GraphicsCore) {
        let p = self.palette;
        let vp = self.layout.list_viewport;
        surface.push_clip(vp.to_d2d());

        // 1. Network Discovery status banner (matching Windows 11 Explorer yellow/info strip)
        let br = self.layout.network_banner_rect;
        if br.w > 0.0 {
            let banner_bg = if self.mode.is_dark() {
                windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F {
                    r: 0.30,
                    g: 0.23,
                    b: 0.08,
                    a: 0.58,
                }
            } else {
                windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F {
                    r: 1.0,
                    g: 0.96,
                    b: 0.80,
                    a: 0.85,
                }
            };
            let banner_border = if self.mode.is_dark() {
                windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F {
                    r: 0.78,
                    g: 0.60,
                    b: 0.20,
                    a: 0.45,
                }
            } else {
                windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F {
                    r: 0.82,
                    g: 0.68,
                    b: 0.25,
                    a: 0.55,
                }
            };
            surface.fill_rounded_rect(br.to_d2d(), 6.0, banner_bg);
            surface.stroke_rounded_rect(br.to_d2d(), 6.0, banner_border, 1.0);
            surface.draw_text(
                glyph::INFO,
                Rect::new(br.x + 12.0, br.y, 20.0, br.h).to_d2d(),
                TextStyle::Glyph14,
                p.text_primary,
                core,
            );
            let msg_w = (self.layout.network_banner_action.x - (br.x + 40.0) - 12.0).max(60.0);
            surface.draw_text(
                t("Network discovery may be turned off on this network (e.g. Public Wi-Fi). Other computers and devices may not be visible."),
                Rect::new(br.x + 38.0, br.y, msg_w, br.h).to_d2d(),
                TextStyle::Caption,
                p.text_primary,
                core,
            );

            let act = self.layout.network_banner_action;
            surface.fill_rounded_rect(
                act.to_d2d(),
                5.0,
                if self.hover == HitTarget::NetworkBannerAction { p.hover_bg } else { p.input_bg },
            );
            surface.stroke_rounded_rect(act.to_d2d(), 5.0, p.stroke_control, 1.0);
            surface.draw_text(
                t("Sharing settings"),
                Rect::new(act.x + 10.0, act.y, act.w - 20.0, act.h).to_d2d(),
                TextStyle::Caption,
                p.text_primary,
                core,
            );

            let dis = self.layout.network_banner_dismiss;
            if self.hover == HitTarget::NetworkBannerDismiss {
                surface.fill_rounded_rect(dis.to_d2d(), 4.0, p.hover_bg);
            }
            surface.draw_text(glyph::CLOSE, dis.to_d2d(), TextStyle::Glyph10, p.text_secondary, core);
        }

        // 2. Native Windows Network actions bar
        let action_btns = self.layout.network_action_btns.clone();
        for (r, target, icon, label) in action_btns {
            let is_hover = self.hover == target;
            surface.fill_rounded_rect(
                r.to_d2d(),
                6.0,
                if is_hover { p.hover_bg } else { p.input_bg },
            );
            surface.stroke_rounded_rect(r.to_d2d(), 6.0, p.stroke_control, 1.0);
            surface.draw_text(
                icon,
                Rect::new(r.x + 9.0, r.y, 18.0, r.h).to_d2d(),
                TextStyle::Glyph12,
                p.text_primary,
                core,
            );
            surface.draw_text(
                label,
                Rect::new(r.x + 30.0, r.y, (r.w - 36.0).max(20.0), r.h).to_d2d(),
                TextStyle::Caption,
                p.text_primary,
                core,
            );
        }

        // 3. Scanning indicator when background SHELL discovery is running
        if self.network_scanning {
            surface.draw_text(
                t("Searching network..."),
                Rect::new(vp.x + 20.0, self.layout.network_header_y - 2.0, 260.0, 22.0).to_d2d(),
                TextStyle::Caption,
                p.text_secondary,
                core,
            );
        }

        // 4. Grouped sections (Computer, Media Devices, Network Infrastructure, Network locations)
        let headers = self.layout.network_group_headers.clone();
        for (hy, title) in headers {
            let offset_x = if self.network_scanning && hy == self.layout.network_header_y {
                148.0
            } else {
                0.0
            };
            surface.draw_text(
                glyph::CHEVRON_DOWN,
                Rect::new(vp.x + 14.0 + offset_x, hy + 1.0, 14.0, 22.0).to_d2d(),
                TextStyle::Glyph10,
                p.text_secondary,
                core,
            );
            surface.draw_text(
                title,
                Rect::new(vp.x + 32.0 + offset_x, hy, 280.0, 24.0).to_d2d(),
                TextStyle::SemiBold,
                p.text_primary,
                core,
            );
        }

        let cards = self.layout.network_cards.clone();
        for (i, r) in cards {
            let Some(item) = self.network_items.get(i).cloned() else {
                continue;
            };
            if self.hover == HitTarget::NetworkCard(i) {
                surface.fill_rounded_rect(r.to_d2d(), 5.0, p.hover_bg);
                surface.stroke_rounded_rect(r.to_d2d(), 5.0, p.stroke_card, 1.0);
            }
            surface.draw_shell_icon(
                &item.icon_key,
                true,
                Rect::new(r.x + 12.0, r.y + 14.0, 40.0, 40.0).to_d2d(),
                1.0,
                core,
            );
            surface.draw_text(
                &item.name,
                Rect::new(r.x + 62.0, r.y + 14.0, r.w - 72.0, 20.0).to_d2d(),
                TextStyle::SemiBold,
                p.text_primary,
                core,
            );
            surface.draw_text(
                &item.description,
                Rect::new(r.x + 62.0, r.y + 34.0, r.w - 72.0, 18.0).to_d2d(),
                TextStyle::Caption,
                p.text_secondary,
                core,
            );
        }

        surface.pop_clip();
    }

    fn render_drive_cards(&mut self, surface: &mut WindowSurface, core: &GraphicsCore) {
        let p = self.palette;
        let is_list = matches!(self.tab().location, Location::ThisPc)
            && matches!(self.tab().view_mode, ViewMode::Details | ViewMode::List);
        let cards = self.layout.drive_cards.clone();
        for (i, r) in cards {
            let Some(d) = self.drives.get(i).cloned() else {
                continue;
            };
            let is_sel = self.selected_drive == Some(i);
            let is_hover = self.hover == HitTarget::DriveCard(i);
            if is_sel {
                surface.fill_rounded_rect(r.to_d2d(), 5.0, if is_hover { p.selected_hover_bg } else { p.selected_bg });
                surface.stroke_rounded_rect(r.to_d2d(), 5.0, p.selected_border, 1.0);
            } else if is_hover {
                surface.fill_rounded_rect(r.to_d2d(), 5.0, p.hover_bg);
                surface.stroke_rounded_rect(r.to_d2d(), 5.0, p.stroke_card, 1.0);
            }
            let icon_key = format!("__DRIVE__:{}", d.root.to_string_lossy());
            if is_list {
                let name_w = (r.w * 0.34).max(150.0);
                let type_w = (r.w * 0.17).max(90.0);
                let total_w = (r.w * 0.14).max(76.0);
                let free_w = (r.w * 0.14).max(76.0);
                let fs_w = (r.w - name_w - type_w - total_w - free_w - 16.0).max(56.0);
                let mut cx = r.x + 8.0;
                surface.draw_shell_icon(&icon_key, false, Rect::new(cx, r.y + 7.0, 20.0, 20.0).to_d2d(), 1.0, core);
                surface.draw_text(&d.display_name, Rect::new(cx + 28.0, r.y, (name_w - 34.0).max(40.0), r.h).to_d2d(), TextStyle::Body, p.text_primary, core);
                cx += name_w;
                let dtype = match d.drive_type {
                    2 => t("Removable Disk"),
                    4 => t("Network Drive"),
                    5 => t("CD Drive"),
                    _ => t("Local Disk"),
                };
                surface.draw_text(dtype, Rect::new(cx, r.y, type_w - 6.0, r.h).to_d2d(), TextStyle::Caption, p.text_secondary, core);
                cx += type_w;
                let total_txt = if d.total_bytes > 0 { format_size_exact(d.total_bytes) } else { String::new() };
                surface.draw_text(&total_txt, Rect::new(cx, r.y, total_w - 6.0, r.h).to_d2d(), TextStyle::Caption, p.text_secondary, core);
                cx += total_w;
                let free_txt = if d.total_bytes > 0 { format_size_exact(d.free_bytes) } else { String::new() };
                surface.draw_text(&free_txt, Rect::new(cx, r.y, free_w - 6.0, r.h).to_d2d(), TextStyle::Caption, p.text_secondary, core);
                cx += free_w;
                surface.draw_text(&d.file_system, Rect::new(cx, r.y, fs_w.min(60.0), r.h).to_d2d(), TextStyle::Caption, p.text_secondary, core);
                if d.total_bytes > 0 && fs_w > 110.0 {
                    let bar_w = (fs_w - 68.0).clamp(40.0, 96.0);
                    let bar = Rect::new(cx + 58.0, r.y + 12.0, bar_w, 10.0);
                    surface.fill_rounded_rect(bar.to_d2d(), 2.0, p.meter_track);
                    if d.used_ratio >= 0.005 {
                        let fill_col = if d.used_ratio > 0.90 { p.meter_warn } else { p.meter_fill };
                        surface.fill_rounded_rect(Rect::new(bar.x, bar.y, bar.w * d.used_ratio.clamp(0.0, 1.0), bar.h).to_d2d(), 2.0, fill_col);
                    }
                }
            } else {
                surface.draw_shell_icon(&icon_key, true, Rect::new(r.x + 12.0, r.y + 16.0, 42.0, 42.0).to_d2d(), 1.0, core);
                surface.draw_text(&d.display_name, Rect::new(r.x + 62.0, r.y + 12.0, r.w - 72.0, 20.0).to_d2d(), TextStyle::SemiBold, p.text_primary, core);

                let bar = Rect::new(r.x + 62.0, r.y + 35.0, r.w - 74.0, 13.0);
                surface.fill_rounded_rect(bar.to_d2d(), 2.0, p.meter_track);
                if d.total_bytes > 0 {
                    if d.used_ratio >= 0.005 {
                        let fill_col = if d.used_ratio > 0.90 { p.meter_warn } else { p.meter_fill };
                        surface.fill_rounded_rect(Rect::new(bar.x, bar.y, bar.w * d.used_ratio.clamp(0.0, 1.0), bar.h).to_d2d(), 2.0, fill_col);
                    }
                    let subtitle = if is_tr() {
                        format!("{} boş / {} toplam", format_size_exact(d.free_bytes), format_size_exact(d.total_bytes))
                    } else {
                        format!("{} free of {}", format_size_exact(d.free_bytes), format_size_exact(d.total_bytes))
                    };
                    surface.draw_text(&subtitle, Rect::new(r.x + 62.0, r.y + 52.0, r.w - 72.0, 16.0).to_d2d(), TextStyle::Caption, p.text_secondary, core);
                }
            }
        }
        let pcards = self.layout.portable_cards.clone();
        for (i, r) in pcards {
            let Some(pd) = self.portable_devices.get(i).cloned() else {
                continue;
            };
            let is_sel = self.selected_portable == Some(i);
            let is_hover = self.hover == HitTarget::PortableDeviceCard(i);
            if is_sel {
                surface.fill_rounded_rect(r.to_d2d(), 5.0, if is_hover { p.selected_hover_bg } else { p.selected_bg });
                surface.stroke_rounded_rect(r.to_d2d(), 5.0, p.selected_border, 1.0);
            } else if is_hover {
                surface.fill_rounded_rect(r.to_d2d(), 5.0, p.hover_bg);
                surface.stroke_rounded_rect(r.to_d2d(), 5.0, p.stroke_card, 1.0);
            }
            if is_list {
                let name_w = (r.w * 0.34).max(150.0);
                let cx = r.x + 8.0;
                let icon_r = Rect::new(cx, r.y + 7.0, 20.0, 20.0);
                if !surface.draw_shell_thumbnail(Path::new(&pd.parsing_path), "", 32, icon_r.to_d2d(), 1.0, core) {
                    surface.draw_shell_icon("__THIS_PC__", false, icon_r.to_d2d(), 1.0, core);
                }
                surface.draw_text(&pd.name, Rect::new(cx + 28.0, r.y, (name_w - 34.0).max(40.0), r.h).to_d2d(), TextStyle::Body, p.text_primary, core);
                surface.draw_text(&pd.description, Rect::new(cx + name_w, r.y, (r.w - name_w - 16.0).max(80.0), r.h).to_d2d(), TextStyle::Caption, p.text_secondary, core);
            } else {
                let icon_r = Rect::new(r.x + 12.0, r.y + 16.0, 42.0, 42.0);
                if !surface.draw_shell_thumbnail(Path::new(&pd.parsing_path), "", 64, icon_r.to_d2d(), 1.0, core) {
                    surface.draw_shell_icon("__THIS_PC__", true, icon_r.to_d2d(), 1.0, core);
                }
                surface.draw_text(&pd.name, Rect::new(r.x + 62.0, r.y + 18.0, r.w - 72.0, 20.0).to_d2d(), TextStyle::SemiBold, p.text_primary, core);
                surface.draw_text(&pd.description, Rect::new(r.x + 62.0, r.y + 40.0, r.w - 72.0, 16.0).to_d2d(), TextStyle::Caption, p.text_secondary, core);
            }
        }
    }

    fn render_details_header(&self, surface: &WindowSurface, core: &GraphicsCore) {
        let p = self.palette;
        let hr = self.layout.header_rect;
        surface.push_clip(hr.to_d2d());
        surface.draw_line(hr.x, hr.bottom(), hr.right(), hr.bottom(), p.divider, 1.0);

        let sort_col = self.tab().sort_col;
        let sort_order = self.tab().sort_order;
        for (i, (r, col, label)) in self.layout.header_cols.iter().enumerate() {
            if self.hover == HitTarget::ColHeader(*col) {
                surface.fill_rect(r.to_d2d(), p.hover_bg);
            }
            let text_r = if *col == SortColumn::Size {
                Rect::new(r.x + 6.0, r.y, r.w - 16.0, r.h)
            } else {
                Rect::new(r.x + 8.0, r.y, r.w - 22.0, r.h)
            };
            surface.draw_text(label, text_r.to_d2d(), if *col == SortColumn::Size { TextStyle::BodyRight } else { TextStyle::Caption }, p.text_secondary, core);
            if *col == sort_col {
                let g = if sort_order == SortOrder::Ascending { glyph::CHEVRON_UP } else { glyph::CHEVRON_DOWN };
                surface.draw_text(g, Rect::new(r.right() - 18.0, r.y, 14.0, r.h).to_d2d(), TextStyle::Glyph10, p.text_secondary, core);
            }
            if i < 3 {
                surface.draw_line(r.right(), r.y + 6.0, r.right(), r.bottom() - 6.0, p.divider, 1.0);
            }
        }
        surface.pop_clip();
    }

    fn render_group_headers(&self, surface: &WindowSurface, core: &GraphicsCore) {
        if self.layout.group_headers.is_empty() {
            return;
        }
        let p = self.palette;
        let vp = self.layout.list_viewport;
        for (hy, label, count) in &self.layout.group_headers {
            let text = format!("{} ({})", label, count);
            surface.draw_text(
                glyph::CHEVRON_DOWN,
                Rect::new(vp.x + 10.0, *hy + 5.0, 14.0, 22.0).to_d2d(),
                TextStyle::Glyph10,
                p.text_secondary,
                core,
            );
            let tw = core.measure_text_width(&text, TextStyle::SemiBold) + 8.0;
            surface.draw_text(
                &text,
                Rect::new(vp.x + 28.0, *hy + 4.0, tw.max(60.0), 24.0).to_d2d(),
                TextStyle::SemiBold,
                p.text_primary,
                core,
            );
            let line_x = vp.x + 34.0 + tw;
            if line_x < vp.right() - 18.0 {
                surface.draw_line(
                    line_x,
                    *hy + 16.0,
                    vp.right() - 18.0,
                    *hy + 16.0,
                    p.divider,
                    1.0,
                );
            }
        }
    }

    fn render_details_rows(&mut self, surface: &mut WindowSurface, core: &GraphicsCore) {
        let p = self.palette;
        let vp = self.layout.list_viewport;
        surface.push_clip(vp.to_d2d());

        if self.tab().entries.is_empty() {
            let msg = if !self.tab().search_query.is_empty() {
                t("No items match your search.").to_string()
            } else if let Location::NetworkHost(host) = &self.tab().location {
                if is_tr() {
                    format!(
                        "\\\\{} üzerinde görünür paylaşılan klasör yok. Yönetimsel paylaşımları (ör. C$) görmek için Görünüm > Gizli öğeler seçeneğini açın.",
                        host
                    )
                } else {
                    format!(
                        "No shared folders visible on \\\\{}. Enable 'Hidden items' in View to inspect administrative shares (e.g. C$), or check sharing permissions.",
                        host
                    )
                }
            } else if matches!(self.tab().location, Location::Tag(_)) {
                t("No items with this tag").to_string()
            } else {
                t("This folder is empty.").to_string()
            };
            surface.draw_text(&msg, Rect::new(vp.x + 24.0, vp.y + 28.0, (vp.w - 48.0).max(120.0), 56.0).to_d2d(), TextStyle::BodyCenterWrap, p.text_secondary, core);
            surface.pop_clip();
            return;
        }

        self.render_group_headers(surface, core);
        let item_rects = self.layout.item_rects.clone();
        let cols: [f32; 4] = if self.layout.header_cols.len() == 4 {
            [
                self.layout.header_cols[0].0.w,
                self.layout.header_cols[1].0.w,
                self.layout.header_cols[2].0.w,
                self.layout.header_cols[3].0.w,
            ]
        } else {
            self.col_widths
        };
        let base_x = self.layout.content_card.x + 8.0;

        for (idx, r) in item_rects {
            let Some(entry) = self.tabs[self.active_tab].entries.get(idx).cloned() else {
                continue;
            };
            let is_sel = self.tab().selected.contains(&idx);
            let is_hover = self.hover == HitTarget::FileItem(idx);
            let opacity = if self.cut_paths.contains(&entry.path) || entry.is_hidden { 0.55 } else { 1.0 };

            if is_sel {
                surface.fill_rounded_rect(r.to_d2d(), 4.0, if is_hover { p.selected_hover_bg } else { p.selected_bg });
                surface.stroke_rounded_rect(r.to_d2d(), 4.0, p.selected_border, 1.0);
            } else if is_hover {
                surface.fill_rounded_rect(r.to_d2d(), 4.0, p.hover_bg);
            }

            let icon_r = Rect::new(base_x + 6.0, r.y + (r.h - 16.0) * 0.5, 16.0, 16.0);
            surface.draw_shell_icon(&entry.icon_key, false, icon_r.to_d2d(), opacity, core);

            let tag_colors = self.tag_store.colors_for_path(&entry.path);
            let dots_w = if tag_colors.is_empty() {
                0.0
            } else {
                tag_colors.len() as f32 * 10.0 + 4.0
            };
            let name_r = Rect::new(base_x + 28.0, r.y, (cols[0] - 34.0 - dots_w).max(20.0), r.h);
            if self.focused_input == FocusedInput::RenameBox && self.rename_index == Some(idx) {
                let edit_r = Rect::new(name_r.x - 2.0, r.y + 3.0, name_r.w.min(340.0), r.h - 6.0);
                surface.fill_rounded_rect(edit_r.to_d2d(), 4.0, p.input_bg_focused);
                surface.stroke_rounded_rect(edit_r.to_d2d(), 4.0, p.accent, 1.0);
                self.render_text_input(surface, core, &self.rename_input, Rect::new(edit_r.x + 6.0, edit_r.y, edit_r.w - 12.0, edit_r.h), TextStyle::Body, "", true);
            } else {
                surface.draw_text(&entry.name, name_r.to_d2d(), TextStyle::Body, with_alpha(p.text_primary, opacity), core);
            }
            if !tag_colors.is_empty() {
                let mut tx = base_x + cols[0] - dots_w - 4.0;
                let ty = r.y + (r.h - 7.0) * 0.5;
                for rgb in tag_colors {
                    surface.fill_rounded_rect(
                        Rect::new(tx, ty, 7.0, 7.0).to_d2d(),
                        3.5,
                        tag_rgb_color(rgb, opacity),
                    );
                    tx += 10.0;
                }
            }

            let date_x = base_x + cols[0];
            surface.draw_text(&entry.modified_str, Rect::new(date_x + 8.0, r.y, (cols[1] - 12.0).max(0.0), r.h).to_d2d(), TextStyle::Caption, p.text_secondary, core);
            let type_x = date_x + cols[1];
            let col3_text = if !entry.rel_folder.is_empty() {
                entry.rel_folder.as_str()
            } else {
                entry.type_name.as_str()
            };
            let col3_color = if !entry.rel_folder.is_empty() {
                p.accent
            } else {
                p.text_secondary
            };
            surface.draw_text(col3_text, Rect::new(type_x + 8.0, r.y, (cols[2] - 12.0).max(0.0), r.h).to_d2d(), TextStyle::Caption, col3_color, core);
            let size_x = type_x + cols[2];
            surface.draw_text(&entry.size_str, Rect::new(size_x + 4.0, r.y, (cols[3] - 14.0).max(0.0), r.h).to_d2d(), TextStyle::BodyRight, p.text_secondary, core);
        }

        surface.pop_clip();
    }

    fn render_compact_list(&mut self, surface: &mut WindowSurface, core: &GraphicsCore) {
        let p = self.palette;
        let vp = self.layout.list_viewport;
        surface.push_clip(vp.to_d2d());
        self.render_group_headers(surface, core);
        let item_rects = self.layout.item_rects.clone();

        for (idx, r) in item_rects {
            let Some(entry) = self.tabs[self.active_tab].entries.get(idx).cloned() else {
                continue;
            };
            let is_sel = self.tab().selected.contains(&idx);
            let is_hover = self.hover == HitTarget::FileItem(idx);
            let opacity = if self.cut_paths.contains(&entry.path) || entry.is_hidden { 0.55 } else { 1.0 };
            if is_sel {
                surface.fill_rounded_rect(r.to_d2d(), 4.0, if is_hover { p.selected_hover_bg } else { p.selected_bg });
                surface.stroke_rounded_rect(r.to_d2d(), 4.0, p.selected_border, 1.0);
            } else if is_hover {
                surface.fill_rounded_rect(r.to_d2d(), 4.0, p.hover_bg);
            }
            surface.draw_shell_icon(&entry.icon_key, false, Rect::new(r.x + 6.0, r.y + (r.h - 16.0) * 0.5, 16.0, 16.0).to_d2d(), opacity, core);
            let name_r = Rect::new(r.x + 28.0, r.y, (r.w - 34.0).max(20.0), r.h);
            if self.focused_input == FocusedInput::RenameBox && self.rename_index == Some(idx) {
                surface.fill_rounded_rect(name_r.to_d2d(), 4.0, p.input_bg_focused);
                surface.stroke_rounded_rect(name_r.to_d2d(), 4.0, p.accent, 1.0);
                self.render_text_input(surface, core, &self.rename_input, Rect::new(name_r.x + 4.0, name_r.y, name_r.w - 8.0, name_r.h), TextStyle::Caption, "", true);
            } else {
                surface.draw_text(&entry.name, name_r.to_d2d(), TextStyle::Caption, with_alpha(p.text_primary, opacity), core);
            }
        }
        surface.pop_clip();
    }

    fn render_tiles_view(&mut self, surface: &mut WindowSurface, core: &GraphicsCore) {
        let p = self.palette;
        let vp = self.layout.list_viewport;
        surface.push_clip(vp.to_d2d());
        self.render_group_headers(surface, core);
        let item_rects = self.layout.item_rects.clone();

        for (idx, r) in item_rects {
            let Some(entry) = self.tabs[self.active_tab].entries.get(idx).cloned() else {
                continue;
            };
            let is_sel = self.tab().selected.contains(&idx);
            let is_hover = self.hover == HitTarget::FileItem(idx);
            let opacity = if self.cut_paths.contains(&entry.path) || entry.is_hidden { 0.55 } else { 1.0 };
            if is_sel {
                surface.fill_rounded_rect(r.to_d2d(), 5.0, if is_hover { p.selected_hover_bg } else { p.selected_bg });
                surface.stroke_rounded_rect(r.to_d2d(), 5.0, p.selected_border, 1.0);
            } else if is_hover {
                surface.fill_rounded_rect(r.to_d2d(), 5.0, p.hover_bg);
            }
            let icon_r = Rect::new(r.x + 8.0, r.y + 9.0, 42.0, 42.0);
            if !surface.draw_shell_thumbnail(&entry.path, &entry.extension, 96, icon_r.to_d2d(), opacity, core) {
                surface.draw_shell_icon(&entry.icon_key, true, icon_r.to_d2d(), opacity, core);
            }
            let tx = r.x + 58.0;
            let tw = (r.w - 64.0).max(20.0);
            if self.focused_input == FocusedInput::RenameBox && self.rename_index == Some(idx) {
                let er = Rect::new(tx, r.y + 6.0, tw, 22.0);
                surface.fill_rounded_rect(er.to_d2d(), 4.0, p.input_bg_focused);
                surface.stroke_rounded_rect(er.to_d2d(), 4.0, p.accent, 1.0);
                self.render_text_input(surface, core, &self.rename_input, Rect::new(er.x + 4.0, er.y, er.w - 8.0, er.h), TextStyle::Caption, "", true);
            } else {
                surface.draw_text(&entry.name, Rect::new(tx, r.y + 6.0, tw, 18.0).to_d2d(), TextStyle::Body, with_alpha(p.text_primary, opacity), core);
            }
            surface.draw_text(&entry.type_name, Rect::new(tx, r.y + 24.0, tw, 15.0).to_d2d(), TextStyle::Caption, p.text_secondary, core);
            if !entry.size_str.is_empty() {
                surface.draw_text(&entry.size_str, Rect::new(tx, r.y + 39.0, tw, 15.0).to_d2d(), TextStyle::Caption, p.text_disabled, core);
            }
        }
        surface.pop_clip();
    }

    fn render_content_list_view(&mut self, surface: &mut WindowSurface, core: &GraphicsCore) {
        let p = self.palette;
        let vp = self.layout.list_viewport;
        surface.push_clip(vp.to_d2d());
        self.render_group_headers(surface, core);
        let item_rects = self.layout.item_rects.clone();

        for (idx, r) in item_rects {
            let Some(entry) = self.tabs[self.active_tab].entries.get(idx).cloned() else {
                continue;
            };
            let is_sel = self.tab().selected.contains(&idx);
            let is_hover = self.hover == HitTarget::FileItem(idx);
            let opacity = if self.cut_paths.contains(&entry.path) || entry.is_hidden { 0.55 } else { 1.0 };
            if is_sel {
                surface.fill_rounded_rect(r.to_d2d(), 5.0, if is_hover { p.selected_hover_bg } else { p.selected_bg });
                surface.stroke_rounded_rect(r.to_d2d(), 5.0, p.selected_border, 1.0);
            } else if is_hover {
                surface.fill_rounded_rect(r.to_d2d(), 5.0, p.hover_bg);
            }
            surface.draw_line(r.x + 8.0, r.bottom() + 1.0, r.right() - 8.0, r.bottom() + 1.0, p.divider, 1.0);
            let icon_r = Rect::new(r.x + 10.0, r.y + 8.0, 34.0, 34.0);
            if !surface.draw_shell_thumbnail(&entry.path, &entry.extension, 96, icon_r.to_d2d(), opacity, core) {
                surface.draw_shell_icon(&entry.icon_key, true, icon_r.to_d2d(), opacity, core);
            }
            let tx = r.x + 54.0;
            let right_w = 180.0;
            let left_w = (r.w - 60.0 - right_w).max(60.0);
            if self.focused_input == FocusedInput::RenameBox && self.rename_index == Some(idx) {
                let er = Rect::new(tx, r.y + 6.0, left_w.min(340.0), 22.0);
                surface.fill_rounded_rect(er.to_d2d(), 4.0, p.input_bg_focused);
                surface.stroke_rounded_rect(er.to_d2d(), 4.0, p.accent, 1.0);
                self.render_text_input(surface, core, &self.rename_input, Rect::new(er.x + 4.0, er.y, er.w - 8.0, er.h), TextStyle::Body, "", true);
            } else {
                surface.draw_text(&entry.name, Rect::new(tx, r.y + 6.0, left_w, 19.0).to_d2d(), TextStyle::SemiBold, with_alpha(p.text_primary, opacity), core);
            }
            let sub_info = if !entry.rel_folder.is_empty() {
                format!("{}: {}", t("Folder"), entry.rel_folder)
            } else {
                format!("{}: {}", t("Type"), entry.type_name)
            };
            surface.draw_text(&sub_info, Rect::new(tx, r.y + 26.0, left_w, 16.0).to_d2d(), TextStyle::Caption, p.text_secondary, core);
            surface.draw_text(&format!("Modified: {}", entry.modified_str), Rect::new(r.right() - right_w - 10.0, r.y + 6.0, right_w, 18.0).to_d2d(), TextStyle::BodyRight, p.text_secondary, core);
            if !entry.size_str.is_empty() {
                surface.draw_text(&format!("Size: {}", entry.size_str), Rect::new(r.right() - right_w - 10.0, r.y + 26.0, right_w, 16.0).to_d2d(), TextStyle::BodyRight, p.text_secondary, core);
            }
        }
        surface.pop_clip();
    }

    fn render_icon_grid(&mut self, surface: &mut WindowSurface, core: &GraphicsCore) {
        let p = self.palette;
        let vp = self.layout.list_viewport;
        surface.push_clip(vp.to_d2d());

        if self.tab().entries.is_empty() {
            let msg = if matches!(self.tab().location, Location::Gallery) {
                t("No photos found in Pictures.")
            } else {
                t("This folder is empty.")
            };
            surface.draw_text(msg, Rect::new(vp.x, vp.y + 28.0, vp.w, 28.0).to_d2d(), TextStyle::BodyCenterWrap, p.text_secondary, core);
            surface.pop_clip();
            return;
        }

        self.render_group_headers(surface, core);
        let (icon_sz, thumb_req): (f32, u32) = match self.tab().view_mode {
            ViewMode::ExtraLargeIcons => (176.0, 256),
            ViewMode::LargeIcons => (96.0, 160),
            _ => (62.0, 96),
        };
        let item_rects = self.layout.item_rects.clone();

        for (idx, r) in item_rects {
            let Some(entry) = self.tabs[self.active_tab].entries.get(idx).cloned() else {
                continue;
            };
            let is_sel = self.tab().selected.contains(&idx);
            let is_hover = self.hover == HitTarget::FileItem(idx);
            let opacity = if self.cut_paths.contains(&entry.path) || entry.is_hidden { 0.55 } else { 1.0 };

            if is_sel {
                surface.fill_rounded_rect(r.to_d2d(), 6.0, if is_hover { p.selected_hover_bg } else { p.selected_bg });
                surface.stroke_rounded_rect(r.to_d2d(), 6.0, p.selected_border, 1.0);
            } else if is_hover {
                surface.fill_rounded_rect(r.to_d2d(), 6.0, p.hover_bg);
            }

            let thumb_h = (r.h - 42.0).max(icon_sz);
            let thumb_r = Rect::new(r.x + 8.0, r.y + 6.0, (r.w - 16.0).max(icon_sz), thumb_h);
            if !surface.draw_shell_thumbnail(&entry.path, &entry.extension, thumb_req, thumb_r.to_d2d(), opacity, core) {
                let ix = r.x + (r.w - icon_sz) * 0.5;
                let iy = r.y + 10.0;
                surface.draw_shell_icon(&entry.icon_key, true, Rect::new(ix, iy, icon_sz, icon_sz).to_d2d(), opacity, core);
            }
            let label_r = Rect::new(r.x + 6.0, thumb_r.bottom() + 4.0, r.w - 12.0, (r.bottom() - thumb_r.bottom() - 6.0).max(20.0));
            if self.focused_input == FocusedInput::RenameBox && self.rename_index == Some(idx) {
                surface.fill_rounded_rect(label_r.to_d2d(), 4.0, p.input_bg_focused);
                surface.stroke_rounded_rect(label_r.to_d2d(), 4.0, p.accent, 1.0);
                self.render_text_input(surface, core, &self.rename_input, label_r, TextStyle::Caption, "", true);
            } else {
                surface.draw_text(&entry.name, label_r.to_d2d(), TextStyle::BodyCenterWrap, with_alpha(p.text_primary, opacity), core);
            }
            let tag_colors = self.tag_store.colors_for_path(&entry.path);
            if !tag_colors.is_empty() {
                let mut tx = r.right() - 12.0;
                let ty = r.y + 7.0;
                for rgb in tag_colors.into_iter().rev() {
                    surface.fill_rounded_rect(
                        Rect::new(tx, ty, 7.0, 7.0).to_d2d(),
                        3.5,
                        tag_rgb_color(rgb, opacity),
                    );
                    tx -= 10.0;
                    if tx < r.x + 6.0 {
                        break;
                    }
                }
            }
        }

        surface.pop_clip();
    }

    fn render_status_bar(&self, surface: &WindowSurface, core: &GraphicsCore) {
        let p = self.palette;
        let sr = self.layout.status_rect;
        surface.fill_rect(sr.to_d2d(), p.status_bar_bg);
        surface.draw_line(0.0, sr.y, sr.w, sr.y, p.divider, 1.0);

        let tab = self.tab();
        let summary = match tab.location {
            Location::Home => {
                let qa_count = self.quick_access.len();
                let d_count = self.drives.len();
                if is_tr() {
                    format!("{} sabitlenmiş klasör  |  {} sürücü", qa_count, d_count)
                } else {
                    let qa_word = if qa_count == 1 { "pinned folder" } else { "pinned folders" };
                    let d_word = if d_count == 1 { "drive" } else { "drives" };
                    format!("{} {}  |  {} {}", qa_count, qa_word, d_count, d_word)
                }
            }
            Location::ThisPc => {
                let d_count = self.drives.len();
                if is_tr() {
                    format!("{} sürücü", d_count)
                } else {
                    let d_word = if d_count == 1 { "drive" } else { "drives" };
                    format!("{} {}", d_count, d_word)
                }
            }
            Location::Network => {
                if self.network_scanning {
                    t("Searching network...").to_string()
                } else {
                    let n = self.network_items.len();
                    if is_tr() {
                        format!("{} öğe", n)
                    } else {
                        let w = if n == 1 { "item" } else { "items" };
                        format!("{} {}", n, w)
                    }
                }
            }
            Location::NetworkHost(_) => {
                let total = tab.entries.len();
                if is_tr() {
                    format!("{} paylaşılan klasör", total)
                } else {
                    let item_word = if total == 1 { "shared folder" } else { "shared folders" };
                    format!("{} {}", total, item_word)
                }
            }
            Location::Directory(_)
            | Location::Gallery
            | Location::Tag(_)
            | Location::ShellFolder { .. } => {
                let total = tab.entries.len();
                if is_tr() {
                    if tab.selected.is_empty() {
                        format!("{} öğe", total)
                    } else {
                        let sel_count = tab.selected.len();
                        let sel_bytes: u64 = tab
                            .selected
                            .iter()
                            .filter_map(|&i| tab.entries.get(i))
                            .filter(|e| !e.is_dir)
                            .map(|e| e.size)
                            .sum();
                        if sel_bytes > 0 {
                            format!("{} öğe  |  {} öğe seçili  {}", total, sel_count, format_size_exact(sel_bytes))
                        } else {
                            format!("{} öğe  |  {} öğe seçili", total, sel_count)
                        }
                    }
                } else {
                    let item_word = if total == 1 { "item" } else { "items" };
                    if tab.selected.is_empty() {
                        format!("{} {}", total, item_word)
                    } else {
                        let sel_count = tab.selected.len();
                        let sel_word = if sel_count == 1 { "item" } else { "items" };
                        let sel_bytes: u64 = tab
                            .selected
                            .iter()
                            .filter_map(|&i| tab.entries.get(i))
                            .filter(|e| !e.is_dir)
                            .map(|e| e.size)
                            .sum();
                        if sel_bytes > 0 {
                            format!("{} {}  |  {} {} selected  {}", total, item_word, sel_count, sel_word, format_size_exact(sel_bytes))
                        } else {
                            format!("{} {}  |  {} {} selected", total, item_word, sel_count, sel_word)
                        }
                    }
                }
            }
        };

        let summary = if self.search_in_progress {
            format!("{}  •  {}", summary, t("Searching..."))
        } else if self.search_used_everything && !tab.search_query.trim().is_empty() {
            format!("{}  •  Everything", summary)
        } else {
            summary
        };
        let summary = if let Some(msg) = &self.update_status_msg {
            format!("{}  •  {}", summary, msg)
        } else if self.hover == HitTarget::StatusRestoreBtn {
            format!("{}  •  {}", summary, t("Restore default Windows Explorer"))
        } else if self.hover == HitTarget::StatusUpdateBtn {
            format!("{}  •  {}", summary, t("Check for updates"))
        } else {
            summary
        };

        let text_w = (core.measure_text_width(&summary, TextStyle::Caption) + 12.0)
            .min((sr.w - 280.0).max(80.0));
        surface.draw_text(&summary, Rect::new(14.0, sr.y, text_w, sr.h).to_d2d(), TextStyle::Caption, p.text_secondary, core);

        if let Some(branch) = &self.git_branch {
            let label = format!("git: {}", branch);
            let bw = (core.measure_text_width(&label, TextStyle::Caption) + 18.0).clamp(56.0, 180.0);
            let bx = (14.0 + text_w + 10.0).min(sr.w - 138.0 - bw);
            if bx > 14.0 + text_w + 2.0 {
                let br = Rect::new(bx, sr.y + 4.0, bw, sr.h - 8.0);
                surface.fill_rounded_rect(br.to_d2d(), 10.0, p.accent_wash);
                surface.stroke_rounded_rect(br.to_d2d(), 10.0, p.accent, 1.0);
                surface.draw_text(&label, Rect::new(br.x + 9.0, br.y, br.w - 18.0, br.h).to_d2d(), TextStyle::Caption, p.accent, core);
            }
        }

        let rb = self.layout.status_restore_btn;
        let rb_hover = self.hover == HitTarget::StatusRestoreBtn;
        if rb_hover {
            surface.fill_rounded_rect(
                rb.to_d2d(),
                4.0,
                windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F {
                    r: 0.77,
                    g: 0.17,
                    b: 0.11,
                    a: 0.85,
                },
            );
        }
        surface.draw_text(
            glyph::CLOSE,
            rb.to_d2d(),
            TextStyle::Glyph10,
            if rb_hover {
                windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 1.0,
                }
            } else {
                p.text_secondary
            },
            core,
        );

        let ub = self.layout.status_update_btn;
        if self.hover == HitTarget::StatusUpdateBtn || self.update_ready_version.is_some() {
            surface.fill_rounded_rect(
                ub.to_d2d(),
                4.0,
                if self.hover == HitTarget::StatusUpdateBtn { p.hover_bg } else { p.accent_wash },
            );
        }
        let u_color = if self.update_ready_version.is_some() || self.update_checking {
            p.accent
        } else {
            p.text_secondary
        };
        surface.draw_text(glyph::REFRESH, ub.to_d2d(), TextStyle::Glyph12, u_color, core);
        if self.update_ready_version.is_some() {
            surface.fill_rounded_rect(
                Rect::new(ub.right() - 7.0, ub.y + 2.0, 5.0, 5.0).to_d2d(),
                2.5,
                p.accent,
            );
        }

        let db = self.layout.status_details_btn;
        let gb = self.layout.status_grid_btn;
        if tab.view_mode == ViewMode::Details || self.hover == HitTarget::StatusDetailsBtn {
            surface.fill_rounded_rect(db.to_d2d(), 4.0, if tab.view_mode == ViewMode::Details { p.selected_bg } else { p.hover_bg });
        }
        surface.draw_text(glyph::LIST_VIEW, db.to_d2d(), TextStyle::Glyph12, if tab.view_mode == ViewMode::Details { p.text_primary } else { p.text_secondary }, core);

        if tab.view_mode != ViewMode::Details || self.hover == HitTarget::StatusGridBtn {
            surface.fill_rounded_rect(gb.to_d2d(), 4.0, if tab.view_mode != ViewMode::Details { p.selected_bg } else { p.hover_bg });
        }
        surface.draw_text(glyph::GRID_VIEW, gb.to_d2d(), TextStyle::Glyph12, if tab.view_mode != ViewMode::Details { p.text_primary } else { p.text_secondary }, core);
    }

    fn render_popover(&mut self, surface: &mut WindowSurface, core: &GraphicsCore) {
        let p = self.palette;
        let pr = self.layout.popover_rect;

        surface.fill_rounded_rect(Rect::new(pr.x + 1.0, pr.y + 4.0, pr.w, pr.h).to_d2d(), 8.0, p.shadow);
        surface.fill_rounded_rect(pr.to_d2d(), 8.0, p.popover_bg);
        surface.stroke_rounded_rect(pr.to_d2d(), 8.0, p.stroke_control, 1.0);

        let rows: Vec<(Rect, String, &'static str, Option<String>, bool, PopoverCheckStyle)> = self
            .layout
            .popover_items
            .iter()
            .map(|r| (r.rect, r.label.clone(), r.glyph, r.icon_key.clone(), r.checked, r.check_style))
            .collect();

        let has_any_icon = rows
            .iter()
            .any(|(_, _, g, icon_key, _, _)| icon_key.is_some() || !g.is_empty());

        for (i, (ir, label, g, icon_key, checked, check_style)) in rows.into_iter().enumerate() {
            if self.hover == HitTarget::PopoverItem(i) {
                surface.fill_rounded_rect(ir.to_d2d(), 5.0, p.hover_bg);
            }
            // Column 1: selection indicator (RadioDot or Checkmark) on the far left
            if checked {
                match check_style {
                    PopoverCheckStyle::RadioDot => {
                        let dot = Rect::new(ir.x + 9.0, ir.y + (ir.h - 5.0) * 0.5, 5.0, 5.0);
                        surface.fill_rounded_rect(dot.to_d2d(), 2.5, p.accent);
                    }
                    PopoverCheckStyle::Checkmark => {
                        surface.draw_text(glyph::CHECK, Rect::new(ir.x + 6.0, ir.y, 14.0, ir.h).to_d2d(), TextStyle::Glyph10, p.accent, core);
                    }
                    PopoverCheckStyle::None => {}
                }
            }
            // Column 2: icon/glyph (always visible even when checked!)
            let icon_x = ir.x + 24.0;
            if let Some(key) = icon_key {
                surface.draw_shell_icon(&key, false, Rect::new(icon_x, ir.y + 6.0, 16.0, 16.0).to_d2d(), 1.0, core);
            } else if !g.is_empty() {
                surface.draw_text(g, Rect::new(icon_x, ir.y, 16.0, ir.h).to_d2d(), TextStyle::Glyph12, p.text_secondary, core);
            }
            // Column 3: label
            let text_x = if has_any_icon { ir.x + 48.0 } else { ir.x + 26.0 };
            surface.draw_text(&label, Rect::new(text_x, ir.y, (ir.right() - text_x - 8.0).max(20.0), ir.h).to_d2d(), TextStyle::Caption, p.text_primary, core);
        }
    }

    fn render_text_input(
        &self,
        surface: &WindowSurface,
        core: &GraphicsCore,
        input: &TextInputState,
        rect: Rect,
        style: TextStyle,
        placeholder: &str,
        is_focused: bool,
    ) {
        let p = self.palette;
        surface.push_clip(rect.to_d2d());

        if input.text.is_empty() {
            if !placeholder.is_empty() {
                surface.draw_text(placeholder, rect.to_d2d(), style, p.text_disabled, core);
            }
            if is_focused && input.caret_visible {
                let cx = rect.x + 1.0;
                surface.draw_line(cx, rect.y + 6.0, cx, rect.bottom() - 6.0, p.text_primary, 1.2);
            }
            surface.pop_clip();
            return;
        }

        if is_focused {
            if let Some((s, e)) = input.sel_range() {
                let sx = rect.x + core.measure_prefix_width(&input.text, s, style);
                let ex = rect.x + core.measure_prefix_width(&input.text, e, style);
                surface.fill_rect(Rect::new(sx, rect.y + 4.0, (ex - sx).max(2.0), rect.h - 8.0).to_d2d(), p.accent_wash);
            }
        }

        surface.draw_text(&input.text, rect.to_d2d(), style, p.text_primary, core);

        if is_focused && input.caret_visible {
            let cx = rect.x + core.measure_prefix_width(&input.text, input.cursor, style);
            surface.draw_line(cx, rect.y + 5.0, cx, rect.bottom() - 5.0, p.text_primary, 1.2);
        }

        surface.pop_clip();
    }
}


fn tag_rgb_color(rgb: u32, a: f32) -> windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F {
    windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F {
        r: ((rgb >> 16) & 0xFF) as f32 / 255.0,
        g: ((rgb >> 8) & 0xFF) as f32 / 255.0,
        b: (rgb & 0xFF) as f32 / 255.0,
        a,
    }
}

fn location_icon_key(loc: &Location) -> String {
    match loc {
        Location::Home => "__HOME__".to_string(),
        Location::Gallery => "__GALLERY__".to_string(),
        Location::ThisPc => "__THIS_PC__".to_string(),
        Location::ShellFolder { display_name, .. } => {
            if display_name == t("Recycle Bin") {
                "__RECYCLE_BIN__".to_string()
            } else {
                "__THIS_PC__".to_string()
            }
        }
        Location::Network | Location::NetworkHost(_) => "__NETWORK__".to_string(),
        Location::Tag(_) => "__HOME__".to_string(),
        Location::Directory(d) => {
            let s = d.to_string_lossy();
            if s.len() <= 3 && s.as_bytes().get(1) == Some(&b':') {
                format!("__DRIVE__:{}", s)
            } else {
                format!("__PATH__:{}", s)
            }
        }
    }
}

fn favorites_file_path() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")?;
    Some(PathBuf::from(base).join("Rustplorer").join("favorites.txt"))
}

fn load_favorites() -> Vec<PathBuf> {
    let Some(path) = favorites_file_path() else {
        return Vec::new();
    };
    let Ok(content) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    content
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(PathBuf::from)
        .filter(|p| p.exists())
        .collect()
}

fn save_favorites(items: &[PathBuf]) {
    let Some(path) = favorites_file_path() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let body = items
        .iter()
        .map(|p| p.to_string_lossy().to_string())
        .collect::<Vec<_>>()
        .join("\n");
    let _ = std::fs::write(path, body);
}

fn build_quick_look_state(entry: &FileEntry) -> QuickLookState {
    let text_preview = if !entry.is_dir
        && matches!(
            entry.extension.as_str(),
            "txt" | "md" | "rs" | "toml" | "json" | "yaml" | "yml" | "xml" | "html" | "css"
                | "js" | "ts" | "tsx" | "jsx" | "py" | "c" | "cpp" | "h" | "hpp" | "cs" | "go"
                | "java" | "kt" | "sql" | "sh" | "ps1" | "bat" | "cmd" | "ini" | "cfg" | "log"
                | "csv" | "gitignore" | "env"
        )
        && entry.size <= 2 * 1024 * 1024
    {
        use std::io::Read;
        std::fs::File::open(&entry.path).ok().and_then(|mut f| {
            let mut buf = vec![0u8; 4096];
            let n = f.read(&mut buf).ok()?;
            buf.truncate(n);
            let s = String::from_utf8_lossy(&buf).replace('\r', "");
            let lines: Vec<&str> = s.lines().take(30).collect();
            Some(lines.join("\n"))
        })
    } else {
        None
    };

    QuickLookState {
        path: entry.path.clone(),
        name: entry.name.clone(),
        ext: entry.extension.clone(),
        is_dir: entry.is_dir,
        size: entry.size,
        text_preview,
    }
}

impl ExplorerUi {
    fn render_dual_pane2(&mut self, surface: &mut WindowSurface, core: &GraphicsCore) {
        let p = self.palette;
        let pr = self.layout.pane2_rect;
        let hdr = self.layout.pane2_header;
        let vp = self.layout.pane2_viewport;
        let up_r = self.layout.pane2_up_btn;

        surface.fill_rect(pr.to_d2d(), p.content_bg);
        // Subtle vertical splitter bar
        surface.draw_line(pr.x + 0.5, pr.y, pr.x + 0.5, pr.bottom(), p.divider, 1.5);
        // Header strip
        surface.fill_rect(hdr.to_d2d(), p.command_bar_bg);
        surface.draw_line(hdr.x, hdr.bottom(), hdr.right(), hdr.bottom(), p.divider, 1.0);
        if self.pane2_focused {
            surface.draw_line(hdr.x, hdr.y + 0.5, hdr.right(), hdr.y + 0.5, p.accent, 2.0);
            surface.stroke_rounded_rect(pr.to_d2d(), 0.0, p.accent, 1.0);
        }

        let can_up = self.secondary_tab.location.parent().is_some();
        if can_up && self.hover == HitTarget::Pane2Up {
            surface.fill_rounded_rect(up_r.to_d2d(), 4.0, p.hover_bg);
        }
        surface.draw_text(
            glyph::UP,
            up_r.to_d2d(),
            TextStyle::Glyph12,
            if can_up { p.text_primary } else { p.text_disabled },
            core,
        );
        let title_key = location_icon_key(&self.secondary_tab.location);
        surface.draw_shell_icon(
            &title_key,
            false,
            Rect::new(up_r.right() + 6.0, hdr.y + 9.0, 16.0, 16.0).to_d2d(),
            1.0,
            core,
        );
        let title_str = match &self.secondary_tab.location {
            Location::Directory(d) => d.to_string_lossy().to_string(),
            other => other.display_title(),
        };
        surface.draw_text(
            &title_str,
            Rect::new(up_r.right() + 28.0, hdr.y, (hdr.w - 68.0).max(40.0), hdr.h).to_d2d(),
            TextStyle::Caption,
            p.text_primary,
            core,
        );

        surface.push_clip(vp.to_d2d());
        let items = self.layout.pane2_items.clone();
        if items.is_empty() {
            surface.draw_text(
                t("This folder is empty."),
                Rect::new(vp.x + 16.0, vp.y + 20.0, (vp.w - 32.0).max(40.0), 28.0).to_d2d(),
                TextStyle::Caption,
                p.text_secondary,
                core,
            );
        } else {
            for (idx, r) in items {
                let Some(entry) = self.secondary_tab.entries.get(idx).cloned() else {
                    continue;
                };
                let is_sel = self.secondary_tab.selected.contains(&idx);
                let is_hover = self.hover == HitTarget::Pane2Item(idx);
                if is_sel {
                    surface.fill_rounded_rect(r.to_d2d(), 4.0, p.selected_bg);
                    surface.stroke_rounded_rect(r.to_d2d(), 4.0, p.selected_border, 1.0);
                } else if is_hover {
                    surface.fill_rounded_rect(r.to_d2d(), 4.0, p.hover_bg);
                }
                surface.draw_shell_icon(
                    &entry.icon_key,
                    false,
                    Rect::new(r.x + 6.0, r.y + (r.h - 16.0) * 0.5, 16.0, 16.0).to_d2d(),
                    1.0,
                    core,
                );
                let size_w = 72.0;
                surface.draw_text(
                    &entry.name,
                    Rect::new(r.x + 28.0, r.y, (r.w - 36.0 - size_w).max(40.0), r.h).to_d2d(),
                    TextStyle::Body,
                    p.text_primary,
                    core,
                );
                if !entry.is_dir {
                    surface.draw_text(
                        &entry.size_str,
                        Rect::new(r.right() - size_w - 6.0, r.y, size_w, r.h).to_d2d(),
                        TextStyle::BodyRight,
                        p.text_secondary,
                        core,
                    );
                }
            }
        }
        surface.pop_clip();
    }

    fn render_drag_overlay(&self, surface: &WindowSurface, core: &GraphicsCore, win_w: f32, win_h: f32) {
        let Some(ov) = &self.drag_overlay else {
            return;
        };
        let p = self.palette;
        if ov.is_subfolder {
            surface.fill_rounded_rect(ov.target_rect.to_d2d(), 6.0, with_alpha(p.accent, 0.22));
            surface.stroke_rounded_rect(ov.target_rect.to_d2d(), 6.0, p.accent, 2.0);
        } else {
            let r = Rect::new(
                ov.target_rect.x + 2.0,
                ov.target_rect.y + 2.0,
                (ov.target_rect.w - 4.0).max(20.0),
                (ov.target_rect.h - 4.0).max(20.0),
            );
            surface.fill_rounded_rect(r.to_d2d(), 6.0, with_alpha(p.accent, 0.08));
            surface.stroke_rounded_rect(r.to_d2d(), 6.0, p.accent, 2.0);
        }

        let label = if is_tr() {
            if ov.is_move {
                format!("{} klasörüne taşı", ov.target_name)
            } else {
                format!("{} klasörüne kopyala", ov.target_name)
            }
        } else if ov.is_move {
            format!("Move to {}", ov.target_name)
        } else {
            format!("Copy to {}", ov.target_name)
        };
        let badge_w = (label.chars().count() as f32 * 7.2 + 44.0).clamp(130.0, 380.0);
        let badge_h = 28.0;
        let bx = (ov.cursor_x + 16.0).clamp(8.0, (win_w - badge_w - 8.0).max(8.0));
        let by = (ov.cursor_y + 18.0).clamp(8.0, (win_h - badge_h - 8.0).max(8.0));
        let br = Rect::new(bx, by, badge_w, badge_h);

        surface.fill_rounded_rect(Rect::new(bx + 1.0, by + 3.0, badge_w, badge_h).to_d2d(), 7.0, p.shadow);
        surface.fill_rounded_rect(br.to_d2d(), 7.0, p.popover_bg);
        surface.stroke_rounded_rect(br.to_d2d(), 7.0, p.accent, 1.5);
        surface.draw_text(
            glyph::FOLDER,
            Rect::new(bx + 8.0, by, 18.0, badge_h).to_d2d(),
            TextStyle::Glyph12,
            p.accent,
            core,
        );
        surface.draw_text(
            &label,
            Rect::new(bx + 29.0, by, (badge_w - 38.0).max(40.0), badge_h).to_d2d(),
            TextStyle::SemiBold,
            p.text_primary,
            core,
        );
    }

    fn render_quick_look(&mut self, surface: &mut WindowSurface, core: &GraphicsCore) {
        let Some(ql) = self.quick_look.clone() else {
            return;
        };
        let p = self.palette;
        let w = self.layout.width;
        let h = surface.height_dip();
        let scrim = windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F {
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a: 0.55,
        };
        surface.fill_rect(Rect::new(0.0, 0.0, w, h).to_d2d(), scrim);

        let qr = self.layout.quick_look_rect;
        let cr = self.layout.quick_look_close;
        surface.fill_rounded_rect(Rect::new(qr.x + 2.0, qr.y + 6.0, qr.w, qr.h).to_d2d(), 12.0, p.shadow);
        surface.fill_rounded_rect(qr.to_d2d(), 12.0, p.popover_bg);
        surface.stroke_rounded_rect(qr.to_d2d(), 12.0, p.stroke_control, 1.0);

        // Header
        let icon_k = if ql.is_dir {
            format!("__PATH__:{}", ql.path.to_string_lossy())
        } else {
            format!(".{}", ql.ext)
        };
        surface.draw_shell_icon(&icon_k, false, Rect::new(qr.x + 16.0, qr.y + 16.0, 18.0, 18.0).to_d2d(), 1.0, core);
        surface.draw_text(
            &ql.name,
            Rect::new(qr.x + 42.0, qr.y + 11.0, (qr.w - 96.0).max(80.0), 28.0).to_d2d(),
            TextStyle::Title,
            p.text_primary,
            core,
        );
        if self.hover == HitTarget::QuickLookClose {
            surface.fill_rounded_rect(cr.to_d2d(), 5.0, p.hover_bg);
        }
        surface.draw_text(glyph::CLOSE, cr.to_d2d(), TextStyle::Glyph12, p.text_primary, core);
        surface.draw_line(qr.x + 12.0, qr.y + 48.0, qr.right() - 12.0, qr.y + 48.0, p.divider, 1.0);

        // Body
        let body = Rect::new(qr.x + 20.0, qr.y + 60.0, qr.w - 40.0, (qr.h - 104.0).max(80.0));
        surface.push_clip(body.to_d2d());
        if let Some(ref text) = ql.text_preview {
            let mut ly = body.y;
            for line in text.lines() {
                if ly + 17.0 > body.bottom() {
                    break;
                }
                surface.draw_text(line, Rect::new(body.x, ly, body.w, 17.0).to_d2d(), TextStyle::Caption, p.text_primary, core);
                ly += 17.0;
            }
        } else if ql.is_dir {
            let sz = 112.0;
            let ix = body.x + (body.w - sz) * 0.5;
            let iy = body.y + (body.h - sz) * 0.4;
            surface.draw_shell_icon_large(&ql.path, "__DIR__", 128, Rect::new(ix, iy, sz, sz).to_d2d(), 1.0, core);
        } else if !surface.draw_shell_thumbnail(&ql.path, &ql.ext, 512, body.to_d2d(), 1.0, core) {
            let sz = 96.0;
            let ix = body.x + (body.w - sz) * 0.5;
            let iy = body.y + (body.h - sz) * 0.4;
            surface.draw_shell_icon(&icon_k, true, Rect::new(ix, iy, sz, sz).to_d2d(), 1.0, core);
        }
        surface.pop_clip();

        // Footer
        let fy = qr.bottom() - 34.0;
        surface.draw_line(qr.x + 12.0, fy, qr.right() - 12.0, fy, p.divider, 1.0);
        let mut meta = Vec::new();
        if !ql.is_dir {
            meta.push(format_size_exact(ql.size));
        }
        if let Some(md) = self.media_details_cache.get(&ql.path) {
            if let Some((mw, mh)) = md.dimensions {
                meta.push(format!("{} × {}", mw, mh));
            }
            if let Some(fps) = md.fps {
                if fps > 0.0 {
                    meta.push(format!("{} fps", fps.round() as u32));
                }
            }
        }
        meta.push(t("Press Space or Esc to close").to_string());
        surface.draw_text(
            &meta.join("   •   "),
            Rect::new(qr.x + 18.0, fy, qr.w - 36.0, 34.0).to_d2d(),
            TextStyle::Caption,
            p.text_secondary,
            core,
        );
    }

    fn render_update_dialog(&self, surface: &WindowSurface, core: &GraphicsCore) {
        let Some(ref version) = self.update_dialog_version else {
            return;
        };
        let p = self.palette;
        let w = self.layout.width;
        let h = surface.height_dip();

        let scrim = windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F {
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a: 0.45,
        };
        surface.fill_rect(Rect::new(0.0, 0.0, w, h).to_d2d(), scrim);

        let ur = self.layout.update_dialog_rect;
        let cr = self.layout.update_dialog_close;
        let btn_later = self.layout.update_dialog_later;
        let btn_install = self.layout.update_dialog_install;

        // Card drop shadow + Fluent 2 rounded surface
        surface.fill_rounded_rect(
            Rect::new(ur.x + 2.0, ur.y + 8.0, ur.w, ur.h).to_d2d(),
            12.0,
            p.shadow,
        );
        surface.fill_rounded_rect(ur.to_d2d(), 12.0, p.popover_bg);
        surface.stroke_rounded_rect(ur.to_d2d(), 12.0, p.stroke_control, 1.0);

        // Close X button
        if self.hover == HitTarget::UpdateDialogLater && cr.w > 0.0 {
            surface.fill_rounded_rect(cr.to_d2d(), 5.0, p.hover_bg);
        }
        surface.draw_text(glyph::CLOSE, cr.to_d2d(), TextStyle::Glyph10, p.text_secondary, core);

        // Header icon badge + title + version pill
        let badge = Rect::new(ur.x + 24.0, ur.y + 24.0, 38.0, 38.0);
        surface.fill_rounded_rect(badge.to_d2d(), 9.0, p.accent_wash);
        surface.stroke_rounded_rect(badge.to_d2d(), 9.0, p.accent, 1.0);
        surface.draw_text(glyph::REFRESH, badge.to_d2d(), TextStyle::Glyph16, p.accent, core);

        let title = t("Rustplorer Update Ready");
        let title_x = ur.x + 74.0;
        let title_w = (ur.right() - 48.0 - title_x).max(120.0);
        surface.draw_text(
            title,
            Rect::new(title_x, ur.y + 22.0, title_w, 22.0).to_d2d(),
            TextStyle::SemiBold,
            p.text_primary,
            core,
        );

        let ver_label = format!("v{}", version);
        let vw = (core.measure_text_width(&ver_label, TextStyle::Caption) + 16.0).max(46.0);
        let vpill = Rect::new(title_x, ur.y + 46.0, vw, 19.0);
        surface.fill_rounded_rect(vpill.to_d2d(), 9.5, p.accent_wash);
        surface.draw_text(
            &ver_label,
            Rect::new(vpill.x + 8.0, vpill.y, vw - 16.0, vpill.h).to_d2d(),
            TextStyle::Caption,
            p.accent,
            core,
        );

        // Body message (wrapped cleanly)
        surface.draw_text(
            t("Open Rustplorer windows will close and restart to install this update."),
            Rect::new(ur.x + 26.0, ur.y + 88.0, ur.w - 52.0, 52.0).to_d2d(),
            TextStyle::BodyCenterWrap,
            p.text_secondary,
            core,
        );

        // Footer bar divider
        let fy = ur.bottom() - 56.0;
        surface.draw_line(ur.x + 1.0, fy, ur.right() - 1.0, fy, p.divider, 1.0);

        // Secondary button: Later / Sonra
        let later_hover = self.hover == HitTarget::UpdateDialogLater;
        surface.fill_rounded_rect(
            btn_later.to_d2d(),
            6.0,
            if later_hover { p.hover_bg } else { p.input_bg },
        );
        surface.stroke_rounded_rect(btn_later.to_d2d(), 6.0, p.stroke_control, 1.0);
        let later_lbl = t("Later");
        let lw = core.measure_text_width(later_lbl, TextStyle::SemiBold);
        surface.draw_text(
            later_lbl,
            Rect::new(
                btn_later.x + ((btn_later.w - lw) * 0.5).max(4.0),
                btn_later.y,
                btn_later.w,
                btn_later.h,
            )
            .to_d2d(),
            TextStyle::SemiBold,
            p.text_primary,
            core,
        );

        // Primary accent button: Update now / Şimdi Güncelle
        let install_hover = self.hover == HitTarget::UpdateDialogInstall;
        let btn_col = if install_hover {
            windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F {
                r: (p.accent.r * 1.12).min(1.0),
                g: (p.accent.g * 1.12).min(1.0),
                b: (p.accent.b * 1.12).min(1.0),
                a: 1.0,
            }
        } else {
            p.accent
        };
        surface.fill_rounded_rect(btn_install.to_d2d(), 6.0, btn_col);
        let inst_lbl = t("Update now");
        let iw = core.measure_text_width(inst_lbl, TextStyle::SemiBold);
        let white = windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: 1.0,
        };
        surface.draw_text(
            inst_lbl,
            Rect::new(
                btn_install.x + ((btn_install.w - iw) * 0.5).max(4.0),
                btn_install.y,
                btn_install.w,
                btn_install.h,
            )
            .to_d2d(),
            TextStyle::SemiBold,
            white,
            core,
        );
    }

    fn render_restore_dialog(&self, surface: &WindowSurface, core: &GraphicsCore) {
        let p = self.palette;
        let w = self.layout.width;
        let h = surface.height_dip();

        let scrim = windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F {
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a: 0.45,
        };
        surface.fill_rect(Rect::new(0.0, 0.0, w, h).to_d2d(), scrim);

        let ur = self.layout.restore_dialog_rect;
        let cr = self.layout.restore_dialog_close;
        let btn_cancel = self.layout.restore_dialog_cancel;
        let btn_confirm = self.layout.restore_dialog_confirm;

        let danger = windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F {
            r: 0.80,
            g: 0.22,
            b: 0.16,
            a: 1.0,
        };
        let danger_wash = windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F {
            r: 0.80,
            g: 0.22,
            b: 0.16,
            a: 0.16,
        };

        surface.fill_rounded_rect(
            Rect::new(ur.x + 2.0, ur.y + 8.0, ur.w, ur.h).to_d2d(),
            12.0,
            p.shadow,
        );
        surface.fill_rounded_rect(ur.to_d2d(), 12.0, p.popover_bg);
        surface.stroke_rounded_rect(ur.to_d2d(), 12.0, p.stroke_control, 1.0);

        if self.hover == HitTarget::RestoreDialogCancel && cr.w > 0.0 {
            surface.fill_rounded_rect(cr.to_d2d(), 5.0, p.hover_bg);
        }
        surface.draw_text(glyph::CLOSE, cr.to_d2d(), TextStyle::Glyph10, p.text_secondary, core);

        let badge = Rect::new(ur.x + 24.0, ur.y + 24.0, 38.0, 38.0);
        surface.fill_rounded_rect(badge.to_d2d(), 9.0, danger_wash);
        surface.stroke_rounded_rect(badge.to_d2d(), 9.0, danger, 1.0);
        surface.draw_text(glyph::CLOSE, badge.to_d2d(), TextStyle::Glyph14, danger, core);

        let title = t("Restore Windows Explorer");
        let title_x = ur.x + 74.0;
        let title_w = (ur.right() - 48.0 - title_x).max(120.0);
        surface.draw_text(
            title,
            Rect::new(title_x, ur.y + 30.0, title_w, 26.0).to_d2d(),
            TextStyle::SemiBold,
            p.text_primary,
            core,
        );

        surface.draw_text(
            t("Windows 11 File Explorer will be restored as the default file manager and Rustplorer will close."),
            Rect::new(ur.x + 26.0, ur.y + 82.0, ur.w - 52.0, 56.0).to_d2d(),
            TextStyle::BodyCenterWrap,
            p.text_secondary,
            core,
        );

        let fy = ur.bottom() - 56.0;
        surface.draw_line(ur.x + 1.0, fy, ur.right() - 1.0, fy, p.divider, 1.0);

        let cancel_hover = self.hover == HitTarget::RestoreDialogCancel;
        surface.fill_rounded_rect(
            btn_cancel.to_d2d(),
            6.0,
            if cancel_hover { p.hover_bg } else { p.input_bg },
        );
        surface.stroke_rounded_rect(btn_cancel.to_d2d(), 6.0, p.stroke_control, 1.0);
        let cancel_lbl = t("Cancel");
        let cw = core.measure_text_width(cancel_lbl, TextStyle::SemiBold);
        surface.draw_text(
            cancel_lbl,
            Rect::new(
                btn_cancel.x + ((btn_cancel.w - cw) * 0.5).max(4.0),
                btn_cancel.y,
                btn_cancel.w,
                btn_cancel.h,
            )
            .to_d2d(),
            TextStyle::SemiBold,
            p.text_primary,
            core,
        );

        let confirm_hover = self.hover == HitTarget::RestoreDialogConfirm;
        let btn_col = if confirm_hover {
            windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F {
                r: 0.88,
                g: 0.27,
                b: 0.20,
                a: 1.0,
            }
        } else {
            danger
        };
        surface.fill_rounded_rect(btn_confirm.to_d2d(), 6.0, btn_col);
        let conf_lbl = t("Restore");
        let rw = core.measure_text_width(conf_lbl, TextStyle::SemiBold);
        let white = windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: 1.0,
        };
        surface.draw_text(
            conf_lbl,
            Rect::new(
                btn_confirm.x + ((btn_confirm.w - rw) * 0.5).max(4.0),
                btn_confirm.y,
                btn_confirm.w,
                btn_confirm.h,
            )
            .to_d2d(),
            TextStyle::SemiBold,
            white,
            core,
        );
    }
}
