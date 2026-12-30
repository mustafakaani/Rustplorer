use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[cfg(windows)]
mod win_icon {
    use std::ffi::c_void;
    use std::ptr;

    const LOAD_LIBRARY_AS_DATAFILE: u32 = 0x0000_0002;
    const RT_ICON: usize = 3;
    const RT_GROUP_ICON: usize = 14;

    #[link(name = "kernel32")]
    extern "system" {
        fn LoadLibraryExW(name: *const u16, hfile: *mut c_void, flags: u32) -> *mut c_void;
        fn FreeLibrary(hmod: *mut c_void) -> i32;
        fn EnumResourceNamesW(
            hmod: *mut c_void,
            res_type: *const u16,
            callback: extern "system" fn(*mut c_void, *const u16, *const u16, isize) -> i32,
            param: isize,
        ) -> i32;
        fn FindResourceW(hmod: *mut c_void, name: *const u16, res_type: *const u16) -> *mut c_void;
        fn SizeofResource(hmod: *mut c_void, hres: *mut c_void) -> u32;
        fn LoadResource(hmod: *mut c_void, hres: *mut c_void) -> *mut c_void;
        fn LockResource(hglob: *mut c_void) -> *const u8;
    }

    extern "system" fn enum_first_group(
        _hmod: *mut c_void,
        _res_type: *const u16,
        name: *const u16,
        param: isize,
    ) -> i32 {
        unsafe {
            let out = &mut *(param as *mut usize);
            if *out == 0 {
                *out = name as usize;
                return 0; // stop after first icon group (main Explorer icon)
            }
        }
        1
    }

    unsafe fn read_res_bytes(
        hmod: *mut c_void,
        res_type: usize,
        name: *const u16,
    ) -> Option<Vec<u8>> {
        let hres = FindResourceW(hmod, name, res_type as *const u16);
        if hres.is_null() {
            return None;
        }
        let sz = SizeofResource(hmod, hres) as usize;
        if sz == 0 {
            return None;
        }
        let hglob = LoadResource(hmod, hres);
        if hglob.is_null() {
            return None;
        }
        let ptr = LockResource(hglob);
        if ptr.is_null() {
            return None;
        }
        Some(std::slice::from_raw_parts(ptr, sz).to_vec())
    }

    /// Extracts the primary multi-resolution icon group from `C:\Windows\explorer.exe`
    /// and writes a valid `.ico` file (zero copyrighted icon assets bundled in repo).
    pub fn extract_explorer_ico() -> Option<Vec<u8>> {
        let path: Vec<u16> = r"C:\Windows\explorer.exe"
            .encode_utf16()
            .chain(Some(0))
            .collect();
        unsafe {
            let hmod = LoadLibraryExW(path.as_ptr(), ptr::null_mut(), LOAD_LIBRARY_AS_DATAFILE);
            if hmod.is_null() {
                return None;
            }
            let mut first_group: usize = 0;
            EnumResourceNamesW(
                hmod,
                RT_GROUP_ICON as *const u16,
                enum_first_group,
                (&mut first_group as *mut usize) as isize,
            );
            if first_group == 0 {
                FreeLibrary(hmod);
                return None;
            }

            let Some(grp) = read_res_bytes(hmod, RT_GROUP_ICON, first_group as *const u16) else {
                FreeLibrary(hmod);
                return None;
            };
            if grp.len() < 6 {
                FreeLibrary(hmod);
                return None;
            }
            let count = u16::from_le_bytes([grp[4], grp[5]]) as usize;
            if grp.len() < 6 + count * 14 {
                FreeLibrary(hmod);
                return None;
            }

            let mut entries: Vec<([u8; 12], Vec<u8>)> = Vec::with_capacity(count);
            for i in 0..count {
                let off = 6 + i * 14;
                let mut hdr = [0u8; 12];
                hdr.copy_from_slice(&grp[off..off + 12]);
                let id = u16::from_le_bytes([grp[off + 12], grp[off + 13]]) as usize;
                if let Some(img) = read_res_bytes(hmod, RT_ICON, id as *const u16) {
                    entries.push((hdr, img));
                }
            }
            FreeLibrary(hmod);

            if entries.is_empty() {
                return None;
            }

            // Assemble standard .ICO file: ICONDIR (6B) + ICONDIRENTRY[] (16B each) + image payloads
            let mut ico = Vec::new();
            ico.extend_from_slice(&0u16.to_le_bytes()); // reserved
            ico.extend_from_slice(&1u16.to_le_bytes()); // type = 1 (icon)
            ico.extend_from_slice(&(entries.len() as u16).to_le_bytes());

            let mut data_offset = (6 + entries.len() * 16) as u32;
            for (hdr, img) in &entries {
                ico.extend_from_slice(hdr);
                ico.extend_from_slice(&data_offset.to_le_bytes());
                data_offset = data_offset.saturating_add(img.len() as u32);
            }
            for (_hdr, img) in &entries {
                ico.extend_from_slice(img);
            }
            Some(ico)
        }
    }
}

fn find_rc_exe() -> Option<PathBuf> {
    let bin_root = Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
    let rd = fs::read_dir(bin_root).ok()?;
    let mut candidates: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path().join("x64").join("rc.exe"))
        .filter(|p| p.is_file())
        .collect();
    candidates.sort();
    candidates.pop()
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");

    #[cfg(windows)]
    {
        let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR missing"));
        let Some(ico_bytes) = win_icon::extract_explorer_ico() else {
            println!("cargo:warning=Could not extract icon from C:\\Windows\\explorer.exe");
            return;
        };
        let ico_path = out_dir.join("app.ico");
        if fs::write(&ico_path, ico_bytes).is_err() {
            println!("cargo:warning=Failed to write app.ico");
            return;
        }

        let rc_path = out_dir.join("app.rc");
        let res_path = out_dir.join("app.res");
        let rc_content = "1 ICON \"app.ico\"\n";
        if fs::write(&rc_path, rc_content).is_err() {
            println!("cargo:warning=Failed to write app.rc");
            return;
        }

        let Some(rc_exe) = find_rc_exe() else {
            println!("cargo:warning=Windows SDK rc.exe not found; skipping embedded EXE icon");
            return;
        };

        let status = Command::new(&rc_exe)
            .args([
                "/nologo",
                "/fo",
                &res_path.to_string_lossy(),
                &rc_path.to_string_lossy(),
            ])
            .current_dir(&out_dir)
            .status();

        match status {
            Ok(s) if s.success() && res_path.is_file() => {
                println!("cargo:rustc-link-arg={}", res_path.display());
            }
            _ => {
                println!("cargo:warning=rc.exe failed to compile app.rc");
            }
        }
    }
}
