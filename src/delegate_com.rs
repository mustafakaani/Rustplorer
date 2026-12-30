use std::ffi::c_void;
use std::sync::Mutex;

use windows::core::{implement, GUID, IUnknown, Interface, PCWSTR, Ref, Result as WinResult};
use windows::Win32::Foundation::{CLASS_E_NOAGGREGATION, E_NOTIMPL, HWND, LPARAM, POINT, WPARAM};
use windows::Win32::System::Com::StructuredStorage::IPropertyBag;
use windows::Win32::System::Com::{
    CoRegisterClassObject, CoRevokeClassObject, CoTaskMemFree, IClassFactory, IClassFactory_Impl,
    CLSCTX_LOCAL_SERVER, REGCLS_MULTIPLEUSE,
};
use windows::Win32::UI::Shell::{
    IExecuteCommand, IExecuteCommand_Impl, IInitializeCommand, IInitializeCommand_Impl,
    IObjectWithSelection, IObjectWithSelection_Impl, IShellItemArray,
    SIGDN_DESKTOPABSOLUTEPARSING, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

/// Unique COM CLSID for Rustplorer's `DelegateExecute` LocalServer32 handler.
pub const CLSID_RUSTPLORER_DELEGATE: GUID = GUID::from_u128(0x8a4e6f10_7c2b_4f31_9b45_2e8c7d1a90f3);

/// Posted to the main Rustplorer window when `explorer.exe` opens a folder via COM `DelegateExecute`.
/// Zero `CreateProcess` is invoked, so Windows never displays the `IDC_APPSTARTING` busy spinner.
pub const WM_DELEGATE_OPEN: u32 = WM_APP + 18;

#[implement(IExecuteCommand, IObjectWithSelection, IInitializeCommand)]
struct DelegateCommand {
    hwnd: HWND,
    selected_path: Mutex<Option<String>>,
}

impl IObjectWithSelection_Impl for DelegateCommand_Impl {
    fn SetSelection(&self, psia: Ref<IShellItemArray>) -> WinResult<()> {
        if let Some(arr) = psia.as_ref() {
            unsafe {
                if let Ok(item) = arr.GetItemAt(0) {
                    let pwstr = item
                        .GetDisplayName(SIGDN_FILESYSPATH)
                        .or_else(|_| item.GetDisplayName(SIGDN_DESKTOPABSOLUTEPARSING));
                    if let Ok(raw) = pwstr {
                        if !raw.is_null() {
                            if let Ok(s) = raw.to_string() {
                                if let Ok(mut g) = self.selected_path.lock() {
                                    *g = Some(s);
                                }
                            }
                            CoTaskMemFree(Some(raw.0 as *const c_void));
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn GetSelection(&self, _riid: *const GUID, _ppv: *mut *mut c_void) -> WinResult<()> {
        Err(E_NOTIMPL.into())
    }
}

impl IInitializeCommand_Impl for DelegateCommand_Impl {
    fn Initialize(&self, _pszcommandname: &PCWSTR, _ppb: Ref<IPropertyBag>) -> WinResult<()> {
        Ok(())
    }
}

impl IExecuteCommand_Impl for DelegateCommand_Impl {
    fn SetKeyState(&self, _grfkeystate: u32) -> WinResult<()> {
        Ok(())
    }

    fn SetParameters(&self, _pszparameters: &PCWSTR) -> WinResult<()> {
        Ok(())
    }

    fn SetPosition(&self, _pt: &POINT) -> WinResult<()> {
        Ok(())
    }

    fn SetShowWindow(&self, _nshow: i32) -> WinResult<()> {
        Ok(())
    }

    fn SetNoShowUI(&self, _fnoshowui: windows::core::BOOL) -> WinResult<()> {
        Ok(())
    }

    fn SetDirectory(&self, _pszdirectory: &PCWSTR) -> WinResult<()> {
        Ok(())
    }

    fn Execute(&self) -> WinResult<()> {
        let path = self
            .selected_path
            .lock()
            .ok()
            .and_then(|mut g| g.take())
            .unwrap_or_default();
        let boxed = Box::into_raw(Box::new(path));
        unsafe {
            if PostMessageW(
                Some(self.hwnd),
                WM_DELEGATE_OPEN,
                WPARAM(0),
                LPARAM(boxed as isize),
            )
            .is_err()
            {
                drop(Box::from_raw(boxed));
            }
        }
        Ok(())
    }
}

#[implement(IClassFactory)]
struct DelegateClassFactory {
    hwnd: HWND,
}

impl IClassFactory_Impl for DelegateClassFactory_Impl {
    fn CreateInstance(
        &self,
        punkouter: Ref<IUnknown>,
        riid: *const GUID,
        ppvobject: *mut *mut c_void,
    ) -> WinResult<()> {
        if punkouter.is_some() {
            return Err(CLASS_E_NOAGGREGATION.into());
        }
        let cmd: IUnknown = DelegateCommand {
            hwnd: self.hwnd,
            selected_path: Mutex::new(None),
        }
        .into();
        unsafe { cmd.query(riid, ppvobject).ok() }
    }

    fn LockServer(&self, _flock: windows::core::BOOL) -> WinResult<()> {
        Ok(())
    }
}

/// Registers Rustplorer's `DelegateExecute` COM class factory for the current running process.
pub fn register_delegate_server(hwnd: HWND) -> Option<u32> {
    let factory: IUnknown = DelegateClassFactory { hwnd }.into();
    unsafe {
        CoRegisterClassObject(
            &CLSID_RUSTPLORER_DELEGATE,
            &factory,
            CLSCTX_LOCAL_SERVER,
            REGCLS_MULTIPLEUSE,
        )
        .ok()
    }
}

/// Unregisters the COM class factory cleanly on exit.
pub fn revoke_delegate_server(cookie: Option<u32>) {
    if let Some(c) = cookie {
        unsafe {
            let _ = CoRevokeClassObject(c);
        }
    }
}
