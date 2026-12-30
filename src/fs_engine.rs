use std::cmp::Ordering;
use std::collections::HashMap;
use std::ffi::c_void;
use std::fs;
use std::io;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};

use windows::core::{w, GUID, PCWSTR, PWSTR};
use crate::dwm::ExplorerSettings;
use crate::i18n::{t, t_folder_name};
use windows::Win32::Foundation::{FILETIME, GENERIC_READ, HANDLE, HWND, NO_ERROR, PROPERTYKEY, S_OK, SYSTEMTIME};
use windows::Win32::Graphics::Imaging::{CLSID_WICImagingFactory, IWICImagingFactory};
use windows::Win32::System::Com::StructuredStorage::PropVariantToUInt32;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::UI::Shell::PropertiesSystem::{
    IPropertyStore, SHGetPropertyStoreFromParsingName, GPS_DEFAULT, GPS_FASTPROPERTIESONLY,
};
use windows::Win32::NetworkManagement::NetManagement::{NetApiBufferFree, MAX_PREFERRED_LENGTH};
use windows::Win32::NetworkManagement::WNet::{
    WNetCloseEnum, WNetEnumResourceW, WNetOpenEnumW, NETRESOURCEW, RESOURCETYPE_DISK,
    RESOURCE_CONNECTED, WNET_OPEN_ENUM_USAGE,
};
use windows::Win32::Storage::FileSystem::{
    FileTimeToLocalFileTime, GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives,
    GetVolumeInformationW, NetShareEnum, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_READONLY,
    FILE_ATTRIBUTE_SYSTEM, SHARE_INFO_1, STYPE_DISKTREE,
};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegEnumValueW, RegOpenKeyExW, RegQueryValueExW, HKEY,
    HKEY_CLASSES_ROOT, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, REG_BINARY, REG_DWORD,
    REG_EXPAND_SZ, REG_SZ, REG_VALUE_TYPE,
};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::SystemServices::SFGAO_FOLDER;
use windows::Win32::System::Time::FileTimeToSystemTime;
use windows::Win32::System::WindowsProgramming::GetComputerNameW;
use windows::Win32::UI::Shell::Common::{ITEMIDLIST, STRRET};
use windows::Win32::UI::Shell::{
    BHID_EnumItems, FOLDERID_ComputerFolder, FOLDERID_Desktop, FOLDERID_Documents,
    FOLDERID_Downloads, FOLDERID_Music, FOLDERID_NetworkFolder, FOLDERID_Pictures,
    FOLDERID_RecycleBinFolder, FOLDERID_Videos, IEnumIDList, IEnumShellItems, IShellFolder, IShellItem,
    SHBindToParent, SHCreateItemFromParsingName, SHGetDesktopFolder, SHGetKnownFolderIDList,
    SHGetKnownFolderPath, ILCombine, ILGetSize, StrRetToBufW, KF_FLAG_DEFAULT,
    SHCONTF_FOLDERS, SHCONTF_NONFOLDERS, SHGDN_FORPARSING, SHGDN_NORMAL, SIGDN_FILESYSPATH,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Location {
    Home,
    Gallery,
    ThisPc,
    Network,
    NetworkHost(String),
    Directory(PathBuf),
    Tag(u32),
    ShellFolder {
        display_name: String,
        pidl_bytes: Vec<u8>,
        trail: Vec<(String, Vec<u8>)>,
    },
}

/// Extracts the bare hostname/IP when `raw` is a UNC server root like `\\HOST` or `\\HOST\`.
pub fn parse_unc_host(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if !trimmed.starts_with("\\\\") {
        return None;
    }
    let parts: Vec<&str> = trimmed[2..]
        .split('\\')
        .filter(|s| !s.is_empty())
        .collect();
    if parts.len() == 1 {
        Some(parts[0].to_string())
    } else {
        None
    }
}

/// Splits a UNC path (`\\HOST\Share\...`) into `(host, rest_segments)`.
fn split_unc_path(path: &Path) -> Option<(String, Vec<String>)> {
    let s = path.to_string_lossy();
    let trimmed = s.trim_end_matches('\\');
    if !trimmed.starts_with("\\\\") {
        return None;
    }
    let parts: Vec<&str> = trimmed[2..]
        .split('\\')
        .filter(|p| !p.is_empty())
        .collect();
    let host = parts.first()?.to_string();
    let rest = parts[1..].iter().map(|p| p.to_string()).collect();
    Some((host, rest))
}

impl Location {
    pub fn display_title(&self) -> String {
        match self {
            Location::Home => t("Home").to_string(),
            Location::Gallery => t("Gallery").to_string(),
            Location::ThisPc => t("This PC").to_string(),
            Location::Network => t("Network").to_string(),
            Location::NetworkHost(host) => host.clone(),
            Location::Tag(_) => t("Tags").to_string(),
            Location::ShellFolder { display_name, .. } => display_name.clone(),
            Location::Directory(p) => {
                if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                    if !name.is_empty() {
                        return t_folder_name(name);
                    }
                }
                let s = p.to_string_lossy().to_string();
                if s.len() == 3 && s.ends_with('\\') {
                    let wide: Vec<u16> = s.encode_utf16().chain(Some(0)).collect();
                    let dtype = unsafe { GetDriveTypeW(PCWSTR(wide.as_ptr())) };
                    let kind = match dtype {
                        2 => t("Removable Disk"),
                        4 => t("Network Drive"),
                        5 => t("CD Drive"),
                        _ => t("Local Disk"),
                    };
                    format!("{} ({})", kind, &s[..2])
                } else {
                    s
                }
            }
        }
    }

    pub fn as_dir(&self) -> Option<&Path> {
        match self {
            Location::Directory(p) => Some(p.as_path()),
            _ => None,
        }
    }

    pub fn parent(&self) -> Option<Location> {
        match self {
            Location::Home => None,
            Location::Gallery | Location::ThisPc | Location::Network | Location::Tag(_) => {
                Some(Location::Home)
            }
            Location::NetworkHost(_) => Some(Location::Network),
            Location::ShellFolder { trail, .. } => {
                if trail.len() <= 1 {
                    Some(Location::ThisPc)
                } else {
                    let parent_trail = trail[..trail.len() - 1].to_vec();
                    let (name, pidl_bytes) = parent_trail.last().cloned().unwrap();
                    Some(Location::ShellFolder {
                        display_name: name,
                        pidl_bytes,
                        trail: parent_trail,
                    })
                }
            }
            Location::Directory(p) => {
                if let Some((host, rest)) = split_unc_path(p) {
                    if rest.len() <= 1 {
                        return Some(Location::NetworkHost(host));
                    }
                    let mut parent = format!("\\\\{}", host);
                    for seg in &rest[..rest.len() - 1] {
                        parent.push('\\');
                        parent.push_str(seg);
                    }
                    return Some(Location::Directory(PathBuf::from(parent)));
                }
                match p.parent() {
                    Some(parent) => Some(Location::Directory(parent.to_path_buf())),
                    None => Some(Location::ThisPc),
                }
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortColumn {
    Name,
    DateModified,
    DateCreated,
    FileType,
    Size,
    Extension,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortOrder {
    Ascending,
    Descending,
}

impl SortOrder {
    pub fn toggle(self) -> Self {
        match self {
            SortOrder::Ascending => SortOrder::Descending,
            SortOrder::Descending => SortOrder::Ascending,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewMode {
    ExtraLargeIcons,
    LargeIcons,
    MediumIcons,
    SmallIcons,
    List,
    Details,
    Tiles,
    Content,
}

impl ViewMode {
    pub fn as_key(self) -> &'static str {
        match self {
            ViewMode::ExtraLargeIcons => "xl",
            ViewMode::LargeIcons => "lg",
            ViewMode::MediumIcons => "md",
            ViewMode::SmallIcons => "sm",
            ViewMode::List => "list",
            ViewMode::Details => "details",
            ViewMode::Tiles => "tiles",
            ViewMode::Content => "content",
        }
    }

    pub fn from_key(s: &str) -> Option<Self> {
        match s {
            "xl" => Some(ViewMode::ExtraLargeIcons),
            "lg" => Some(ViewMode::LargeIcons),
            "md" => Some(ViewMode::MediumIcons),
            "sm" => Some(ViewMode::SmallIcons),
            "list" => Some(ViewMode::List),
            "details" => Some(ViewMode::Details),
            "tiles" => Some(ViewMode::Tiles),
            "content" => Some(ViewMode::Content),
            _ => None,
        }
    }
}

pub fn location_view_key(loc: &Location) -> Option<String> {
    match loc {
        Location::Directory(p) => {
            let s = p.to_string_lossy();
            // Do NOT call .trim() so Unicode non-breaking spaces (U+00A0 / Alt+255) remain intact.
            let norm = if s.len() <= 3 && s.as_bytes().get(1) == Some(&b':') {
                s.to_lowercase()
            } else {
                s.trim_end_matches('\\').to_lowercase()
            };
            Some(norm)
        }
        Location::ThisPc => Some("__this_pc__".to_string()),
        Location::Gallery => Some("__gallery__".to_string()),
        Location::Tag(id) => Some(format!("__tag_{}__", id)),
        Location::NetworkHost(h) => Some(format!("__host_{}__", h.to_lowercase())),
        Location::ShellFolder { display_name, .. } => {
            Some(format!("__shell_{}__", display_name.to_lowercase()))
        }
        _ => None,
    }
}

fn folder_views_file_path() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")?;
    Some(PathBuf::from(base).join("Rustplorer").join("folder_views.txt"))
}

pub fn load_folder_views() -> HashMap<String, ViewMode> {
    let mut map = HashMap::new();
    let Some(path) = folder_views_file_path() else {
        return map;
    };
    let Ok(text) = fs::read_to_string(&path) else {
        return map;
    };
    for line in text.lines() {
        let cleaned = line.trim_matches(|c| c == '\r' || c == '\n').trim_start_matches('\u{FEFF}');
        if let Some((mode_key, loc_key)) = cleaned.split_once('|') {
            if !loc_key.is_empty() {
                if let Some(mode) = ViewMode::from_key(mode_key) {
                    map.insert(loc_key.to_string(), mode);
                }
            }
        }
    }
    map
}

pub fn save_folder_views(views: &HashMap<String, ViewMode>) {
    let Some(path) = folder_views_file_path() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let mut lines: Vec<String> = views
        .iter()
        .map(|(k, v)| format!("{}|{}", v.as_key(), k))
        .collect();
    lines.sort();
    let _ = fs::write(&path, lines.join("\n"));
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilterMode {
    All,
    FoldersOnly,
    Documents,
    Images,
    Code,
    LargeFiles,
}

#[derive(Debug, Clone)]
pub struct FileEntry {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
    pub size: u64,
    pub modified_ft: u64,
    pub modified_str: String,
    pub created_ft: u64,
    pub created_str: String,
    pub extension: String,
    pub type_name: String,
    pub size_str: String,
    pub icon_key: String,
    pub rel_folder: String,
    pub shell_pidl: Option<Vec<u8>>,
    pub is_hidden: bool,
    pub is_readonly: bool,
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct DriveInfo {
    pub letter: char,
    pub root: PathBuf,
    pub label: String,
    pub display_name: String,
    pub total_bytes: u64,
    pub free_bytes: u64,
    pub used_ratio: f32,
    pub drive_type: u32,
    pub file_system: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetworkCategory {
    Computer,
    MediaDevice,
    NetworkInfrastructure,
    NetworkLocation,
}

#[derive(Debug, Clone)]
pub struct NetworkItem {
    pub name: String,
    pub parsing_path: String,
    pub description: String,
    pub category: NetworkCategory,
    pub icon_key: String,
}

#[derive(Debug, Clone, Default)]
pub struct NetworkSnapshot {
    pub items: Vec<NetworkItem>,
    pub has_computers: bool,
}

#[derive(Debug, Clone)]
pub struct PortableDevice {
    pub name: String,
    pub parsing_path: String,
    pub pidl_bytes: Vec<u8>,
    pub description: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchKind {
    All,
    Folders,
    Files,
    Documents,
    Images,
    Videos,
    Music,
    System,
}

impl SearchKind {
    pub fn next(self) -> Self {
        match self {
            SearchKind::All => SearchKind::Folders,
            SearchKind::Folders => SearchKind::Files,
            SearchKind::Files => SearchKind::Documents,
            SearchKind::Documents => SearchKind::Images,
            SearchKind::Images => SearchKind::Videos,
            SearchKind::Videos => SearchKind::Music,
            SearchKind::Music => SearchKind::System,
            SearchKind::System => SearchKind::All,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            SearchKind::All => t("All"),
            SearchKind::Folders => t("Folders"),
            SearchKind::Files => t("Files"),
            SearchKind::Documents => t("Documents"),
            SearchKind::Images => t("Images"),
            SearchKind::Videos => t("Videos"),
            SearchKind::Music => t("Music"),
            SearchKind::System => t("System"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchSize {
    Any,
    Gt1Mb,
    Gt10Mb,
    Gt100Mb,
}

impl SearchSize {
    pub fn next(self) -> Self {
        match self {
            SearchSize::Any => SearchSize::Gt1Mb,
            SearchSize::Gt1Mb => SearchSize::Gt10Mb,
            SearchSize::Gt10Mb => SearchSize::Gt100Mb,
            SearchSize::Gt100Mb => SearchSize::Any,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            SearchSize::Any => t("Any"),
            SearchSize::Gt1Mb => ">1 MB",
            SearchSize::Gt10Mb => ">10 MB",
            SearchSize::Gt100Mb => ">100 MB",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchDate {
    Any,
    Today,
    ThisWeek,
    ThisMonth,
}

impl SearchDate {
    pub fn next(self) -> Self {
        match self {
            SearchDate::Any => SearchDate::Today,
            SearchDate::Today => SearchDate::ThisWeek,
            SearchDate::ThisWeek => SearchDate::ThisMonth,
            SearchDate::ThisMonth => SearchDate::Any,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            SearchDate::Any => t("Any"),
            SearchDate::Today => t("Today"),
            SearchDate::ThisWeek => t("This week"),
            SearchDate::ThisMonth => t("This month"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SearchOptions {
    pub include_subfolders: bool,
    pub include_system: bool,
    pub kind: SearchKind,
    pub min_size: SearchSize,
    pub date: SearchDate,
}

impl Default for SearchOptions {
    fn default() -> Self {
        Self {
            include_subfolders: true,
            include_system: false,
            kind: SearchKind::All,
            min_size: SearchSize::Any,
            date: SearchDate::Any,
        }
    }
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct QuickAccessItem {
    pub name: String,
    pub path: PathBuf,
    pub glyph: &'static str,
    pub pinned: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NewTemplateKind {
    Folder,
    Shortcut,
    Bytes {
        default_stem: String,
        ext: String,
        content: Vec<u8>,
    },
    CopyFile {
        default_stem: String,
        ext: String,
        template_path: PathBuf,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewTemplate {
    pub label: String,
    pub icon_key: String,
    pub kind: NewTemplateKind,
}

fn fmt_trimmed(val: f64, decimals: usize) -> String {
    let s = format!("{:.*}", decimals, val);
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        s
    }
}

pub fn format_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    const TB: f64 = GB * 1024.0;

    let b = bytes as f64;
    if bytes == 0 {
        "0 KB".to_string()
    } else if b < KB {
        "1 KB".to_string()
    } else if b < MB {
        format!("{:.0} KB", (b / KB).ceil())
    } else if b < GB {
        format!("{} MB", fmt_trimmed(b / MB, 1))
    } else if b < TB {
        format!("{} GB", fmt_trimmed(b / GB, 1))
    } else {
        format!("{} TB", fmt_trimmed(b / TB, 2))
    }
}

pub fn format_size_exact(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    const TB: f64 = GB * 1024.0;

    let b = bytes as f64;
    if bytes < 1024 {
        format!("{} B", bytes)
    } else if b < MB {
        format!("{} KB", fmt_trimmed(b / KB, 1))
    } else if b < GB {
        format!("{} MB", fmt_trimmed(b / MB, 1))
    } else if b < TB {
        format!("{} GB", fmt_trimmed(b / GB, 1))
    } else {
        format!("{} TB", fmt_trimmed(b / TB, 2))
    }
}

pub fn format_filetime(ft_u64: u64) -> String {
    if ft_u64 == 0 {
        return String::new();
    }
    let ft = FILETIME {
        dwLowDateTime: ft_u64 as u32,
        dwHighDateTime: (ft_u64 >> 32) as u32,
    };
    let mut local_ft = FILETIME::default();
    let mut st = SYSTEMTIME::default();
    unsafe {
        if FileTimeToLocalFileTime(&ft, &mut local_ft).is_ok()
            && FileTimeToSystemTime(&local_ft, &mut st).is_ok()
        {
            return format!(
                "{:04}-{:02}-{:02} {:02}:{:02}",
                st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute
            );
        }
    }
    String::new()
}

pub fn describe_file_type(name: &str, is_dir: bool) -> (String, String, String) {
    if is_dir {
        return (t("File folder").to_string(), "__DIR__".to_string(), String::new());
    }
    let ext = Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();

    let label = match ext.as_str() {
        "" => t("File").to_string(),
        "txt" | "log" => t("Text Document").to_string(),
        "md" => t("Markdown File").to_string(),
        "rtf" => t("Rich Text Document").to_string(),
        "pdf" => t("PDF Document").to_string(),
        "doc" | "docx" => t("Word Document").to_string(),
        "xls" | "xlsx" | "csv" => t("Spreadsheet").to_string(),
        "ppt" | "pptx" => t("Presentation").to_string(),
        "png" => t("PNG File").to_string(),
        "jpg" | "jpeg" => t("JPEG File").to_string(),
        "bmp" => t("Bitmap Image").to_string(),
        "gif" => t("GIF File").to_string(),
        "webp" => t("WebP Image").to_string(),
        "svg" => t("SVG Vector").to_string(),
        "ico" => t("Icon File").to_string(),
        "mp4" | "mkv" | "avi" | "mov" | "webm" => format!("{} Video", ext.to_ascii_uppercase()),
        "mp3" | "wav" | "flac" | "ogg" | "m4a" => format!("{} Audio", ext.to_ascii_uppercase()),
        "zip" | "rar" | "7z" | "tar" | "gz" => format!("{} Archive", ext.to_ascii_uppercase()),
        "exe" => t("Application").to_string(),
        "dll" => t("Application extension").to_string(),
        "msi" => t("Installer Package").to_string(),
        "lnk" => t("Shortcut").to_string(),
        "rs" => "Rust Source".to_string(),
        "toml" => "TOML File".to_string(),
        "json" => "JSON File".to_string(),
        "yaml" | "yml" => "YAML File".to_string(),
        "py" => "Python Source".to_string(),
        "js" | "ts" | "jsx" | "tsx" => format!("{} Source", ext.to_ascii_uppercase()),
        "html" | "htm" => "HTML Document".to_string(),
        "css" => "Stylesheet".to_string(),
        "c" | "cpp" | "h" | "hpp" => format!("{} Source", ext.to_ascii_uppercase()),
        "ps1" | "bat" | "cmd" => t("Script File").to_string(),
        other => format!("{} File", other.to_ascii_uppercase()),
    };

    let key = match ext.as_str() {
        "exe" | "lnk" | "ico" | "scr" | "url" => format!("__PATH__:{}", name),
        "" => "__FILE__".to_string(),
        other => format!(".{}", other),
    };
    (label, key, ext)
}

fn matches_filter(entry: &FileEntry, filter: FilterMode) -> bool {
    match filter {
        FilterMode::All => true,
        FilterMode::FoldersOnly => entry.is_dir,
        FilterMode::Documents => {
            !entry.is_dir
                && matches!(
                    entry.extension.as_str(),
                    "txt" | "md" | "pdf" | "doc" | "docx" | "rtf" | "xls" | "xlsx" | "csv" | "ppt" | "pptx" | "odt"
                )
        }
        FilterMode::Images => {
            !entry.is_dir
                && matches!(
                    entry.extension.as_str(),
                    "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp" | "svg" | "ico" | "tiff" | "heic"
                )
        }
        FilterMode::Code => {
            !entry.is_dir
                && matches!(
                    entry.extension.as_str(),
                    "rs" | "toml" | "json" | "yaml" | "yml" | "py" | "js" | "ts" | "jsx" | "tsx" | "html" | "css" | "c" | "cpp" | "h" | "hpp" | "go" | "java" | "cs" | "ps1" | "sh" | "sql" | "xml" | "md"
                )
        }
        FilterMode::LargeFiles => !entry.is_dir && entry.size >= 10 * 1024 * 1024,
    }
}

pub fn format_display_name(raw_name: &str, is_dir: bool, hide_file_ext: bool) -> String {
    if is_dir {
        return raw_name.to_string();
    }
    if let Some(stem) = raw_name.strip_suffix(".lnk").or_else(|| raw_name.strip_suffix(".LNK")) {
        if !stem.is_empty() {
            return stem.to_string();
        }
    }
    if hide_file_ext {
        if let Some(dot) = raw_name.rfind('.') {
            if dot > 0 {
                return raw_name[..dot].to_string();
            }
        }
    }
    raw_name.to_string()
}

fn matches_search_kind(entry: &FileEntry, kind: SearchKind) -> bool {
    match kind {
        SearchKind::All => true,
        SearchKind::Folders => entry.is_dir,
        SearchKind::Files => !entry.is_dir,
        SearchKind::Documents => {
            !entry.is_dir
                && matches!(
                    entry.extension.as_str(),
                    "txt" | "md" | "pdf" | "doc" | "docx" | "rtf" | "xls" | "xlsx" | "csv" | "ppt" | "pptx" | "odt"
                )
        }
        SearchKind::Images => {
            !entry.is_dir
                && matches!(
                    entry.extension.as_str(),
                    "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp" | "svg" | "ico" | "tiff" | "tif" | "heic"
                )
        }
        SearchKind::Videos => {
            !entry.is_dir
                && matches!(
                    entry.extension.as_str(),
                    "mp4" | "mkv" | "avi" | "mov" | "webm" | "wmv" | "m4v" | "mpg" | "mpeg" | "flv" | "ts"
                )
        }
        SearchKind::Music => {
            !entry.is_dir
                && matches!(
                    entry.extension.as_str(),
                    "mp3" | "wav" | "flac" | "ogg" | "m4a" | "aac" | "wma"
                )
        }
        SearchKind::System => {
            !entry.is_dir
                && (entry.is_hidden
                    || matches!(
                        entry.extension.as_str(),
                        "sys" | "dll" | "ini" | "drv" | "cpl" | "efi" | "inf" | "cat" | "ocx" | "bak"
                    ))
        }
    }
}

fn matches_search_size(entry: &FileEntry, sz: SearchSize) -> bool {
    match sz {
        SearchSize::Any => true,
        SearchSize::Gt1Mb => !entry.is_dir && entry.size >= 1024 * 1024,
        SearchSize::Gt10Mb => !entry.is_dir && entry.size >= 10 * 1024 * 1024,
        SearchSize::Gt100Mb => !entry.is_dir && entry.size >= 100 * 1024 * 1024,
    }
}

fn matches_search_date(entry: &FileEntry, d: SearchDate) -> bool {
    let bucket = date_group_bucket(entry.modified_ft).0;
    match d {
        SearchDate::Any => true,
        SearchDate::Today => bucket == 0,
        SearchDate::ThisWeek => bucket <= 2,
        SearchDate::ThisMonth => bucket <= 4,
    }
}

struct ParsedQuery {
    text_terms: Vec<String>,
    ext_filter: Option<String>,
    inline_kind: Option<SearchKind>,
}

/// Turkish-safe, Unicode case-folding helper for flexible case-insensitive search and sorting.
pub fn fold_search_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            'İ' | 'I' | 'ı' | 'i' => out.push('i'),
            _ => {
                for lc in c.to_lowercase() {
                    out.push(lc);
                }
            }
        }
    }
    out
}

#[derive(Clone, Debug, Default)]
pub struct MediaDetails {
    pub dimensions: Option<(u32, u32)>,
    pub fps: Option<f64>,
}

const PKEY_IMAGE_HORIZONTAL_SIZE: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0x6444048f_4c8b_11d1_8b70_080036b11a03),
    pid: 3,
};
const PKEY_IMAGE_VERTICAL_SIZE: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0x6444048f_4c8b_11d1_8b70_080036b11a03),
    pid: 4,
};
const PKEY_VIDEO_FRAME_WIDTH: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0x64440491_4c8b_11d1_8b70_080036b11a03),
    pid: 3,
};
const PKEY_VIDEO_FRAME_HEIGHT: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0x64440491_4c8b_11d1_8b70_080036b11a03),
    pid: 4,
};
const PKEY_VIDEO_FRAME_RATE: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0x64440491_4c8b_11d1_8b70_080036b11a03),
    pid: 6,
};

pub fn is_video_file_ext(ext: &str) -> bool {
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "mp4" | "mkv" | "mov" | "avi" | "wmv" | "webm" | "m4v" | "flv" | "3gp"
    )
}

pub fn is_image_file_ext(ext: &str) -> bool {
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "png" | "jpg" | "jpeg" | "bmp" | "gif" | "webp" | "tif" | "tiff" | "heic" | "ico" | "avif"
    )
}

fn read_prop_u32(store: &IPropertyStore, key: &PROPERTYKEY) -> Option<u32> {
    unsafe {
        let pv = store.GetValue(key).ok()?;
        let val = PropVariantToUInt32(&pv).ok()?;
        if val > 0 {
            Some(val)
        } else {
            None
        }
    }
}

fn read_image_dims_wic(path: &Path) -> Option<(u32, u32)> {
    let wide: Vec<u16> = path.to_string_lossy().encode_utf16().chain(Some(0)).collect();
    unsafe {
        let wic: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let decoder = wic
            .CreateDecoderFromFilename(
                PCWSTR(wide.as_ptr()),
                None,
                GENERIC_READ,
                windows::Win32::Graphics::Imaging::WICDecodeMetadataCacheOnDemand,
            )
            .ok()?;
        let frame = decoder.GetFrame(0).ok()?;
        let (mut w, mut h) = (0u32, 0u32);
        frame.GetSize(&mut w, &mut h).ok()?;
        if w > 0 && h > 0 {
            Some((w, h))
        } else {
            None
        }
    }
}

/// Reads native Windows Shell media properties (image dimensions, video resolution & FPS).
pub fn query_media_details(path: &Path, ext: &str) -> MediaDetails {
    let is_img = is_image_file_ext(ext);
    let is_vid = is_video_file_ext(ext);
    if !is_img && !is_vid {
        return MediaDetails::default();
    }

    let mut out = MediaDetails::default();
    let wide: Vec<u16> = path.to_string_lossy().encode_utf16().chain(Some(0)).collect();
    for flags in [GPS_FASTPROPERTIESONLY, GPS_DEFAULT] {
        let store_opt: Option<IPropertyStore> = unsafe {
            SHGetPropertyStoreFromParsingName(PCWSTR(wide.as_ptr()), None, flags).ok()
        };
        if let Some(store) = store_opt {
            if is_img && out.dimensions.is_none() {
                if let (Some(w), Some(h)) = (
                    read_prop_u32(&store, &PKEY_IMAGE_HORIZONTAL_SIZE),
                    read_prop_u32(&store, &PKEY_IMAGE_VERTICAL_SIZE),
                ) {
                    out.dimensions = Some((w, h));
                }
            }
            if is_vid {
                if out.dimensions.is_none() {
                    if let (Some(w), Some(h)) = (
                        read_prop_u32(&store, &PKEY_VIDEO_FRAME_WIDTH),
                        read_prop_u32(&store, &PKEY_VIDEO_FRAME_HEIGHT),
                    ) {
                        out.dimensions = Some((w, h));
                    }
                }
                if out.fps.is_none() {
                    if let Some(rate_milli) = read_prop_u32(&store, &PKEY_VIDEO_FRAME_RATE) {
                        out.fps = Some(rate_milli as f64 / 1000.0);
                    }
                }
            }
        }
        let done = if is_img {
            out.dimensions.is_some()
        } else {
            out.dimensions.is_some() && out.fps.is_some()
        };
        if done {
            break;
        }
    }

    if is_img && out.dimensions.is_none() {
        out.dimensions = read_image_dims_wic(path);
    }

    out
}

/// Lists immediate subdirectories of `dir` for the expandable sidebar tree.
pub fn list_subdirectories(
    dir: &Path,
    show_hidden: bool,
    show_super_hidden: bool,
) -> Vec<(String, PathBuf)> {
    let mut dirs = Vec::new();
    let Ok(read_dir) = fs::read_dir(dir) else {
        return dirs;
    };
    for item in read_dir.flatten() {
        let Ok(meta) = item.metadata() else {
            continue;
        };
        if !meta.is_dir() {
            continue;
        }
        let attrs = meta.file_attributes();
        let is_hidden = (attrs & FILE_ATTRIBUTE_HIDDEN.0) != 0;
        let is_system = (attrs & FILE_ATTRIBUTE_SYSTEM.0) != 0;
        if is_hidden && is_system && !show_super_hidden {
            continue;
        }
        if is_hidden && !show_hidden {
            continue;
        }
        let name = item.file_name().to_string_lossy().to_string();
        if !name.is_empty() {
            dirs.push((name, item.path()));
        }
    }
    dirs.sort_by(|a, b| natural_cmp(&a.0, &b.0));
    dirs
}

fn parse_search_query(raw: &str) -> ParsedQuery {
    let mut text_terms = Vec::new();
    let mut ext_filter = None;
    let mut inline_kind = None;

    for tok in raw.split_whitespace() {
        let low = fold_search_text(tok);
        if let Some(rest) = low.strip_prefix("kind:").or_else(|| low.strip_prefix("tür:")).or_else(|| low.strip_prefix("tur:")) {
            inline_kind = match rest {
                "folder" | "folders" | "klasör" | "klasor" => Some(SearchKind::Folders),
                "doc" | "docs" | "document" | "documents" | "belge" | "belgeler" => Some(SearchKind::Documents),
                "pic" | "picture" | "pictures" | "image" | "images" | "resim" | "fotoğraf" | "foto" => Some(SearchKind::Images),
                "video" | "videos" | "videolar" => Some(SearchKind::Videos),
                "music" | "audio" | "müzik" | "muzik" | "ses" => Some(SearchKind::Music),
                _ => inline_kind,
            };
        } else if let Some(rest) = low.strip_prefix("ext:") {
            ext_filter = Some(rest.trim_start_matches('.').to_string());
        } else if let Some(rest) = low.strip_prefix("*.") {
            if !rest.is_empty() {
                ext_filter = Some(rest.to_string());
            }
        } else {
            text_terms.push(low);
        }
    }

    ParsedQuery {
        text_terms,
        ext_filter,
        inline_kind,
    }
}

#[allow(clippy::too_many_arguments)]
fn scan_dir_entries(
    root_dir: &Path,
    dir: &Path,
    settings: ExplorerSettings,
    is_searching: bool,
    parsed: &ParsedQuery,
    search_opts: &SearchOptions,
    filter: FilterMode,
    depth: u32,
    max_depth: u32,
    max_items: usize,
    deadline: std::time::Instant,
    out: &mut Vec<FileEntry>,
) {
    if depth > max_depth || out.len() >= max_items || std::time::Instant::now() > deadline {
        return;
    }
    let Ok(read_dir) = fs::read_dir(dir) else {
        return;
    };

    let effective_kind = parsed.inline_kind.unwrap_or(search_opts.kind);
    let allow_system = settings.show_super_hidden || (is_searching && search_opts.include_system) || effective_kind == SearchKind::System;
    let allow_hidden = settings.show_hidden || allow_system;

    let rel_folder_str = if is_searching {
        dir.to_string_lossy().to_string()
    } else {
        String::new()
    };

    for item in read_dir.flatten() {
        if out.len() >= max_items || std::time::Instant::now() > deadline {
            break;
        }
        let path = item.path();
        let Ok(meta) = item.metadata() else {
            continue;
        };
        let attrs = meta.file_attributes();
        let is_hidden = (attrs & FILE_ATTRIBUTE_HIDDEN.0) != 0;
        let is_system = (attrs & FILE_ATTRIBUTE_SYSTEM.0) != 0;
        if is_hidden && is_system && !allow_system {
            continue;
        }
        if is_hidden && !allow_hidden {
            continue;
        }
        let is_readonly = (attrs & FILE_ATTRIBUTE_READONLY.0) != 0;
        let is_dir = meta.is_dir();

        let raw_name = item.file_name().to_string_lossy().to_string();
        let raw_lower = fold_search_text(&raw_name);
        let (type_name, raw_icon_key, extension) = describe_file_type(&raw_name, is_dir);

        let name_ok = parsed.text_terms.iter().all(|term| raw_lower.contains(term));
        let ext_ok = parsed
            .ext_filter
            .as_ref()
            .map(|e| !is_dir && extension == *e)
            .unwrap_or(true);

        if !is_searching || (name_ok && ext_ok) {
            let display_name = format_display_name(&raw_name, is_dir, settings.hide_file_ext);
            let size = if is_dir { 0 } else { meta.file_size() };
            let modified_ft = meta.last_write_time();
            let modified_str = format_filetime(modified_ft);
            let created_ft = meta.creation_time();
            let created_str = format_filetime(created_ft);
            let icon_key = if raw_icon_key.starts_with("__PATH__:") {
                format!("__PATH__:{}", path.to_string_lossy())
            } else if is_dir && (attrs & (FILE_ATTRIBUTE_READONLY.0 | FILE_ATTRIBUTE_SYSTEM.0)) != 0 {
                format!("__PATH__:{}", path.to_string_lossy())
            } else {
                raw_icon_key
            };
            let size_str = if is_dir {
                String::new()
            } else {
                format_size(size)
            };

            let entry = FileEntry {
                name: display_name,
                path: path.clone(),
                is_dir,
                size,
                modified_ft,
                modified_str,
                created_ft,
                created_str,
                extension,
                type_name,
                size_str,
                icon_key,
                rel_folder: rel_folder_str.clone(),
                shell_pidl: None,
                is_hidden: is_hidden || is_system,
                is_readonly,
            };

            if matches_filter(&entry, filter)
                && (!is_searching
                    || (matches_search_kind(&entry, effective_kind)
                        && matches_search_size(&entry, search_opts.min_size)
                        && matches_search_date(&entry, search_opts.date)))
            {
                out.push(entry);
            }
        }

        if is_searching && is_dir && search_opts.include_subfolders && depth < max_depth {
            scan_dir_entries(
                root_dir,
                &path,
                settings,
                true,
                parsed,
                search_opts,
                filter,
                depth + 1,
                max_depth,
                max_items,
                deadline,
                out,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn list_directory_with_budget(
    dir: &Path,
    settings: ExplorerSettings,
    search_query: &str,
    search_opts: &SearchOptions,
    filter: FilterMode,
    sort_col: SortColumn,
    sort_order: SortOrder,
    search_max_depth: u32,
    max_items: usize,
    budget_ms: u64,
) -> Vec<FileEntry> {
    let mut entries = Vec::new();
    let trimmed = search_query.trim();
    let is_searching = !trimmed.is_empty()
        || search_opts.kind != SearchKind::All
        || search_opts.min_size != SearchSize::Any
        || search_opts.date != SearchDate::Any
        || search_opts.include_system;
    let parsed = parse_search_query(trimmed);
    let max_depth = if is_searching && search_opts.include_subfolders {
        search_max_depth
    } else {
        0
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(budget_ms);

    scan_dir_entries(
        dir,
        dir,
        settings,
        is_searching,
        &parsed,
        search_opts,
        filter,
        0,
        max_depth,
        max_items,
        deadline,
        &mut entries,
    );

    sort_entries(&mut entries, sort_col, sort_order);
    entries
}

#[allow(clippy::too_many_arguments)]
pub fn list_directory(
    dir: &Path,
    settings: ExplorerSettings,
    search_query: &str,
    search_opts: &SearchOptions,
    filter: FilterMode,
    sort_col: SortColumn,
    sort_order: SortOrder,
) -> Vec<FileEntry> {
    list_directory_with_budget(
        dir,
        settings,
        search_query,
        search_opts,
        filter,
        sort_col,
        sort_order,
        6,
        1000,
        260,
    )
}

pub fn is_downloads_dir(path: &Path) -> bool {
    let Some(dl) = known_folder(&FOLDERID_Downloads) else {
        return false;
    };
    let a = path.to_string_lossy().trim_end_matches('\\').to_ascii_lowercase();
    let b = dl.to_string_lossy().trim_end_matches('\\').to_ascii_lowercase();
    !a.is_empty() && a == b
}

fn julian_day(year: i32, month: i32, day: i32) -> i64 {
    let a = (14 - month) / 12;
    let y = year + 4800 - a;
    let m = month + 12 * a - 3;
    (day + (153 * m + 2) / 5 + 365 * y + y / 4 - y / 100 + y / 400 - 32045) as i64
}

/// Classifies a FILETIME into Windows 11 Explorer's date group headers ("Today", "Yesterday", ...).
pub fn date_group_bucket(modified_ft: u64) -> (u8, &'static str) {
    if modified_ft == 0 {
        return (6, "A long time ago");
    }
    let ft = FILETIME {
        dwLowDateTime: modified_ft as u32,
        dwHighDateTime: (modified_ft >> 32) as u32,
    };
    let mut local_ft = FILETIME::default();
    let mut st = SYSTEMTIME::default();
    let now = unsafe { GetLocalTime() };
    unsafe {
        if FileTimeToLocalFileTime(&ft, &mut local_ft).is_err()
            || FileTimeToSystemTime(&local_ft, &mut st).is_err()
        {
            return (6, "A long time ago");
        }
    }

    let now_jd = julian_day(now.wYear as i32, now.wMonth as i32, now.wDay as i32);
    let file_jd = julian_day(st.wYear as i32, st.wMonth as i32, st.wDay as i32);
    let diff = now_jd - file_jd;
    let now_dow = now.wDayOfWeek as i64; // 0 = Sun, 1 = Mon...
    let days_since_mon = (now_dow + 6) % 7;

    if diff <= 0 {
        (0, t("Today"))
    } else if diff == 1 {
        (1, t("Yesterday"))
    } else if diff <= days_since_mon {
        (2, t("Earlier this week"))
    } else if diff <= days_since_mon + 7 {
        (3, t("Last week"))
    } else if st.wYear == now.wYear && st.wMonth == now.wMonth {
        (4, t("Earlier this month"))
    } else if st.wYear == now.wYear {
        (5, t("Earlier this year"))
    } else {
        (6, t("A long time ago"))
    }
}

/// Sorts entries by Windows 11 Explorer date group buckets first, then by the active sort column.
pub fn sort_entries_grouped(entries: &mut [FileEntry], sort_col: SortColumn, sort_order: SortOrder) {
    entries.sort_by(|a, b| {
        let ga = date_group_bucket(a.modified_ft).0;
        let gb = date_group_bucket(b.modified_ft).0;
        let g_ord = ga.cmp(&gb);
        if g_ord != Ordering::Equal {
            return g_ord;
        }
        let ord = match sort_col {
            SortColumn::Name => natural_cmp(&a.name, &b.name),
            SortColumn::DateModified => a.modified_ft.cmp(&b.modified_ft),
            SortColumn::DateCreated => a.created_ft.cmp(&b.created_ft),
            SortColumn::FileType => a
                .type_name
                .to_ascii_lowercase()
                .cmp(&b.type_name.to_ascii_lowercase())
                .then_with(|| natural_cmp(&a.name, &b.name)),
            SortColumn::Size => a
                .size
                .cmp(&b.size)
                .then_with(|| natural_cmp(&a.name, &b.name)),
            SortColumn::Extension => a
                .extension
                .cmp(&b.extension)
                .then_with(|| natural_cmp(&a.name, &b.name)),
        };
        match sort_order {
            SortOrder::Ascending => ord,
            SortOrder::Descending => ord.reverse(),
        }
    });
}

pub fn sort_entries(entries: &mut [FileEntry], sort_col: SortColumn, sort_order: SortOrder) {
    entries.sort_by(|a, b| {
        match (a.is_dir, b.is_dir) {
            (true, false) => return Ordering::Less,
            (false, true) => return Ordering::Greater,
            _ => {}
        }

        let ord = match sort_col {
            SortColumn::Name => natural_cmp(&a.name, &b.name),
            SortColumn::DateModified => a.modified_ft.cmp(&b.modified_ft),
            SortColumn::DateCreated => a.created_ft.cmp(&b.created_ft),
            SortColumn::FileType => a
                .type_name
                .to_ascii_lowercase()
                .cmp(&b.type_name.to_ascii_lowercase())
                .then_with(|| natural_cmp(&a.name, &b.name)),
            SortColumn::Size => a
                .size
                .cmp(&b.size)
                .then_with(|| natural_cmp(&a.name, &b.name)),
            SortColumn::Extension => a
                .extension
                .cmp(&b.extension)
                .then_with(|| natural_cmp(&a.name, &b.name)),
        };

        match sort_order {
            SortOrder::Ascending => ord,
            SortOrder::Descending => ord.reverse(),
        }
    });
}

fn natural_cmp(a: &str, b: &str) -> Ordering {
    let af = fold_search_text(a);
    let bf = fold_search_text(b);
    let ab = af.as_bytes();
    let bb = bf.as_bytes();
    let (mut i, mut j) = (0usize, 0usize);

    while i < ab.len() && j < bb.len() {
        let ca = ab[i];
        let cb = bb[j];
        if ca.is_ascii_digit() && cb.is_ascii_digit() {
            let mut ai = i;
            let mut bi = j;
            while ai < ab.len() && ab[ai].is_ascii_digit() {
                ai += 1;
            }
            while bi < bb.len() && bb[bi].is_ascii_digit() {
                bi += 1;
            }
            let sa = &ab[i..ai];
            let sb = &bb[j..bi];
            let trimmed_a = &sa[sa.iter().position(|&c| c != b'0').unwrap_or(sa.len())..];
            let trimmed_b = &sb[sb.iter().position(|&c| c != b'0').unwrap_or(sb.len())..];
            let ord = trimmed_a
                .len()
                .cmp(&trimmed_b.len())
                .then_with(|| trimmed_a.cmp(trimmed_b));
            if ord != Ordering::Equal {
                return ord;
            }
            i = ai;
            j = bi;
        } else {
            let ord = ca.cmp(&cb);
            if ord != Ordering::Equal {
                return ord;
            }
            i += 1;
            j += 1;
        }
    }
    ab.len().cmp(&bb.len())
}

pub fn enumerate_drives() -> Vec<DriveInfo> {
    let mut drives = Vec::new();
    let mask = unsafe { GetLogicalDrives() };
    for idx in 0..26u32 {
        if (mask & (1 << idx)) == 0 {
            continue;
        }
        let letter = (b'A' + idx as u8) as char;
        let root_str = format!("{}:\\", letter);
        let root_wide: Vec<u16> = root_str.encode_utf16().chain(Some(0)).collect();
        let root_pcwstr = PCWSTR(root_wide.as_ptr());

        let drive_type = unsafe { GetDriveTypeW(root_pcwstr) };
        let mut vol_name = [0u16; 260];
        let mut fs_name = [0u16; 64];
        let mut label = String::new();
        let mut file_system = String::new();
        let ok = unsafe {
            GetVolumeInformationW(
                root_pcwstr,
                Some(&mut vol_name),
                None,
                None,
                None,
                Some(&mut fs_name),
            )
        };
        if ok.is_ok() {
            let len = vol_name.iter().position(|&c| c == 0).unwrap_or(0);
            label = String::from_utf16_lossy(&vol_name[..len]);
            let flen = fs_name.iter().position(|&c| c == 0).unwrap_or(0);
            file_system = String::from_utf16_lossy(&fs_name[..flen]);
        }
        if label.is_empty() {
            label = match drive_type {
                2 => t("Removable Disk").to_string(),
                4 => t("Network Drive").to_string(),
                5 => t("CD Drive").to_string(),
                _ => t("Local Disk").to_string(),
            };
        }

        let mut free_avail: u64 = 0;
        let mut total: u64 = 0;
        let mut total_free: u64 = 0;
        let space_ok = unsafe {
            GetDiskFreeSpaceExW(
                root_pcwstr,
                Some(&mut free_avail),
                Some(&mut total),
                Some(&mut total_free),
            )
        };
        let (total_bytes, free_bytes, used_ratio) = if space_ok.is_ok() && total > 0 {
            let used = total.saturating_sub(total_free);
            (total, total_free, (used as f64 / total as f64) as f32)
        } else {
            (0, 0, 0.0)
        };

        drives.push(DriveInfo {
            letter,
            root: PathBuf::from(&root_str),
            display_name: format!("{} ({}:)", label, letter),
            label,
            total_bytes,
            free_bytes,
            used_ratio,
            drive_type,
            file_system,
        });
    }
    drives
}

unsafe fn pwstr_to_string(ptr: PWSTR) -> Option<String> {
    if ptr.0.is_null() {
        return None;
    }
    let mut len = 0usize;
    while *ptr.0.add(len) != 0 {
        len += 1;
    }
    if len == 0 {
        return None;
    }
    Some(String::from_utf16_lossy(std::slice::from_raw_parts(ptr.0, len)))
}

unsafe fn shell_display_name(
    folder: &IShellFolder,
    pidl: *const ITEMIDLIST,
    flags: windows::Win32::UI::Shell::SHGDNF,
) -> Option<String> {
    let mut strret = STRRET::default();
    folder.GetDisplayNameOf(pidl, flags, &mut strret).ok()?;
    let mut buf = [0u16; 512];
    if StrRetToBufW(&mut strret, Some(pidl), &mut buf).is_ok() {
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let s = String::from_utf16_lossy(&buf[..len]);
        if !s.is_empty() {
            return Some(s);
        }
    }
    None
}

unsafe fn pidl_to_bytes(pidl: *const ITEMIDLIST) -> Vec<u8> {
    if pidl.is_null() {
        return Vec::new();
    }
    let sz = ILGetSize(Some(pidl)) as usize;
    if sz == 0 {
        return Vec::new();
    }
    std::slice::from_raw_parts(pidl as *const u8, sz).to_vec()
}

/// Discovers connected MTP/PTP portable devices (e.g., Android/iPhone phones) inside `This PC`,
/// storing each device's exact absolute `ITEMIDLIST` (PIDL) bytes for reliable nested browsing.
pub fn enumerate_portable_devices() -> Vec<PortableDevice> {
    let mut devices = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    unsafe {
        if let Ok(pc_pidl) =
            SHGetKnownFolderIDList(&FOLDERID_ComputerFolder, KF_FLAG_DEFAULT.0 as u32, None)
        {
            if let Ok(desktop) = SHGetDesktopFolder() {
                if let Ok(pc_folder) =
                    desktop.BindToObject::<_, IShellFolder>(pc_pidl, None)
                {
                    let mut enum_id: Option<IEnumIDList> = None;
                    let flags = (SHCONTF_FOLDERS.0 | SHCONTF_NONFOLDERS.0) as u32;
                    if pc_folder.EnumObjects(HWND::default(), flags, &mut enum_id).is_ok() {
                        if let Some(enumerator) = enum_id {
                            let mut child_buf = [std::ptr::null_mut::<ITEMIDLIST>(); 1];
                            let mut fetched: u32 = 0;
                            loop {
                                if enumerator.Next(&mut child_buf, Some(&mut fetched)) != S_OK
                                    || fetched == 0
                                {
                                    break;
                                }
                                let child_pidl = child_buf[0];
                                if !child_pidl.is_null() {
                                    let display =
                                        shell_display_name(&pc_folder, child_pidl, SHGDN_NORMAL);
                                    let parsing = shell_display_name(
                                        &pc_folder,
                                        child_pidl,
                                        SHGDN_FORPARSING,
                                    );
                                    let abs_pidl = ILCombine(Some(pc_pidl), Some(child_pidl));
                                    let pidl_bytes = pidl_to_bytes(abs_pidl);
                                    if !abs_pidl.is_null() {
                                        CoTaskMemFree(Some(abs_pidl as *const c_void));
                                    }
                                    CoTaskMemFree(Some(child_pidl as *const c_void));

                                    if let (Some(name), Some(parsing_path)) = (display, parsing) {
                                        let is_drive_root = parsing_path.len() <= 3
                                            && parsing_path.as_bytes().get(1) == Some(&b':');
                                        let key = parsing_path.to_ascii_lowercase();
                                        if !is_drive_root && !pidl_bytes.is_empty() && !seen.contains(&key) {
                                            seen.push(key);
                                            devices.push(PortableDevice {
                                                name,
                                                parsing_path,
                                                pidl_bytes,
                                                description: t("Portable device").to_string(),
                                            });
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            CoTaskMemFree(Some(pc_pidl as *const c_void));
        }
    }
    devices
}

/// Lists items inside any Windows Shell namespace folder (e.g. MTP phone `Kaan's S26`)
/// using its true absolute `ITEMIDLIST` (PIDL) so nested folders work reliably at any depth.
pub fn list_shell_folder(
    abs_pidl_bytes: &[u8],
    search_query: &str,
    sort_col: SortColumn,
    sort_order: SortOrder,
) -> Vec<FileEntry> {
    let mut entries = Vec::new();
    if abs_pidl_bytes.is_empty() {
        return entries;
    }
    let query_lower = fold_search_text(search_query.trim());

    unsafe {
        let abs_pidl = abs_pidl_bytes.as_ptr() as *const ITEMIDLIST;
        let Ok(desktop) = SHGetDesktopFolder() else {
            return entries;
        };

        // Bind directly to absolute PIDL (handles MTP/PTP devices & arbitrary nested folders)
        let folder_res = desktop.BindToObject::<_, IShellFolder>(abs_pidl, None);
        let folder_opt = folder_res.ok().or_else(|| {
            let mut child: *mut ITEMIDLIST = std::ptr::null_mut();
            let parent: IShellFolder = SHBindToParent(abs_pidl, Some(&mut child)).ok()?;
            parent.BindToObject::<_, IShellFolder>(child, None).ok()
        });

        if let Some(folder) = folder_opt {
            let mut enum_id: Option<IEnumIDList> = None;
            let flags = (SHCONTF_FOLDERS.0 | SHCONTF_NONFOLDERS.0) as u32;
            if folder.EnumObjects(HWND::default(), flags, &mut enum_id).is_ok() {
                if let Some(enumerator) = enum_id {
                    let mut child_buf = [std::ptr::null_mut::<ITEMIDLIST>(); 1];
                    let mut fetched: u32 = 0;
                    loop {
                        if enumerator.Next(&mut child_buf, Some(&mut fetched)) != S_OK
                            || fetched == 0
                        {
                            break;
                        }
                        let child_pidl = child_buf[0];
                        if !child_pidl.is_null() {
                            let name = shell_display_name(&folder, child_pidl, SHGDN_NORMAL)
                                .unwrap_or_default();
                            let child_parsing =
                                shell_display_name(&folder, child_pidl, SHGDN_FORPARSING)
                                    .unwrap_or_else(|| name.clone());
                            let child_abs = ILCombine(Some(abs_pidl), Some(child_pidl));
                            let child_abs_bytes = pidl_to_bytes(child_abs);
                            if !child_abs.is_null() {
                                CoTaskMemFree(Some(child_abs as *const c_void));
                            }
                            let mut attrs: u32 = SFGAO_FOLDER.0;
                            let children = [child_pidl as *const ITEMIDLIST];
                            let _ = folder.GetAttributesOf(&children, &mut attrs);
                            CoTaskMemFree(Some(child_pidl as *const c_void));

                            if name.is_empty() {
                                continue;
                            }
                            if !query_lower.is_empty()
                                && !fold_search_text(&name).contains(&query_lower)
                            {
                                continue;
                            }
                            let is_dir = (attrs & SFGAO_FOLDER.0) != 0;
                            let (type_name, icon_key, extension) =
                                describe_file_type(&name, is_dir);
                            entries.push(FileEntry {
                                name,
                                path: PathBuf::from(child_parsing),
                                is_dir,
                                size: 0,
                                modified_ft: 0,
                                modified_str: String::new(),
                                created_ft: 0,
                                created_str: String::new(),
                                extension,
                                type_name,
                                size_str: String::new(),
                                icon_key,
                                rel_folder: String::new(),
                                shell_pidl: if child_abs_bytes.is_empty() {
                                    None
                                } else {
                                    Some(child_abs_bytes)
                                },
                                is_hidden: false,
                                is_readonly: false,
                            });
                        }
                    }
                }
            }
        }
    }

    sort_entries(&mut entries, sort_col, sort_order);
    entries
}

/// Discovers native Windows Network items from `FOLDERID_NetworkFolder`, mapped drives,
/// connected WNet disk resources, and the local computer node.
pub fn enumerate_network_snapshot(drives: &[DriveInfo]) -> NetworkSnapshot {
    let mut items = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    let mut has_computers = false;

    // 1. Real Windows Shell Network Folder (FOLDERID_NetworkFolder)
    unsafe {
        if let Ok(net_pidl) =
            SHGetKnownFolderIDList(&FOLDERID_NetworkFolder, KF_FLAG_DEFAULT.0 as u32, None)
        {
            if let Ok(desktop) = SHGetDesktopFolder() {
                if let Ok(net_folder) =
                    desktop.BindToObject::<_, IShellFolder>(net_pidl, None)
                {
                    let mut enum_id: Option<IEnumIDList> = None;
                    let flags = (SHCONTF_FOLDERS.0 | SHCONTF_NONFOLDERS.0) as u32;
                    let hr = net_folder.EnumObjects(HWND::default(), flags, &mut enum_id);
                    if hr.is_ok() {
                        if let Some(enumerator) = enum_id {
                            let mut child_buf = [std::ptr::null_mut::<ITEMIDLIST>(); 1];
                            let mut fetched: u32 = 0;
                            loop {
                                let res = enumerator.Next(&mut child_buf, Some(&mut fetched));
                                if res != S_OK || fetched == 0 {
                                    break;
                                }
                                let child_pidl = child_buf[0];
                                if !child_pidl.is_null() {
                                    let display =
                                        shell_display_name(&net_folder, child_pidl, SHGDN_NORMAL);
                                    let parsing = shell_display_name(
                                        &net_folder,
                                        child_pidl,
                                        SHGDN_FORPARSING,
                                    );
                                    CoTaskMemFree(Some(child_pidl as *const c_void));

                                    if let Some(parsing_path) = parsing {
                                        let key = parsing_path.to_ascii_lowercase();
                                        if !seen.contains(&key) {
                                            seen.push(key.clone());
                                            let name = display
                                                .unwrap_or_else(|| {
                                                    parsing_path
                                                        .trim_start_matches('\\')
                                                        .to_string()
                                                });
                                            let name_lower = name.to_ascii_lowercase();
                                            let (category, description, icon_key) =
                                                if parsing_path.starts_with("\\\\") {
                                                    has_computers = true;
                                                    (
                                                        NetworkCategory::Computer,
                                                        "Computer".to_string(),
                                                        "__THIS_PC__".to_string(),
                                                    )
                                                } else if key.contains("upnp")
                                                    || key.contains("media")
                                                    || key.contains("dlna")
                                                    || key.contains("wmp")
                                                    || name_lower.contains("upnp")
                                                    || name_lower.contains("media")
                                                    || name_lower.contains("dlna")
                                                    || name_lower.contains("wmp")
                                                {
                                                    (
                                                        NetworkCategory::MediaDevice,
                                                        "Media device".to_string(),
                                                        "__NETWORK__".to_string(),
                                                    )
                                                } else if key.contains("router")
                                                    || key.contains("gateway")
                                                    || key.contains("igd")
                                                    || key.contains("modem")
                                                    || key.contains("infrastructure")
                                                    || name_lower.contains("router")
                                                    || name_lower.contains("gateway")
                                                    || name_lower.contains("igd")
                                                    || name_lower.contains("modem")
                                                    || name_lower.contains("infrastructure")
                                                {
                                                    (
                                                        NetworkCategory::NetworkInfrastructure,
                                                        "Network infrastructure".to_string(),
                                                        "__NETWORK__".to_string(),
                                                    )
                                                } else {
                                                    (
                                                        NetworkCategory::NetworkLocation,
                                                        "Network device".to_string(),
                                                        "__NETWORK__".to_string(),
                                                    )
                                                };
                                            items.push(NetworkItem {
                                                name,
                                                parsing_path,
                                                description,
                                                category,
                                                icon_key,
                                            });
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            CoTaskMemFree(Some(net_pidl as *const c_void));
        }
    }

    // 2. Mapped network drives (DRIVE_REMOTE == 4)
    for d in drives {
        if d.drive_type == 4 {
            let root_s = d.root.to_string_lossy().to_string();
            let key = root_s.to_ascii_lowercase();
            if !seen.contains(&key) {
                seen.push(key);
                items.push(NetworkItem {
                    name: d.display_name.clone(),
                    parsing_path: root_s.clone(),
                    description: "Mapped network drive".to_string(),
                    category: NetworkCategory::NetworkLocation,
                    icon_key: format!("__DRIVE__:{}", root_s),
                });
            }
        }
    }

    // 3. Connected WNet disk resources
    unsafe {
        let mut henum = HANDLE::default();
        let open_err = WNetOpenEnumW(
            RESOURCE_CONNECTED,
            RESOURCETYPE_DISK,
            WNET_OPEN_ENUM_USAGE(0),
            None,
            &mut henum,
        );
        if open_err == NO_ERROR && !henum.is_invalid() {
            let mut buf = vec![0u8; 16 * 1024];
            loop {
                let mut count: u32 = u32::MAX;
                let mut buf_sz: u32 = buf.len() as u32;
                let err = WNetEnumResourceW(
                    henum,
                    &mut count,
                    buf.as_mut_ptr() as *mut c_void,
                    &mut buf_sz,
                );
                if err != NO_ERROR || count == 0 {
                    break;
                }
                let entries =
                    std::slice::from_raw_parts(buf.as_ptr() as *const NETRESOURCEW, count as usize);
                for nr in entries {
                    if let Some(remote) = pwstr_to_string(nr.lpRemoteName) {
                        let key = remote.to_ascii_lowercase();
                        if !seen.contains(&key) {
                            seen.push(key);
                            let local = pwstr_to_string(nr.lpLocalName)
                                .unwrap_or_else(|| "Network location".to_string());
                            items.push(NetworkItem {
                                name: remote.clone(),
                                parsing_path: remote,
                                description: local,
                                category: NetworkCategory::NetworkLocation,
                                icon_key: "__NETWORK__".to_string(),
                            });
                        }
                    }
                }
            }
            let _ = WNetCloseEnum(henum);
        }
    }

    // 4. Local computer node so the user can always inspect local SMB shares
    //    (does NOT flip `has_computers` so the discovery banner reflects LAN visibility accurately)
    let mut name_buf = [0u16; 128];
    let mut name_len = name_buf.len() as u32;
    unsafe {
        if GetComputerNameW(Some(PWSTR(name_buf.as_mut_ptr())), &mut name_len).is_ok()
            && name_len > 0
        {
            let cname = String::from_utf16_lossy(&name_buf[..name_len as usize]);
            let unc = format!("\\\\{}", cname);
            let key = unc.to_ascii_lowercase();
            if !seen.contains(&key) {
                seen.push(key);
                items.push(NetworkItem {
                    name: cname,
                    parsing_path: unc.clone(),
                    description: format!("This computer ({})", unc),
                    category: NetworkCategory::Computer,
                    icon_key: "__THIS_PC__".to_string(),
                });
            }
        }
    }

    NetworkSnapshot {
        items,
        has_computers,
    }
}

/// Enumerates SMB disk shares hosted by `\\host` using Win32 `NetShareEnum`.
pub fn list_network_host_shares(
    host: &str,
    show_hidden: bool,
    search_query: &str,
    sort_col: SortColumn,
    sort_order: SortOrder,
) -> Vec<FileEntry> {
    let mut entries = Vec::new();
    let query_lower = fold_search_text(search_query.trim());
    let clean_host = host.trim().trim_start_matches('\\').trim_end_matches('\\');
    if clean_host.is_empty() {
        return entries;
    }

    let server_unc = format!("\\\\{}", clean_host);
    let server_wide: Vec<u16> = server_unc.encode_utf16().chain(Some(0)).collect();

    unsafe {
        let mut buf_ptr: *mut u8 = std::ptr::null_mut();
        let mut entries_read: u32 = 0;
        let mut total_entries: u32 = 0;
        let status = NetShareEnum(
            PCWSTR(server_wide.as_ptr()),
            1,
            &mut buf_ptr,
            MAX_PREFERRED_LENGTH,
            &mut entries_read,
            &mut total_entries,
            None,
        );
        if status == NO_ERROR.0 && !buf_ptr.is_null() {
            let shares = std::slice::from_raw_parts(
                buf_ptr as *const SHARE_INFO_1,
                entries_read as usize,
            );
            for si in shares {
                // Only disk shares (mask off STYPE_SPECIAL / STYPE_TEMPORARY high bits)
                if (si.shi1_type.0 & 0x0FFF_FFFF) != STYPE_DISKTREE.0 {
                    continue;
                }
                let Some(share_name) = pwstr_to_string(si.shi1_netname) else {
                    continue;
                };
                let is_hidden = share_name.ends_with('$');
                if is_hidden && !show_hidden {
                    continue;
                }
                if !query_lower.is_empty()
                    && !fold_search_text(&share_name).contains(&query_lower)
                {
                    continue;
                }
                let remark = pwstr_to_string(si.shi1_remark).unwrap_or_default();
                let type_name = if remark.is_empty() {
                    "Shared folder".to_string()
                } else {
                    remark
                };
                let unc_path = PathBuf::from(format!("{}\\{}", server_unc, share_name));
                entries.push(FileEntry {
                    name: share_name,
                    path: unc_path,
                    is_dir: true,
                    size: 0,
                    modified_ft: 0,
                    modified_str: String::new(),
                    created_ft: 0,
                    created_str: String::new(),
                    extension: String::new(),
                    type_name,
                    size_str: String::new(),
                    icon_key: "__NETWORK__".to_string(),
                    rel_folder: String::new(),
                    shell_pidl: None,
                    is_hidden,
                    is_readonly: false,
                });
            }
            let _ = NetApiBufferFree(Some(buf_ptr as *const c_void));
        }
    }

    sort_entries(&mut entries, sort_col, sort_order);
    entries
}

fn known_folder(id: &windows::core::GUID) -> Option<PathBuf> {
    unsafe {
        let ptr: PWSTR = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let mut len = 0usize;
        while *ptr.0.add(len) != 0 {
            len += 1;
        }
        let slice = std::slice::from_raw_parts(ptr.0, len);
        let path = PathBuf::from(String::from_utf16_lossy(slice));
        CoTaskMemFree(Some(ptr.0 as *const _));
        Some(path)
    }
}

pub fn recycle_bin_location() -> Location {
    unsafe {
        if let Ok(pidl) =
            SHGetKnownFolderIDList(&FOLDERID_RecycleBinFolder, KF_FLAG_DEFAULT.0 as u32, None)
        {
            if !pidl.is_null() {
                let sz = ILGetSize(Some(pidl as *const ITEMIDLIST)) as usize;
                if sz > 0 {
                    let bytes = std::slice::from_raw_parts(pidl as *const u8, sz).to_vec();
                    CoTaskMemFree(Some(pidl as *const c_void));
                    let name = t("Recycle Bin").to_string();
                    return Location::ShellFolder {
                        display_name: name.clone(),
                        pidl_bytes: bytes.clone(),
                        trail: vec![(name, bytes)],
                    };
                }
                CoTaskMemFree(Some(pidl as *const c_void));
            }
        }
    }
    Location::Home
}

pub fn detect_onedrive_path() -> Option<PathBuf> {
    for var in ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"] {
        if let Ok(val) = std::env::var(var) {
            let p = PathBuf::from(val);
            if p.is_dir() {
                return Some(p);
            }
        }
    }
    None
}

#[derive(Debug, Clone)]
pub struct CloudProvider {
    pub name: String,
    pub path: PathBuf,
}

fn reg_read_dword(hkey: HKEY, value_name: &str) -> Option<u32> {
    let name_wide: Vec<u16> = value_name.encode_utf16().chain(Some(0)).collect();
    let mut vtype = REG_VALUE_TYPE::default();
    let mut data: u32 = 0;
    let mut size: u32 = std::mem::size_of::<u32>() as u32;
    unsafe {
        if RegQueryValueExW(
            hkey,
            PCWSTR(name_wide.as_ptr()),
            None,
            Some(&mut vtype),
            Some(&mut data as *mut u32 as *mut u8),
            Some(&mut size),
        )
        .is_ok()
            && vtype == REG_DWORD
        {
            return Some(data);
        }
    }
    None
}

fn expand_env_vars(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '%' {
            if let Some(end_rel) = chars[i + 1..].iter().position(|&c| c == '%') {
                let var: String = chars[i + 1..i + 1 + end_rel].iter().collect();
                if let Ok(val) = std::env::var(&var) {
                    out.push_str(&val);
                    i += end_rel + 2;
                    continue;
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

fn reg_enum_subkeys(root: HKEY, subkey: &str) -> Vec<String> {
    let Some(hkey) = reg_open_read(root, subkey) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut idx = 0u32;
    let mut buf = [0u16; 260];
    loop {
        let mut len = buf.len() as u32;
        let status = unsafe {
            RegEnumKeyExW(
                hkey,
                idx,
                Some(PWSTR(buf.as_mut_ptr())),
                &mut len,
                None,
                None,
                None,
                None,
            )
        };
        if status.is_err() {
            break;
        }
        out.push(String::from_utf16_lossy(&buf[..len as usize]));
        idx += 1;
    }
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    out
}

fn reg_enum_string_values(root: HKEY, subkey: &str) -> Vec<(String, String)> {
    let Some(hkey) = reg_open_read(root, subkey) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut idx = 0u32;
    let mut name_buf = [0u16; 260];
    let mut data_buf = [0u8; 1024];
    loop {
        let mut name_len = name_buf.len() as u32;
        let mut data_len = data_buf.len() as u32;
        let mut vtype = REG_VALUE_TYPE::default();
        let status = unsafe {
            RegEnumValueW(
                hkey,
                idx,
                Some(PWSTR(name_buf.as_mut_ptr())),
                &mut name_len,
                None,
                Some(&mut vtype.0),
                Some(data_buf.as_mut_ptr()),
                Some(&mut data_len),
            )
        };
        if status.is_err() {
            break;
        }
        if vtype == REG_SZ || vtype == REG_EXPAND_SZ {
            let name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
            let u16_len = (data_len as usize) / 2;
            let u16_slice = unsafe {
                std::slice::from_raw_parts(data_buf.as_ptr() as *const u16, u16_len)
            };
            let val = String::from_utf16_lossy(u16_slice)
                .trim_end_matches('\0')
                .to_string();
            out.push((name, expand_env_vars(&val)));
        }
        idx += 1;
    }
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    out
}

/// Automatically detects installed cloud storage providers (Google Drive, Dropbox, iCloud Drive,
/// Mega, Nextcloud, etc.) using the same Windows Explorer registry keys as Windows 11 Explorer.
pub fn detect_cloud_providers(onedrive_path: Option<&Path>, drives: &[DriveInfo]) -> Vec<CloudProvider> {
    let mut out = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    if let Some(od) = onedrive_path {
        seen.push(od.to_string_lossy().trim_end_matches('\\').to_lowercase());
    }

    let mut push_unique = |name: String, path: PathBuf| {
        if !path.is_dir() {
            return;
        }
        let key = path.to_string_lossy().trim_end_matches('\\').to_lowercase();
        if key.is_empty() || seen.contains(&key) {
            return;
        }
        seen.push(key);
        let clean_name = if name.trim().is_empty() || name.starts_with('@') {
            path.file_name()
                .and_then(|n| n.to_str())
                .filter(|s| !s.is_empty())
                .unwrap_or("Cloud Drive")
                .to_string()
        } else {
            name.trim().to_string()
        };
        out.push(CloudProvider {
            name: clean_name,
            path,
        });
    };

    // 1. HKCU Desktop\NameSpace pinned cloud roots (Dropbox, iCloud, Google Drive, Nextcloud, etc.)
    let ns_root = "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Desktop\\NameSpace";
    for clsid in reg_enum_subkeys(HKEY_CURRENT_USER, ns_root) {
        if !clsid.starts_with('{') {
            continue;
        }
        let hkcu_clsid = format!("Software\\Classes\\CLSID\\{}", clsid);
        let hkcr_clsid = format!("CLSID\\{}", clsid);
        let (root_key, clsid_key) = if let Some(h) = reg_open_read(HKEY_CURRENT_USER, &hkcu_clsid) {
            (Some((HKEY_CURRENT_USER, hkcu_clsid)), Some(h))
        } else if let Some(h) = reg_open_read(HKEY_CLASSES_ROOT, &hkcr_clsid) {
            (Some((HKEY_CLASSES_ROOT, hkcr_clsid)), Some(h))
        } else {
            (None, None)
        };
        let (Some((rk, ck)), Some(hkey)) = (root_key, clsid_key) else {
            continue;
        };
        let pinned = reg_read_dword(hkey, "System.IsPinnedToNameSpaceTree").unwrap_or(0);
        let disp_name = reg_read_string(hkey, None).unwrap_or_default();
        unsafe {
            let _ = RegCloseKey(hkey);
        }
        if pinned != 1 {
            continue;
        }
        if disp_name.to_lowercase().contains("onedrive") {
            continue;
        }
        let bag_key = format!("{}\\Instance\\InitPropertyBag", ck);
        if let Some(bag) = reg_open_read(rk, &bag_key) {
            let target = reg_read_string(bag, Some("TargetFolderPath"))
                .map(|s| expand_env_vars(&s));
            unsafe {
                let _ = RegCloseKey(bag);
            }
            if let Some(tp) = target {
                push_unique(disp_name, PathBuf::from(tp));
            }
        }
    }

    // 2. Windows Cloud Files API SyncRootManager (HKLM & HKCU)
    for (hive, srm_path) in [
        (
            HKEY_LOCAL_MACHINE,
            "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Explorer\\SyncRootManager",
        ),
        (
            HKEY_CURRENT_USER,
            "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\SyncRootManager",
        ),
    ] {
        for sub in reg_enum_subkeys(hive, srm_path) {
            if sub.to_lowercase().contains("onedrive") {
                continue;
            }
            let usr = format!("{}\\{}\\UserSyncRoots", srm_path, sub);
            let provider_name = sub
                .split('!')
                .next()
                .unwrap_or(&sub)
                .replace('_', " ")
                .to_string();
            for (_sid, path_str) in reg_enum_string_values(hive, &usr) {
                push_unique(provider_name.clone(), PathBuf::from(path_str));
            }
        }
    }

    // 3. Google Drive virtual stream drive (e.g. G:\ labeled "Google Drive") & default folder
    for d in drives {
        if d.display_name.to_lowercase().contains("google drive") {
            push_unique("Google Drive".to_string(), d.root.clone());
        }
    }
    if let Ok(profile) = std::env::var("USERPROFILE") {
        let gd = PathBuf::from(profile).join("Google Drive");
        if gd.is_dir() {
            push_unique("Google Drive".to_string(), gd);
        }
    }

    out
}

// ---------------------------------------------------------------------------
// macOS-style color-only customizable tag system
// ---------------------------------------------------------------------------

pub const TAG_PALETTE: [u32; 8] = [
    0xFF3B30, // Red
    0xFF9500, // Orange
    0x34C759, // Green
    0x007AFF, // Blue
    0xFFCC00, // Yellow
    0xAF52DE, // Purple
    0xFF2D55, // Pink
    0x8E8E93, // Gray
];

pub fn default_tag_name_for_color(color: u32) -> String {
    let key = match color & 0xFFFFFF {
        0xFF3B30 => "Red",
        0xFF9500 => "Orange",
        0x34C759 => "Green",
        0x007AFF => "Blue",
        0xFFCC00 => "Yellow",
        0xAF52DE => "Purple",
        0xFF2D55 => "Pink",
        0x8E8E93 => "Gray",
        _ => "Tags",
    };
    t(key).to_string()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColorTag {
    pub id: u32,
    pub color: u32, // 0xRRGGBB
    pub name: String,
}

#[derive(Debug, Clone, Default)]
pub struct TagStore {
    pub tags: Vec<ColorTag>,
    pub assignments: HashMap<String, Vec<u32>>,
}

impl TagStore {
    pub fn default_tags() -> Vec<ColorTag> {
        TAG_PALETTE[..4]
            .iter()
            .enumerate()
            .map(|(i, &c)| ColorTag {
                id: (i as u32) + 1,
                color: c,
                name: default_tag_name_for_color(c),
            })
            .collect()
    }

    fn store_path() -> Option<PathBuf> {
        let base = std::env::var_os("LOCALAPPDATA")?;
        Some(PathBuf::from(base).join("Rustplorer").join("tags.txt"))
    }

    pub fn load() -> Self {
        let mut store = TagStore::default();
        if let Some(path) = Self::store_path() {
            if let Ok(text) = fs::read_to_string(&path) {
                for line in text.lines() {
                    let trimmed = line.trim().trim_start_matches('\u{FEFF}');
                    if let Some(rest) = trimmed.strip_prefix("TAG|") {
                        let mut parts = rest.splitn(3, '|');
                        if let (Some(id_s), Some(hex_s)) = (parts.next(), parts.next()) {
                            let name_opt = parts.next().map(|s| s.trim()).filter(|s| !s.is_empty());
                            if let (Ok(id), Ok(color)) =
                                (id_s.parse::<u32>(), u32::from_str_radix(hex_s, 16))
                            {
                                if store.tags.len() < TAG_PALETTE.len()
                                    && !store.tags.iter().any(|t| t.id == id)
                                {
                                    let name = name_opt
                                        .map(|s| s.to_string())
                                        .unwrap_or_else(|| default_tag_name_for_color(color));
                                    store.tags.push(ColorTag { id, color, name });
                                }
                            }
                        }
                    } else if let Some(rest) = trimmed.strip_prefix("ITEM|") {
                        let mut parts = rest.splitn(2, '|');
                        if let (Some(id_s), Some(item_path)) = (parts.next(), parts.next()) {
                            if let Ok(id) = id_s.parse::<u32>() {
                                let key = item_path.to_lowercase();
                                let entry = store.assignments.entry(key).or_default();
                                if !entry.contains(&id) {
                                    entry.push(id);
                                }
                            }
                        }
                    }
                }
            }
        }
        if store.tags.is_empty() {
            store.tags = Self::default_tags();
        }
        store
    }

    pub fn save(&self) {
        let Some(path) = Self::store_path() else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let mut lines = Vec::new();
        for t in &self.tags {
            let safe_name = t.name.replace(['|', '\r', '\n'], " ");
            lines.push(format!("TAG|{}|{:06X}|{}", t.id, t.color & 0xFFFFFF, safe_name));
        }
        for (item_key, ids) in &self.assignments {
            for &id in ids {
                lines.push(format!("ITEM|{}|{}", id, item_key));
            }
        }
        let _ = fs::write(&path, lines.join("\n"));
    }

    pub fn color_for_id(&self, tag_id: u32) -> Option<u32> {
        self.tags.iter().find(|t| t.id == tag_id).map(|t| t.color)
    }

    pub fn name_for_id(&self, tag_id: u32) -> Option<&str> {
        self.tags
            .iter()
            .find(|t| t.id == tag_id)
            .map(|t| t.name.as_str())
    }

    pub fn colors_for_path(&self, path: &Path) -> Vec<u32> {
        let key = path.to_string_lossy().to_lowercase();
        let Some(ids) = self.assignments.get(&key) else {
            return Vec::new();
        };
        self.tags
            .iter()
            .filter(|t| ids.contains(&t.id))
            .map(|t| t.color)
            .collect()
    }

    pub fn has_tag(&self, path: &Path, tag_id: u32) -> bool {
        let key = path.to_string_lossy().to_lowercase();
        self.assignments
            .get(&key)
            .map(|ids| ids.contains(&tag_id))
            .unwrap_or(false)
    }

    pub fn toggle_tag(&mut self, path: &Path, tag_id: u32) {
        let key = path.to_string_lossy().to_lowercase();
        let entry = self.assignments.entry(key.clone()).or_default();
        if let Some(pos) = entry.iter().position(|&id| id == tag_id) {
            entry.remove(pos);
            if entry.is_empty() {
                self.assignments.remove(&key);
            }
        } else {
            entry.push(tag_id);
        }
        self.save();
    }

    pub fn available_colors(&self) -> Vec<u32> {
        TAG_PALETTE
            .iter()
            .copied()
            .filter(|c| !self.tags.iter().any(|t| (t.color & 0xFFFFFF) == (*c & 0xFFFFFF)))
            .collect()
    }

    pub fn add_tag_with_color(&mut self, color: u32) -> Option<u32> {
        let c = color & 0xFFFFFF;
        if self.tags.len() >= TAG_PALETTE.len()
            || self.tags.iter().any(|t| (t.color & 0xFFFFFF) == c)
        {
            return None;
        }
        let next_id = self.tags.iter().map(|t| t.id).max().unwrap_or(0) + 1;
        self.tags.push(ColorTag {
            id: next_id,
            color: c,
            name: default_tag_name_for_color(c),
        });
        self.save();
        Some(next_id)
    }

    #[allow(dead_code)]
    pub fn add_tag(&mut self) -> Option<u32> {
        let color = self.available_colors().into_iter().next()?;
        self.add_tag_with_color(color)
    }

    pub fn rename_tag(&mut self, tag_id: u32, new_name: &str) {
        let trimmed = new_name.trim();
        if trimmed.is_empty() {
            return;
        }
        if let Some(tag) = self.tags.iter_mut().find(|t| t.id == tag_id) {
            tag.name = trimmed.to_string();
            self.save();
        }
    }

    pub fn set_tag_color(&mut self, tag_id: u32, color: u32) {
        let new_c = color & 0xFFFFFF;
        if let Some(tag) = self.tags.iter_mut().find(|t| t.id == tag_id) {
            let old_default = default_tag_name_for_color(tag.color);
            tag.color = new_c;
            if tag.name == old_default {
                tag.name = default_tag_name_for_color(new_c);
            }
            self.save();
        }
    }

    pub fn remove_tag(&mut self, tag_id: u32) {
        self.tags.retain(|t| t.id != tag_id);
        self.assignments.retain(|_, ids| {
            ids.retain(|&id| id != tag_id);
            !ids.is_empty()
        });
        self.save();
    }

    pub fn reset_defaults(&mut self) {
        self.tags = Self::default_tags();
        self.save();
    }
}

pub fn list_tagged_entries(
    store: &TagStore,
    tag_id: u32,
    sort_col: SortColumn,
    sort_order: SortOrder,
    search_query: &str,
) -> Vec<FileEntry> {
    let query_folded = fold_search_text(search_query.trim());
    let mut entries = Vec::new();
    for (item_key, ids) in &store.assignments {
        if !ids.contains(&tag_id) {
            continue;
        }
        let path = PathBuf::from(item_key);
        let Ok(meta) = fs::metadata(&path) else {
            continue;
        };
        let is_dir = meta.is_dir();
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(item_key)
            .to_string();
        if !query_folded.is_empty() && !fold_search_text(&name).contains(&query_folded) {
            continue;
        }
        let attrs = meta.file_attributes();
        let is_hidden = (attrs & FILE_ATTRIBUTE_HIDDEN.0) != 0;
        let is_readonly = (attrs & FILE_ATTRIBUTE_READONLY.0) != 0;
        let modified_ft = meta.last_write_time();
        let created_ft = meta.creation_time();
        let size = if is_dir { 0 } else { meta.len() };
        let extension = if is_dir {
            String::new()
        } else {
            path.extension()
                .and_then(|e| e.to_str())
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_default()
        };
        let type_name = if is_dir {
            t("File folder").to_string()
        } else if extension.is_empty() {
            t("File").to_string()
        } else {
            format!("{} {}", extension.to_ascii_uppercase(), t("File"))
        };
        let icon_key = if is_dir {
            format!("__PATH__:{}", path.to_string_lossy())
        } else if extension.is_empty() {
            "__FILE__".to_string()
        } else {
            format!(".{}", extension)
        };
        let rel_folder = path
            .parent()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        entries.push(FileEntry {
            name,
            path,
            is_dir,
            size,
            modified_ft,
            modified_str: format_filetime(modified_ft),
            created_ft,
            created_str: format_filetime(created_ft),
            extension,
            type_name,
            size_str: if is_dir {
                String::new()
            } else {
                format_size(size)
            },
            icon_key,
            rel_folder,
            shell_pidl: None,
            is_hidden,
            is_readonly,
        });
    }
    sort_entries(&mut entries, sort_col, sort_order);
    entries
}

pub fn default_quick_access() -> Vec<QuickAccessItem> {
    let candidates = [
        (t("Desktop"), &FOLDERID_Desktop, "\u{E8FC}"),
        (t("Downloads"), &FOLDERID_Downloads, "\u{E896}"),
        (t("Documents"), &FOLDERID_Documents, "\u{E8A5}"),
        (t("Pictures"), &FOLDERID_Pictures, "\u{E91B}"),
        (t("Music"), &FOLDERID_Music, "\u{E8D6}"),
        (t("Videos"), &FOLDERID_Videos, "\u{E714}"),
    ];
    let mut items = Vec::new();
    for (name, id, glyph) in candidates {
        if let Some(path) = known_folder(id) {
            if path.exists() {
                items.push(QuickAccessItem {
                    name: name.to_string(),
                    path,
                    glyph,
                    pinned: true,
                });
            }
        }
    }
    items
}

fn quick_access_file_path() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")?;
    Some(PathBuf::from(base).join("Rustplorer").join("quick_access.txt"))
}

pub fn save_quick_access(items: &[QuickAccessItem]) {
    let Some(file_path) = quick_access_file_path() else {
        return;
    };
    if let Some(parent) = file_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let content = items
        .iter()
        .map(|q| q.path.to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("\n");
    let _ = fs::write(&file_path, content);
}

fn quick_access_item_from_path(path: PathBuf) -> QuickAccessItem {
    let candidates = [
        (t("Desktop"), &FOLDERID_Desktop, "\u{E8FC}"),
        (t("Downloads"), &FOLDERID_Downloads, "\u{E896}"),
        (t("Documents"), &FOLDERID_Documents, "\u{E8A5}"),
        (t("Pictures"), &FOLDERID_Pictures, "\u{E91B}"),
        (t("Music"), &FOLDERID_Music, "\u{E8D6}"),
        (t("Videos"), &FOLDERID_Videos, "\u{E714}"),
    ];
    let target_lower = path.to_string_lossy().to_lowercase();
    for (label, id, glyph) in candidates {
        if let Some(known) = known_folder(id) {
            if known.to_string_lossy().to_lowercase() == target_lower {
                return QuickAccessItem {
                    name: label.to_string(),
                    path,
                    glyph,
                    pinned: true,
                };
            }
        }
    }
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .unwrap_or_else(|| path.to_string_lossy().to_string());
    QuickAccessItem {
        name,
        path,
        glyph: "\u{E8B7}",
        pinned: true,
    }
}

fn enumerate_windows_quick_access() -> Vec<QuickAccessItem> {
    let mut items = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    unsafe {
        let Ok(qa_item): windows::core::Result<IShellItem> = SHCreateItemFromParsingName(
            w!("shell:::{679f85cb-0220-4080-b29b-5540cc05aab6}"),
            None,
        ) else {
            return items;
        };
        let Ok(enum_items): windows::core::Result<IEnumShellItems> =
            qa_item.BindToHandler(None, &BHID_EnumItems)
        else {
            return items;
        };
        loop {
            let mut arr: [Option<IShellItem>; 1] = [None];
            let mut fetched: u32 = 0;
            if enum_items.Next(&mut arr, Some(&mut fetched)).is_err() || fetched == 0 {
                break;
            }
            if let Some(child) = arr[0].take() {
                if let Ok(raw) = child.GetDisplayName(SIGDN_FILESYSPATH) {
                    if !raw.is_null() {
                        if let Ok(s) = raw.to_string() {
                            let pb = PathBuf::from(&s);
                            let key = s.to_lowercase();
                            if pb.is_dir() && !seen.contains(&key) {
                                seen.push(key);
                                items.push(quick_access_item_from_path(pb));
                            }
                        }
                        CoTaskMemFree(Some(raw.0 as *const c_void));
                    }
                }
            }
        }
    }
    items
}

pub fn load_quick_access() -> Vec<QuickAccessItem> {
    if let Some(file_path) = quick_access_file_path() {
        if let Ok(text) = fs::read_to_string(&file_path) {
            let mut items = Vec::new();
            let mut seen: Vec<String> = Vec::new();
            for line in text.lines() {
                let trimmed = line.trim().trim_start_matches('\u{FEFF}');
                if trimmed.is_empty() {
                    continue;
                }
                let pb = PathBuf::from(trimmed);
                let key = trimmed.to_lowercase();
                if pb.is_dir() && !seen.contains(&key) {
                    seen.push(key);
                    items.push(quick_access_item_from_path(pb));
                }
            }
            if !items.is_empty() {
                return items;
            }
        }
    }
    let from_win = enumerate_windows_quick_access();
    if !from_win.is_empty() {
        return from_win;
    }
    default_quick_access()
}

fn is_image_ext(ext: &str) -> bool {
    matches!(
        ext,
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "heic" | "tiff" | "tif" | "ico" | "svg"
    )
}

fn collect_gallery_dir(
    dir: &Path,
    depth: u32,
    max_depth: u32,
    max_items: usize,
    show_hidden: bool,
    query_lower: &str,
    out: &mut Vec<FileEntry>,
) {
    if depth > max_depth || out.len() >= max_items {
        return;
    }
    let Ok(read_dir) = fs::read_dir(dir) else {
        return;
    };
    for item in read_dir.flatten() {
        if out.len() >= max_items {
            break;
        }
        let path = item.path();
        let Ok(meta) = item.metadata() else {
            continue;
        };
        let attrs = meta.file_attributes();
        let is_hidden = (attrs & FILE_ATTRIBUTE_HIDDEN.0) != 0;
        if is_hidden && !show_hidden {
            continue;
        }
        if meta.is_dir() {
            collect_gallery_dir(
                &path,
                depth + 1,
                max_depth,
                max_items,
                show_hidden,
                query_lower,
                out,
            );
            continue;
        }
        let name = item.file_name().to_string_lossy().to_string();
        if !query_lower.is_empty() && !fold_search_text(&name).contains(query_lower) {
            continue;
        }
        let (type_name, raw_icon_key, extension) = describe_file_type(&name, false);
        if !is_image_ext(&extension) {
            continue;
        }
        let size = meta.file_size();
        let modified_ft = meta.last_write_time();
        let created_ft = meta.creation_time();
        let icon_key = if raw_icon_key.starts_with("__PATH__:") {
            format!("__PATH__:{}", path.to_string_lossy())
        } else {
            raw_icon_key
        };
        out.push(FileEntry {
            name,
            path,
            is_dir: false,
            size,
            modified_ft,
            modified_str: format_filetime(modified_ft),
            created_ft,
            created_str: format_filetime(created_ft),
            extension,
            type_name,
            size_str: format_size(size),
            icon_key,
            rel_folder: String::new(),
            shell_pidl: None,
            is_hidden,
            is_readonly: (attrs & FILE_ATTRIBUTE_READONLY.0) != 0,
        });
    }
}

/// Scans the user's Pictures folders (local + OneDrive) to power Windows 11 Explorer's Gallery view.
pub fn list_gallery_images(
    show_hidden: bool,
    search_query: &str,
    sort_col: SortColumn,
    sort_order: SortOrder,
) -> Vec<FileEntry> {
    let mut roots: Vec<PathBuf> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    let mut push_root = |p: PathBuf| {
        if p.is_dir() {
            let key = p.to_string_lossy().to_ascii_lowercase();
            if !seen.contains(&key) {
                seen.push(key);
                roots.push(p);
            }
        }
    };

    if let Some(pics) = known_folder(&FOLDERID_Pictures) {
        push_root(pics);
    }
    if let Some(od) = detect_onedrive_path() {
        push_root(od.join("Pictures"));
    }

    let query_lower = fold_search_text(search_query.trim());
    let mut entries = Vec::new();
    for root in roots {
        collect_gallery_dir(&root, 0, 4, 2000, show_hidden, &query_lower, &mut entries);
    }
    sort_entries(&mut entries, sort_col, sort_order);
    entries
}

fn reg_open_read(root: HKEY, subkey: &str) -> Option<HKEY> {
    let wide: Vec<u16> = subkey.encode_utf16().chain(Some(0)).collect();
    let mut hkey = HKEY::default();
    unsafe {
        if RegOpenKeyExW(root, PCWSTR(wide.as_ptr()), None, KEY_READ, &mut hkey).is_ok() {
            Some(hkey)
        } else {
            None
        }
    }
}

fn reg_read_string(hkey: HKEY, value_name: Option<&str>) -> Option<String> {
    let name_wide: Option<Vec<u16>> =
        value_name.map(|s| s.encode_utf16().chain(Some(0)).collect());
    let name_ptr = name_wide
        .as_ref()
        .map(|v| PCWSTR(v.as_ptr()))
        .unwrap_or(PCWSTR::null());

    let mut vtype = REG_VALUE_TYPE::default();
    let mut size: u32 = 0;
    unsafe {
        if RegQueryValueExW(hkey, name_ptr, None, Some(&mut vtype), None, Some(&mut size)).is_err()
            || size == 0
        {
            return None;
        }
        if vtype != REG_SZ && vtype != REG_EXPAND_SZ {
            return None;
        }
        let mut buf = vec![0u16; (size as usize + 1) / 2];
        if RegQueryValueExW(
            hkey,
            name_ptr,
            None,
            Some(&mut vtype),
            Some(buf.as_mut_ptr() as *mut u8),
            Some(&mut size),
        )
        .is_err()
        {
            return None;
        }
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let s = String::from_utf16_lossy(&buf[..len]).trim().to_string();
        if s.is_empty() { None } else { Some(s) }
    }
}

fn reg_read_binary(hkey: HKEY, value_name: &str) -> Option<Vec<u8>> {
    let name_wide: Vec<u16> = value_name.encode_utf16().chain(Some(0)).collect();
    let name_ptr = PCWSTR(name_wide.as_ptr());
    let mut vtype = REG_VALUE_TYPE::default();
    let mut size: u32 = 0;
    unsafe {
        if RegQueryValueExW(hkey, name_ptr, None, Some(&mut vtype), None, Some(&mut size)).is_err()
            || vtype != REG_BINARY
            || size == 0
        {
            return None;
        }
        let mut buf = vec![0u8; size as usize];
        if RegQueryValueExW(
            hkey,
            name_ptr,
            None,
            Some(&mut vtype),
            Some(buf.as_mut_ptr()),
            Some(&mut size),
        )
        .is_err()
        {
            return None;
        }
        Some(buf)
    }
}

fn reg_value_exists(hkey: HKEY, value_name: &str) -> bool {
    let name_wide: Vec<u16> = value_name.encode_utf16().chain(Some(0)).collect();
    let mut vtype = REG_VALUE_TYPE::default();
    let mut size: u32 = 0;
    unsafe {
        RegQueryValueExW(
            hkey,
            PCWSTR(name_wide.as_ptr()),
            None,
            Some(&mut vtype),
            None,
            Some(&mut size),
        )
        .is_ok()
    }
}

fn resolve_shell_new_file(raw: &str) -> Option<PathBuf> {
    let direct = PathBuf::from(raw);
    if direct.is_file() {
        return Some(direct);
    }
    let sys_root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".to_string());
    let fallback = PathBuf::from(sys_root).join("ShellNew").join(raw);
    if fallback.is_file() {
        return Some(fallback);
    }
    None
}

/// Dynamically builds the Windows 11 Explorer "+ New" menu from installed applications via
/// `HKCR\.<ext>\ShellNew` (and `HKCR\.<ext>\<ProgId>\ShellNew`), plus Windows built-ins.
pub fn discover_new_templates() -> Vec<NewTemplate> {
    use std::collections::HashSet;

    // Minimal valid 1x1 24-bit BMP (58 bytes)
    let bmp_1x1: Vec<u8> = vec![
        0x42, 0x4D, 0x3A, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x36, 0x00, 0x00, 0x00,
        0x28, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x00,
        0x18, 0x00, 0x00, 0x00, 0x00, 0x00, 0x04, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0xFF, 0xFF, 0xFF, 0x00,
    ];
    // Minimal valid empty ZIP archive (22-byte End of Central Directory record)
    let empty_zip: Vec<u8> = vec![
        0x50, 0x4B, 0x05, 0x06, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    ];

    let mut head = vec![
        NewTemplate {
            label: "Folder".into(),
            icon_key: "__DIR__".into(),
            kind: NewTemplateKind::Folder,
        },
        NewTemplate {
            label: "Shortcut".into(),
            icon_key: ".lnk".into(),
            kind: NewTemplateKind::Shortcut,
        },
    ];

    let mut seen_exts: HashSet<String> = HashSet::new();
    let mut dynamic: Vec<NewTemplate> = Vec::new();
    let skip_exts = [".lnk", ".library-ms", ".contact", ".search-ms", ".url"];

    let mut index: u32 = 0;
    let mut name_buf = [0u16; 256];
    loop {
        let mut name_len = name_buf.len() as u32;
        let status = unsafe {
            RegEnumKeyExW(
                HKEY_CLASSES_ROOT,
                index,
                Some(PWSTR(name_buf.as_mut_ptr())),
                &mut name_len,
                None,
                None,
                None,
                None,
            )
        };
        index += 1;
        if status.is_err() {
            break;
        }
        let ext = String::from_utf16_lossy(&name_buf[..name_len as usize]);
        if !ext.starts_with('.') {
            continue;
        }
        let ext_lower = ext.to_ascii_lowercase();
        if skip_exts.contains(&ext_lower.as_str()) || seen_exts.contains(&ext_lower) {
            continue;
        }

        let Some(ext_key) = reg_open_read(HKEY_CLASSES_ROOT, &ext) else {
            continue;
        };
        let prog_id = reg_read_string(ext_key, None).unwrap_or_default();
        unsafe {
            let _ = RegCloseKey(ext_key);
        }

        let sn_key = reg_open_read(HKEY_CLASSES_ROOT, &format!("{}\\ShellNew", ext)).or_else(|| {
            if !prog_id.is_empty() {
                reg_open_read(HKEY_CLASSES_ROOT, &format!("{}\\{}\\ShellNew", ext, prog_id))
            } else {
                None
            }
        });
        let Some(sn) = sn_key else {
            continue;
        };

        let tpl_kind_opt = if let Some(fname) = reg_read_string(sn, Some("FileName")) {
            resolve_shell_new_file(&fname).map(|template_path| (template_path, true))
        } else {
            None
        };

        let friendly = if !prog_id.is_empty() {
            reg_open_read(HKEY_CLASSES_ROOT, &prog_id).and_then(|pk| {
                let s = reg_read_string(pk, None);
                unsafe {
                    let _ = RegCloseKey(pk);
                }
                s
            })
        } else {
            None
        }
        .unwrap_or_else(|| describe_file_type(&format!("file{}", ext_lower), false).0);

        let kind_opt = if let Some((template_path, _)) = tpl_kind_opt {
            Some(NewTemplateKind::CopyFile {
                default_stem: format!("New {}", friendly),
                ext: ext_lower.clone(),
                template_path,
            })
        } else if let Some(data) = reg_read_binary(sn, "Data") {
            Some(NewTemplateKind::Bytes {
                default_stem: format!("New {}", friendly),
                ext: ext_lower.clone(),
                content: data,
            })
        } else if reg_value_exists(sn, "NullFile") {
            Some(NewTemplateKind::Bytes {
                default_stem: format!("New {}", friendly),
                ext: ext_lower.clone(),
                content: Vec::new(),
            })
        } else {
            None
        };

        unsafe {
            let _ = RegCloseKey(sn);
        }

        if let Some(kind) = kind_opt {
            if !friendly.is_empty() {
                seen_exts.insert(ext_lower.clone());
                dynamic.push(NewTemplate {
                    label: friendly,
                    icon_key: ext_lower,
                    kind,
                });
            }
        }
    }

    // Ensure core Windows 11 built-ins are always available even if not registered under HKCR ShellNew
    for (ext, label, stem, bytes) in [
        (".txt", "Text Document", "New Text Document", Vec::new()),
        (".bmp", "Bitmap Image", "New Bitmap Image", bmp_1x1),
        (".zip", "Compressed (zipped) Folder", "New Compressed (zipped) Folder", empty_zip),
    ] {
        if !seen_exts.contains(ext) {
            seen_exts.insert(ext.to_string());
            dynamic.push(NewTemplate {
                label: label.to_string(),
                icon_key: ext.to_string(),
                kind: NewTemplateKind::Bytes {
                    default_stem: stem.to_string(),
                    ext: ext.to_string(),
                    content: bytes,
                },
            });
        }
    }

    dynamic.sort_by(|a, b| a.label.to_ascii_lowercase().cmp(&b.label.to_ascii_lowercase()));
    head.extend(dynamic);
    head
}

pub fn create_new_folder(parent: &Path) -> io::Result<PathBuf> {
    let mut candidate = parent.join("New folder");
    let mut n = 2usize;
    while candidate.exists() {
        candidate = parent.join(format!("New folder ({})", n));
        n += 1;
    }
    fs::create_dir(&candidate)?;
    Ok(candidate)
}

pub fn create_new_text_file(parent: &Path) -> io::Result<PathBuf> {
    create_unique_file(parent, "New Text Document", ".txt", b"")
}

pub fn create_unique_file(parent: &Path, stem: &str, ext: &str, content: &[u8]) -> io::Result<PathBuf> {
    let mut candidate = parent.join(format!("{}{}", stem, ext));
    let mut n = 2usize;
    while candidate.exists() {
        candidate = parent.join(format!("{} ({}){}", stem, n, ext));
        n += 1;
    }
    fs::write(&candidate, content)?;
    Ok(candidate)
}

pub fn create_from_template(parent: &Path, template: &NewTemplate) -> io::Result<Option<PathBuf>> {
    match &template.kind {
        NewTemplateKind::Folder => create_new_folder(parent).map(Some),
        NewTemplateKind::Shortcut => Ok(None), // handled via Shell wizard
        NewTemplateKind::Bytes {
            default_stem,
            ext,
            content,
        } => create_unique_file(parent, default_stem, ext, content).map(Some),
        NewTemplateKind::CopyFile {
            default_stem,
            ext,
            template_path,
        } => {
            let mut candidate = parent.join(format!("{}{}", default_stem, ext));
            let mut n = 2usize;
            while candidate.exists() {
                candidate = parent.join(format!("{} ({}){}", default_stem, n, ext));
                n += 1;
            }
            fs::copy(template_path, &candidate)?;
            Ok(Some(candidate))
        }
    }
}

pub fn rename_path(path: &Path, new_name: &str) -> io::Result<PathBuf> {
    let trimmed = new_name.trim();
    if trimmed.is_empty() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "Empty name"));
    }
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "No parent directory"))?;
    let dest = parent.join(trimmed);
    if dest != path {
        fs::rename(path, &dest)?;
    }
    Ok(dest)
}

/// Converts a location into clickable breadcrumb segments.
pub fn path_breadcrumbs(loc: &Location) -> Vec<(String, Location)> {
    match loc {
        Location::Home => vec![(t("Home").to_string(), Location::Home)],
        Location::Gallery => vec![(t("Gallery").to_string(), Location::Gallery)],
        Location::ThisPc => vec![(t("This PC").to_string(), Location::ThisPc)],
        Location::Network => vec![(t("Network").to_string(), Location::Network)],
        Location::NetworkHost(host) => vec![
            (t("Network").to_string(), Location::Network),
            (host.clone(), Location::NetworkHost(host.clone())),
        ],
        Location::Tag(id) => vec![(t("Tags").to_string(), Location::Tag(*id))],
        Location::ShellFolder { display_name, trail, .. } => {
            if display_name == t("Recycle Bin") {
                return vec![(display_name.clone(), loc.clone())];
            }
            let mut segs = vec![(t("This PC").to_string(), Location::ThisPc)];
            for i in 0..trail.len() {
                let sub_trail = trail[..=i].to_vec();
                let (name, pidl_bytes) = trail[i].clone();
                segs.push((
                    name,
                    Location::ShellFolder {
                        display_name: trail[i].0.clone(),
                        pidl_bytes,
                        trail: sub_trail,
                    },
                ));
            }
            segs
        }
        Location::Directory(path) => {
            if let Some((host, rest)) = split_unc_path(path) {
                let mut segs = vec![
                    (t("Network").to_string(), Location::Network),
                    (host.clone(), Location::NetworkHost(host.clone())),
                ];
                let mut acc = format!("\\\\{}", host);
                for seg in rest {
                    acc.push('\\');
                    acc.push_str(&seg);
                    segs.push((seg, Location::Directory(PathBuf::from(&acc))));
                }
                return segs;
            }
            let mut segs = vec![(t("This PC").to_string(), Location::ThisPc)];
            let s = path.to_string_lossy();
            let cleaned = s.trim_end_matches('\\');
            let parts: Vec<&str> = cleaned.split('\\').filter(|p| !p.is_empty()).collect();
            let mut acc = String::new();
            for (i, part) in parts.iter().enumerate() {
                if i == 0 && part.ends_with(':') {
                    acc = format!("{}\\", part);
                    segs.push((format!("({})", part), Location::Directory(PathBuf::from(&acc))));
                } else {
                    if !acc.ends_with('\\') {
                        acc.push('\\');
                    }
                    acc.push_str(part);
                    segs.push((t_folder_name(part), Location::Directory(PathBuf::from(&acc))));
                }
            }
            segs
        }
    }
}
