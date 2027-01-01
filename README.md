# Rustplorer

**Ultra-lightweight, native Windows 11 File Explorer replacement written 100% in pure Rust.**

![Version](https://img.shields.io/badge/version-v1.0.1-0078D4?style=flat-square)
![Platform](https://img.shields.io/badge/platform-Windows%2011-0078D4?style=flat-square&logo=windows11)
![Language](https://img.shields.io/badge/language-Rust-DEA584?style=flat-square&logo=rust)
![License](https://img.shields.io/badge/license-MIT-green?style=flat-square)

Rustplorer is built from the ground up with **`windows-rs`**, **Direct3D 11**, **Direct2D**, **DirectWrite**, **DirectComposition**, and **DWM Acrylic**—with **zero** WinUI 3, XAML, WebView2, Tauri, or Electron overhead. It pairs a pixel-accurate Windows 11 Fluent Design interface with a native COM **`DelegateExecute`** (`IExecuteCommand`) handler for instant, zero-spinner folder opening.

---

## Screenshots

### Home & Quick Access
![Rustplorer Home view](assets/screenshot-home.png)

### This PC & Drives
![Rustplorer This PC view](assets/screenshot-thispc.png)

---

## Why Rustplorer?

Modern Windows 11 File Explorer relies on heavy WinUI/XAML islands and WebView-era layers. Rustplorer replaces the file-browsing window directly with native Win32 + hardware-accelerated Direct2D rendering and leaves your desktop and taskbar untouched.

- **Single self-contained executable:** `~1.0 MB` (`1,024 KB`) release binary (stripped, LTO).
- **Zero cursor busy spinner:** Uses a registered COM `DelegateExecute` (`CLSID {8A4E6F10-7C2B-4F31-9B45-2E8C7D1A90F3}`) local server instead of spawning a new process on every folder click.
- **No copyrighted assets bundled:** System icons are extracted dynamically from your own local Windows installation at build time (`build.rs`) and runtime (Shell APIs).
- **Reversible HKCU-only integration:** Setting or restoring the default Explorer never touches `HKLM` or system files.

---

## Performance Benchmark

Measured live on the same folders (`Videos` and `Documents`) comparing **stock Windows 11 File Explorer (window-only delta — excluding desktop/taskbar shell baseline)** against **Rustplorer (entire standalone process with COM `DelegateExecute`)**:

| Metric | Windows 11 Explorer *(window delta)* | Rustplorer *(full process)* | Difference |
| :--- | :---: | :---: | :---: |
| **1st folder open** | `466 ms` | **`50 ms`** | **~9.3× faster** |
| **2nd folder open (warm / new tab)** | `397 ms` | **`17 ms`** | **~23.4× faster** |
| **Cold start** *(no standby)* | `466 ms` | **`353–441 ms`** | **~1.1–1.3× faster** |
| **Private RAM** | `164.59 MB` | **`63.40 MB`** | **61.5% less (~2.6× lighter)** |
| **Working Set RAM** | `199.22 MB` | **`65.68 MB`** | **67.0% less (~3.0× lighter)** |
| **Handles** | `2,487` | **`649`** | **~3.8× fewer** |
| **Threads** | `86` | **`30`** | **~2.9× fewer** |
| **Binary size** | `3,341 KB` *(+ WinUI/XAML DLLs)* | **`1,024 KB`** *(single EXE)* | **~3.3× smaller** |
| **Busy cursor spinner** | `0 ms` | **`0 ms`** | **Equal (none)** |

> **Transparency note:** When set as the default Explorer, Rustplorer runs silently in warm standby (`--background`) at login, holding `~63–65 MB` RAM with `0%` idle CPU and stopping directory watchers when hidden so removable drives are never locked. You can fully exit standby anytime from the menu (`••• → Quit completely`).

---

## Features

- **Fluent Design & DWM Materials:** Borderless custom tab bar, rounded corners, automatic Dark/Light mode tracking, DWM Acrylic (`DWMSBT_TRANSIENTWINDOW`) menus & popups, and crisp DirectWrite `Segoe UI Variable` + `Segoe Fluent Icons` typography.
- **Tabs & Dual Pane:** Browser-style draggable tabs and side-by-side **Dual Pane** mode.
- **Quick Look Preview:** Instant preview overlay for images, thumbnails, and text/code files.
- **Live Directory Watcher:** Automatically reflects created, modified, renamed, or deleted files in real time (`FindFirstChangeNotificationW`).
- **Deep & Flexible Search:** Case- and diacritic-insensitive search (`İ/I/ı/i` folding), recursive subfolder search, optional **Everything (`es.exe`)** integration, and a wide parent-folder path column.
- **Rich Media Metadata:** Displays image dimensions (`W × H`), video resolution, and frame rate (`fps`) directly in Details view via Windows Property System with WIC fallback.
- **Power-User Developer Tools:**
  - Single-pass Windows CNG (`BCrypt`) file hashing (**MD5 / SHA-1 / SHA-256**, click-to-copy)
  - Async iterative **folder size** calculation
  - Live **Git branch** badge in the status bar
  - **Open in Terminal** and **Open in VS Code** context menu shortcuts
- **Full Windows Shell Integration:**
  - Native Windows 11 **Share** flyout (`IDataTransferManagerInterop`)
  - Custom Fluent right-click context menu with **Open with...** (`SHOpenWithDialog`), **Show more options** (full `IContextMenu` shell extensions), and ZIP compress/extract
  - Automatic **Cloud Storage provider detection** (Google Drive, Dropbox, iCloud Drive, Nextcloud, etc.) alongside OneDrive using native Explorer registry keys & Shell icons
  - **macOS-style customizable color tags** below Network (8-color palette, 4 default vertical tags with editable names + `+ Add tag` color picker popup, click to filter, right-click to rename/recolor/remove, only added tags shown in file right-click menus, persisted to `%LOCALAPPDATA%\Rustplorer\tags.txt`)
  - Seamless **Taskbar pinned Explorer slot takeover** (`AppUserModelID` binding, zero duplicate icon), **Jump List pinned folder** routing, and automatic **Windows Quick Access pinned folder migration**
  - Expandable drive/folder tree in the navigation pane, persistent **Favorites**, drive **Format...** (`SHFormatDrive`), safe USB **Eject**, and Gallery/Network views
  - Drag-and-drop (`IDropTarget` / `IDropSource`), inline rename, and scroll-wheel icon zoom
  - **Per-folder remembered view mode:** Each folder individually remembers your chosen icon size / layout (persisted across restarts in `%LOCALAPPDATA%\Rustplorer\folder_views.txt`, including special Unicode folder names)
  - **GitHub Auto-Updater & In-App Restore:** Automatically checks for newer releases once on initial background startup (or anytime from the bottom-right update button), prompts with a Fluent 2 dialog, and restarts visibly when updated. You can also revert to stock Windows 11 File Explorer anytime with one click via the bottom-right **`×`** button—no separate restore script required.
- **Automatic System Language:** Automatically matches Windows display language (**English** and **Turkish** built in), with optional `RUSTPLORER_LANG=en` or `RUSTPLORER_LANG=tr` environment variable override.

---

## Installation & Default Explorer Setup

1. Download **`Rustplorer-v1.0.1-win64.zip`** from the [Releases](https://github.com/mustafakaani/Rustplorer/releases) page and extract it anywhere (even a temporary folder).
2. Run **`Rustplorer.exe`** directly to try it in standalone mode.
3. *(Optional)* Double-click **`Set_Default_Explorer.bat`** to **install `Rustplorer.exe` cleanly into `%LOCALAPPDATA%\Rustplorer\app`** (so you can safely delete both the `.zip` and the extracted folder afterwards!), register it as your default folder handler via HKCU COM `DelegateExecute`, take over the **pinned Taskbar File Explorer slot** (zero duplicate icon), route **Jump List pinned folders** and **`Win+E`** directly to Rustplorer, **migrate all your Windows Quick Access pinned folders**, **seamlessly close any open Windows Explorer window and reopen Rustplorer in the exact same folder**, and enable warm-standby autostart at sign-in.
4. To revert folders, Jump Lists, the Taskbar slot, and **`Win+E`** back to stock Windows 11 File Explorer at any time, simply click the **`×` (Restore Windows Explorer)** button in the bottom-right status bar right next to the **Check for updates** button. It restores stock Explorer and **automatically deletes `%LOCALAPPDATA%\Rustplorer\app`** cleanly!

> In this source repository, `Set_Default_Explorer.bat` and `set-default-explorer.ps1` are stored under `scripts/`. When packaging a release, place `Set_Default_Explorer.bat` next to `Rustplorer.exe` (keeping `scripts/set-default-explorer.ps1` inside `scripts/`).

---

## Building from Source

### Prerequisites
- Windows 10/11 (x64)
- Rust toolchain (`x86_64-pc-windows-msvc`)
- Visual Studio Build Tools with **Windows 10/11 SDK** (`rc.exe` is used automatically by `build.rs` to embed the EXE icon extracted from `C:\Windows\explorer.exe`)

### Build
```powershell
git clone https://github.com/mustafakaani/Rustplorer.git
cd Rustplorer
cargo build --release
```

The optimized single-file binary is emitted at `target\release\Rustplorer.exe`.

To launch with a specific UI language regardless of your Windows display language:
```powershell
$env:RUSTPLORER_LANG = "en" # or "tr"
.\target\release\Rustplorer.exe
```

---

## Project Architecture

```text
├── build.rs                 # Extracts multi-res icon from local explorer.exe & links via rc.exe
├── scripts/                 # HKCU COM DelegateExecute installer & restore scripts
└── src/
    ├── main.rs              # Entry point, CLI argument parsing, single-instance IPC
    ├── delegate_com.rs      # COM IExecuteCommand / IClassFactory DelegateExecute local server
    ├── window.rs            # Win32 window proc, tabs, input, shortcuts, standby lifecycle
    ├── renderer.rs          # D3D11 + DXGI flip-model swapchain + DirectComposition + Direct2D
    ├── dwm.rs               # DWM Acrylic, rounded corners, dark/light theme integration
    ├── ui_components.rs     # Fluent controls, layout engine, Details/Grid/Gallery/Dual Pane UI
    ├── context_menu.rs      # Custom Acrylic context menu & quick-action strip
    ├── shell_integration.rs # Icons, thumbnails, IContextMenu, Share, Format, Eject, Drag&Drop
    ├── fs_engine.rs         # Directory listing, media metadata, search folding, favorites, ops
    ├── background.rs        # DirWatcher, async deep/Everything search, CNG hashing, folder size
    └── i18n.rs              # System UI language detection + RUSTPLORER_LANG override
```

---

## License & Legal Notice

This project is licensed under the **[MIT License](LICENSE)**.

### Trademarks & System Assets Notice
Rustplorer is an independent, community-built open-source project and is **not** affiliated with, endorsed by, or sponsored by Microsoft Corporation. "Windows", "Windows 11", and "File Explorer" are trademarks of Microsoft Corporation.

**Zero copyrighted Microsoft binaries, artwork, or icons are stored or distributed in this repository.** At build time (`build.rs`) and at runtime (via standard Windows Shell APIs), Rustplorer extracts icons directly from the user's own licensed Windows installation on their local machine.
