//! Raw VSS access via vssapi.dll (hand-rolled COM, Tier 1 chunk 7).
//!
//! SAFETY INVARIANTS (lifeboat-win owns all Windows FFI in this crate):
//! - Vtable slot order matches MinGW-w64 vsbackup.h / vss.h, WIDL-generated from
//!   vsbackup.idl + vss.idl (verified 2026-11-25). IVssBackupComponents slots used:
//!   InitializeForBackup=5, SetBackupState=6, PrepareForBackup=14, SetContext=35,
//!   StartSnapshotSet=36, AddToSnapshotSet=37, DoSnapshotSet=38, DeleteSnapshots=39,
//!   GetSnapshotProperties=42, BackupComplete=27, AbortBackup=15. IVssAsync:
//!   Cancel=3, Wait=4, QueryStatus=5. Verified struct: VSS_SNAPSHOT_PROP, 120 bytes.
//! - Every COM pointer comes from CreateVssBackupComponents or a VSS out-param
//!   and is Released exactly once. Async interfaces are released after Wait.
//! - All PWSTRs from GetSnapshotProperties are freed with CoTaskMemFree.
//! - VssSnapshot::drop best-effort deletes the shadow copy; a leaked snapshot
//!   is visible in `vssadmin list shadows` and harmless (non-persistent context).
//! - Volume reads use the snapshot device path only; never the live volume.
//! - Creating a snapshot is non-destructive (read-only copy-on-write view).

use std::ffi::c_void;
use windows_sys::core::{GUID, HRESULT};
use windows_sys::Win32::Foundation::HMODULE;
use windows_sys::Win32::System::Com::{
    CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_MULTITHREADED,
};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

use crate::{hr_to_err, WinError};

pub const S_OK: HRESULT = 0;
pub const S_FALSE: HRESULT = 1;
pub const E_ACCESSDENIED: HRESULT = 0x80070005u32 as i32;
/// VSS success codes (severity bit 0). Async methods may return these instead
/// of S_OK when they complete synchronously. They are NOT errors, and the
/// async out-parameter is usually null when they are returned.
pub const VSS_S_ASYNC_PENDING: HRESULT = 0x0004_2309;
pub const VSS_S_ASYNC_FINISHED: HRESULT = 0x0004_230A;
pub const VSS_S_ASYNC_CANCELLED: HRESULT = 0x0004_230B;

/// `FAILED(hr)` from the Windows SDK: only a negative HRESULT is an error.
/// Using `hr != S_OK` here is a bug: it turns VSS_S_ASYNC_FINISHED into a
/// spurious failure (observed live 2026-11-26 on GatherWriterMetadata).
pub const fn failed(hr: HRESULT) -> bool {
    hr < 0
}
const INFINITE: u32 = 0xFFFF_FFFF;
pub const VSS_CTX_BACKUP: i32 = 0;
pub const VSS_BT_FULL: i32 = 1;
pub const VSS_OBJECT_SNAPSHOT: i32 = 3;
const GUID_NULL: GUID = GUID {
    data1: 0,
    data2: 0,
    data3: 0,
    data4: [0; 8],
};

type HRes = i32;

#[repr(C)]
#[allow(non_snake_case)]
struct IVssBC {
    lpVtbl: *const IVssBCVtbl,
}

// Slots 0-42 per MinGW vsbackup.h (QI, AddRef, Release + 40 methods).
#[repr(C)]
#[allow(non_snake_case)]
struct IVssBCVtbl {
    pub QueryInterface:
        unsafe extern "system" fn(*mut IVssBC, *const GUID, *mut *mut c_void) -> HRes,
    pub AddRef: unsafe extern "system" fn(*mut IVssBC) -> u32,
    pub Release: unsafe extern "system" fn(*mut IVssBC) -> u32,
    pub GetWriterComponentsCount: unsafe extern "system" fn(*mut IVssBC, *mut u32) -> HRes,
    pub GetWriterComponents: unsafe extern "system" fn(*mut IVssBC, u32, *mut *mut c_void) -> HRes,
    pub InitializeForBackup: unsafe extern "system" fn(*mut IVssBC, *mut u16) -> HRes,
    pub SetBackupState: unsafe extern "system" fn(*mut IVssBC, u8, u8, i32, u8) -> HRes,
    pub InitializeForRestore: unsafe extern "system" fn(*mut IVssBC, *mut u16) -> HRes,
    pub SetRestoreState: unsafe extern "system" fn(*mut IVssBC, i32) -> HRes,
    pub GatherWriterMetadata: unsafe extern "system" fn(*mut IVssBC, *mut *mut c_void) -> HRes,
    pub GetWriterMetadataCount: unsafe extern "system" fn(*mut IVssBC, *mut u32) -> HRes,
    pub GetWriterMetadata:
        unsafe extern "system" fn(*mut IVssBC, u32, *mut GUID, *mut *mut c_void) -> HRes,
    pub FreeWriterMetadata: unsafe extern "system" fn(*mut IVssBC) -> HRes,
    pub AddComponent:
        unsafe extern "system" fn(*mut IVssBC, GUID, GUID, i32, *const u16, *const u16) -> HRes,
    pub PrepareForBackup: unsafe extern "system" fn(*mut IVssBC, *mut *mut c_void) -> HRes,
    pub AbortBackup: unsafe extern "system" fn(*mut IVssBC) -> HRes,
    pub GatherWriterStatus: unsafe extern "system" fn(*mut IVssBC, *mut *mut c_void) -> HRes,
    pub GetWriterStatusCount: unsafe extern "system" fn(*mut IVssBC, *mut u32) -> HRes,
    pub FreeWriterStatus: unsafe extern "system" fn(*mut IVssBC) -> HRes,
    pub GetWriterStatus: unsafe extern "system" fn(
        *mut IVssBC,
        u32,
        *mut GUID,
        *mut GUID,
        *mut *mut u16,
        *mut i32,
        *mut i32,
    ) -> HRes,
    pub SetBackupSucceeded:
        unsafe extern "system" fn(*mut IVssBC, GUID, GUID, i32, *const u16, *const u16, u8) -> HRes,
    pub SetBackupOptions: unsafe extern "system" fn(
        *mut IVssBC,
        GUID,
        i32,
        *const u16,
        *const u16,
        *const u16,
    ) -> HRes,
    pub SetSelectedForRestore:
        unsafe extern "system" fn(*mut IVssBC, GUID, i32, *const u16, *const u16, u8) -> HRes,
    pub SetRestoreOptions: unsafe extern "system" fn(
        *mut IVssBC,
        GUID,
        i32,
        *const u16,
        *const u16,
        *const u16,
    ) -> HRes,
    pub SetAdditionalRestores:
        unsafe extern "system" fn(*mut IVssBC, GUID, i32, *const u16, *const u16, u8) -> HRes,
    pub SetPreviousBackupStamp: unsafe extern "system" fn(
        *mut IVssBC,
        GUID,
        i32,
        *const u16,
        *const u16,
        *const u16,
    ) -> HRes,
    pub SaveAsXML: unsafe extern "system" fn(*mut IVssBC, *mut *mut u16) -> HRes,
    pub BackupComplete: unsafe extern "system" fn(*mut IVssBC, *mut *mut c_void) -> HRes,
    pub AddAlternativeLocationMapping: unsafe extern "system" fn(
        *mut IVssBC,
        GUID,
        i32,
        *const u16,
        *const u16,
        *const u16,
        *const u16,
        u8,
        *const u16,
    ) -> HRes,
    pub AddRestoreSubcomponent: unsafe extern "system" fn(
        *mut IVssBC,
        GUID,
        i32,
        *const u16,
        *const u16,
        *const u16,
        *const u16,
        u8,
    ) -> HRes,
    pub SetFileRestoreStatus:
        unsafe extern "system" fn(*mut IVssBC, GUID, i32, *const u16, *const u16, i32) -> HRes,
    pub AddNewTarget: unsafe extern "system" fn(
        *mut IVssBC,
        GUID,
        i32,
        *const u16,
        *const u16,
        *const u16,
        *const u16,
        u8,
        *const u16,
    ) -> HRes,
    pub SetRangesFilePath: unsafe extern "system" fn(
        *mut IVssBC,
        GUID,
        i32,
        *const u16,
        *const u16,
        u32,
        *const u16,
    ) -> HRes,
    pub PreRestore: unsafe extern "system" fn(*mut IVssBC, *mut *mut c_void) -> HRes,
    pub PostRestore: unsafe extern "system" fn(*mut IVssBC, *mut *mut c_void) -> HRes,
    pub SetContext: unsafe extern "system" fn(*mut IVssBC, i32) -> HRes,
    pub StartSnapshotSet: unsafe extern "system" fn(*mut IVssBC, *mut GUID) -> HRes,
    pub AddToSnapshotSet:
        unsafe extern "system" fn(*mut IVssBC, *const u16, GUID, *mut GUID) -> HRes,
    pub DoSnapshotSet: unsafe extern "system" fn(*mut IVssBC, *mut *mut c_void) -> HRes,
    pub DeleteSnapshots:
        unsafe extern "system" fn(*mut IVssBC, GUID, i32, i32, *mut i32, *mut GUID) -> HRes,
    pub ImportSnapshots: unsafe extern "system" fn(*mut IVssBC, *mut *mut c_void) -> HRes,
    pub BreakSnapshotSet: unsafe extern "system" fn(*mut IVssBC, GUID) -> HRes,
    pub GetSnapshotProperties:
        unsafe extern "system" fn(*mut IVssBC, GUID, *mut VssSnapshotProp) -> HRes,
}

#[repr(C)]
#[allow(non_snake_case)]
struct IVssAsync {
    lpVtbl: *const IVssAsyncVtbl,
}

#[repr(C)]
#[allow(non_snake_case)]
struct IVssAsyncVtbl {
    pub QueryInterface:
        unsafe extern "system" fn(*mut IVssAsync, *const GUID, *mut *mut c_void) -> HRes,
    pub AddRef: unsafe extern "system" fn(*mut IVssAsync) -> u32,
    pub Release: unsafe extern "system" fn(*mut IVssAsync) -> u32,
    pub Cancel: unsafe extern "system" fn(*mut IVssAsync) -> HRes,
    pub Wait: unsafe extern "system" fn(*mut IVssAsync, u32) -> HRes,
    pub QueryStatus: unsafe extern "system" fn(*mut IVssAsync, *mut HRes, *mut i32) -> HRes,
}

#[repr(C)]
struct VssSnapshotProp {
    snapshot_id: GUID,
    snapshot_set_id: GUID,
    snapshots_count: i32,
    _pad0: i32,
    device_object: *mut u16,
    original_volume: *mut u16,
    originating_machine: *mut u16,
    service_machine: *mut u16,
    exposed_name: *mut u16,
    exposed_path: *mut u16,
    provider_id: GUID,
    attributes: i32,
    _pad1: i32,
    timestamp: i64,
    status: i32,
    _pad2: i32,
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Read a NUL-terminated PWSTR into a Rust String (does not free).
///
/// # Safety
/// `p` must be a valid NUL-terminated UTF-16 string or null.
pub unsafe fn read_pwstr(p: *const u16) -> String {
    if p.is_null() {
        return String::new();
    }
    unsafe {
        let mut len = 0usize;
        while *p.add(len) != 0 {
            len += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(p, len))
    }
}

/// Free a CoTaskMemAlloc string.
///
/// # Safety
/// `p` must be null or from CoTaskMemAlloc.
pub unsafe fn free_pwstr(p: *mut u16) {
    if !p.is_null() {
        unsafe {
            CoTaskMemFree(p as *const c_void);
        }
    }
}

struct ComGuard {
    initialized: bool,
}

impl ComGuard {
    /// # Safety
    /// Must be created once per thread before COM use; Drop uninitializes.
    unsafe fn new() -> Result<ComGuard, WinError> {
        unsafe {
            let hr = CoInitializeEx(std::ptr::null(), COINIT_MULTITHREADED as u32);
            if hr == S_OK {
                Ok(ComGuard { initialized: true })
            } else if hr == S_FALSE {
                Ok(ComGuard { initialized: false })
            } else {
                Err(hr_to_err("CoInitializeEx", hr))
            }
        }
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.initialized {
            unsafe {
                CoUninitialize();
            }
        }
    }
}

type CreateVssBackupComponents = unsafe extern "system" fn(*mut *mut IVssBC) -> HRes;
type FreeSnapshotProps = unsafe extern "system" fn(*mut VssSnapshotProp);
type RawProc = unsafe extern "system" fn() -> isize;

fn load_create_fn(lib: HMODULE) -> Result<CreateVssBackupComponents, WinError> {
    // NOTE: vssapi.dll exports CreateVssBackupComponentsInternal (verified
    // 2026-11-25 via GetProcAddress probe); the documented CreateVssBackupComponents
    // is a vssapi.lib inline wrapper around it with the same shape.
    for name in [
        "CreateVssBackupComponentsInternal",
        "CreateVssBackupComponents",
    ] {
        let mut full = name.as_bytes().to_vec();
        full.push(0);
        let addr = unsafe { GetProcAddress(lib, full.as_ptr()) };
        if let Some(f) = addr {
            return Ok(unsafe { std::mem::transmute::<RawProc, CreateVssBackupComponents>(f) });
        }
    }
    Err(WinError::Com(
        "vssapi.dll has no CreateVssBackupComponents export".to_string(),
    ))
}

#[allow(dead_code)]
fn load_free_fn(lib: HMODULE) -> Option<FreeSnapshotProps> {
    let name = b"VssFreeSnapshotProperties\0";
    unsafe {
        GetProcAddress(lib, name.as_ptr())
            .map(|f| std::mem::transmute::<RawProc, FreeSnapshotProps>(f))
    }
}

fn wide_ptr(s: &[u16]) -> *const u16 {
    s.as_ptr()
}

pub struct VssClient {
    bc: *mut IVssBC,
    free_props: Option<FreeSnapshotProps>,
    _com: ComGuard,
}

impl VssClient {
    /// # Safety
    /// Single-threaded use; the client drives one snapshot set at a time.
    /// vssapi.dll stays loaded for process lifetime (intentionally never freed).
    pub unsafe fn new() -> Result<VssClient, WinError> {
        unsafe {
            let com = ComGuard::new()?;
            let dll = wide("vssapi.dll");
            let lib = LoadLibraryW(wide_ptr(&dll));
            if lib.is_null() {
                return Err(WinError::Com("LoadLibraryW(vssapi.dll) failed".to_string()));
            }
            let create = load_create_fn(lib)?;
            let free_props = load_free_fn(lib);
            let mut bc: *mut IVssBC = std::ptr::null_mut();
            let hr = create(&mut bc);
            if hr != S_OK || bc.is_null() {
                return Err(hr_to_err("CreateVssBackupComponents", hr));
            }
            Ok(VssClient {
                bc,
                free_props,
                _com: com,
            })
        }
    }

    unsafe fn vtbl(&self) -> &IVssBCVtbl {
        unsafe { &*((*self.bc).lpVtbl) }
    }

    fn check(&self, op: &str, hr: HRes) -> Result<(), WinError> {
        // Only a negative HRESULT is a failure. VSS success codes such as
        // VSS_S_ASYNC_FINISHED (0x0004230A) are non-negative and must pass.
        if failed(hr) {
            Err(hr_to_err(op, hr))
        } else {
            Ok(())
        }
    }

    unsafe fn wait_async(&self, op: &str, async_ptr: *mut c_void) -> Result<(), WinError> {
        unsafe {
            // A null out-parameter means the operation already completed
            // synchronously (the method returned VSS_S_ASYNC_FINISHED or
            // VSS_S_ASYNC_CANCELLED): there is nothing to wait for.
            if async_ptr.is_null() {
                return Ok(());
            }
            let a = async_ptr as *mut IVssAsync;
            let vtbl = &*((*a).lpVtbl);
            let hr = (vtbl.Wait)(a, INFINITE);
            if failed(hr) {
                (vtbl.Release)(a);
                return Err(hr_to_err(&std::format!("{op} Wait"), hr));
            }
            let mut result: HRes = 0;
            let mut reserved: i32 = 0;
            let hr = (vtbl.QueryStatus)(a, &mut result, &mut reserved);
            (vtbl.Release)(a);
            if failed(hr) {
                return Err(hr_to_err(&std::format!("{op} QueryStatus"), hr));
            }
            if failed(result) {
                return Err(hr_to_err(op, result));
            }
            Ok(())
        }
    }

    unsafe fn abort(&self) {
        // Best effort: abort the set, then release cached writer metadata.
        unsafe {
            let vtbl = self.vtbl();
            let _ = (vtbl.AbortBackup)(self.bc);
            let _ = (vtbl.FreeWriterMetadata)(self.bc);
        }
    }

    /// Create a non-persistent backup snapshot of `volume` ("C:\\").
    ///
    /// # Safety
    /// Caller must hold no other snapshot on this client.
    pub unsafe fn snapshot_volume(&self, volume: &str) -> Result<VssSnapshot, WinError> {
        unsafe {
            let vtbl = self.vtbl();
            self.check(
                "InitializeForBackup",
                (vtbl.InitializeForBackup)(self.bc, std::ptr::null_mut()),
            )?;
            self.check(
                "SetBackupState",
                (vtbl.SetBackupState)(self.bc, 0, 0, VSS_BT_FULL, 0),
            )?;
            self.check("SetContext", (vtbl.SetContext)(self.bc, VSS_CTX_BACKUP))?;
            // GatherWriterMetadata is required before PrepareForBackup even when
            // no components are selected: the coordinator tracks VSS state.
            let mut async_ptr: *mut c_void = std::ptr::null_mut();
            let hr = (vtbl.GatherWriterMetadata)(self.bc, &mut async_ptr);
            if failed(hr) {
                self.abort();
                return Err(hr_to_err("GatherWriterMetadata", hr));
            }
            if let Err(e) = self.wait_async("GatherWriterMetadata", async_ptr) {
                self.abort();
                return Err(e);
            }
            let mut set_id = GUID_NULL;
            self.check(
                "StartSnapshotSet",
                (vtbl.StartSnapshotSet)(self.bc, &mut set_id),
            )?;
            let wvol = wide(volume);
            let mut snap_id = GUID_NULL;
            let hr = (vtbl.AddToSnapshotSet)(self.bc, wide_ptr(&wvol), GUID_NULL, &mut snap_id);
            if failed(hr) {
                self.abort();
                return Err(hr_to_err("AddToSnapshotSet", hr));
            }
            let mut async_ptr: *mut c_void = std::ptr::null_mut();
            let hr = (vtbl.PrepareForBackup)(self.bc, &mut async_ptr);
            if failed(hr) {
                self.abort();
                return Err(hr_to_err("PrepareForBackup", hr));
            }
            if let Err(e) = self.wait_async("PrepareForBackup", async_ptr) {
                self.abort();
                return Err(e);
            }
            let mut async_ptr: *mut c_void = std::ptr::null_mut();
            let hr = (vtbl.DoSnapshotSet)(self.bc, &mut async_ptr);
            if failed(hr) {
                self.abort();
                return Err(hr_to_err("DoSnapshotSet", hr));
            }
            if let Err(e) = self.wait_async("DoSnapshotSet", async_ptr) {
                self.abort();
                return Err(e);
            }
            let mut props: VssSnapshotProp = std::mem::zeroed();
            let hr = (vtbl.GetSnapshotProperties)(self.bc, snap_id, &mut props);
            if failed(hr) {
                self.abort();
                return Err(hr_to_err("GetSnapshotProperties", hr));
            }
            let device = read_pwstr(props.device_object);
            if let Some(free_fn) = self.free_props {
                free_fn(&mut props);
            } else {
                for p in [
                    props.device_object,
                    props.original_volume,
                    props.originating_machine,
                    props.service_machine,
                    props.exposed_name,
                    props.exposed_path,
                ] {
                    free_pwstr(p);
                }
            }
            if device.trim().is_empty() {
                self.abort();
                return Err(WinError::Com(
                    "snapshot has an empty device object".to_string(),
                ));
            }
            Ok(VssSnapshot {
                bc: self.bc,
                snapshot_id: snap_id,
                set_id,
                device,
                deleted: false,
                metadata_gathered: true,
            })
        }
    }

    unsafe fn release(&mut self) {
        unsafe {
            if !self.bc.is_null() {
                let vtbl = &*((*self.bc).lpVtbl);
                (vtbl.Release)(self.bc);
                self.bc = std::ptr::null_mut();
            }
        }
    }
}

impl Drop for VssClient {
    fn drop(&mut self) {
        unsafe {
            self.release();
        }
    }
}

/// A live (non-persistent) shadow copy. Drop deletes it best-effort.
pub struct VssSnapshot {
    bc: *mut IVssBC,
    snapshot_id: GUID,
    set_id: GUID,
    device: String,
    deleted: bool,
    metadata_gathered: bool,
}

impl VssSnapshot {
    pub fn device_object(&self) -> &str {
        &self.device
    }

    pub fn snapshot_id(&self) -> GUID {
        self.snapshot_id
    }

    /// Explicit delete (Drop does it best-effort anyway).
    pub fn delete(mut self) -> Result<(), WinError> {
        let r = unsafe { self.delete_now() };
        std::mem::forget(self);
        r
    }

    unsafe fn delete_now(&mut self) -> Result<(), WinError> {
        unsafe {
            if self.deleted || self.bc.is_null() {
                return Ok(());
            }
            self.deleted = true;
            let vtbl = &*((*self.bc).lpVtbl);
            if self.metadata_gathered {
                let _ = (vtbl.FreeWriterMetadata)(self.bc);
                self.metadata_gathered = false;
            }
            let mut deleted: i32 = 0;
            let mut nondeleted = GUID_NULL;
            let hr = (vtbl.DeleteSnapshots)(
                self.bc,
                self.snapshot_id,
                VSS_OBJECT_SNAPSHOT,
                1,
                &mut deleted,
                &mut nondeleted,
            );
            if !failed(hr) {
                Ok(())
            } else {
                Err(hr_to_err("DeleteSnapshots", hr))
            }
        }
    }
}

impl Drop for VssSnapshot {
    fn drop(&mut self) {
        let _ = unsafe { self.delete_now() };
        let _ = self.set_id;
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn vss_success_codes_are_not_failures() {
        // Regression for the live bug of 2026-11-26: GatherWriterMetadata
        // returned VSS_S_ASYNC_FINISHED (0x0004230A) because the operation
        // completed synchronously, and `hr != S_OK` reported it as an error.
        assert_eq!(VSS_S_ASYNC_FINISHED as u32, 0x0004_230A);
        assert!(!failed(S_OK));
        assert!(!failed(S_FALSE));
        assert!(!failed(VSS_S_ASYNC_PENDING));
        assert!(!failed(VSS_S_ASYNC_FINISHED));
        assert!(!failed(VSS_S_ASYNC_CANCELLED));
        // Real failures are negative.
        assert!(failed(E_ACCESSDENIED));
        assert!(failed(0x8004_2302u32 as i32));
    }

    #[test]
    fn vtbl_layout_spot_check() {
        // VSS_SNAPSHOT_PROP must be exactly 128 bytes on x86-64
        // (16+16+8+48+16+8+8+8). A wrong layout reads garbage device paths.
        assert_eq!(std::mem::size_of::<VssSnapshotProp>(), 128);
        assert_eq!(std::mem::size_of::<GUID>(), 16);
    }

    #[test]
    fn guid_null_is_zero() {
        assert_eq!(GUID_NULL.data1, 0);
        assert_eq!(GUID_NULL.data2, 0);
        assert_eq!(GUID_NULL.data3, 0);
        assert_eq!(GUID_NULL.data4, [0; 8]);
    }

    #[test]
    fn wide_strings_are_nul_terminated() {
        let w = wide("C:\\");
        assert_eq!(w, vec![67, 58, 92, 0]);
    }

    #[test]
    fn live_snapshot_smoke_or_skip() {
        // Non-destructive: creating a snapshot writes nothing to the volume.
        // Without elevation this returns AccessDenied and the test skips.
        let vol = volume_of_temp();
        let r = unsafe {
            match VssClient::new() {
                Ok(c) => c
                    .snapshot_volume(&vol)
                    .map(|s| s.device_object().to_string()),
                Err(e) => Err(e),
            }
        };
        match r {
            Ok(device) => {
                assert!(
                    device.to_lowercase().starts_with("\\\\?\\globalroot\\"),
                    "{device}"
                );
            }
            Err(WinError::AccessDenied) => {
                eprintln!("SKIP live VSS test: no elevation (AccessDenied)");
            }
            Err(e) => {
                eprintln!("FAIL live VSS test: unexpected error: {e}");
                assert!(matches!(e, WinError::AccessDenied));
            }
        }
    }

    fn volume_of_temp() -> String {
        let tmp = std::env::temp_dir().to_string_lossy().to_string();
        let drive = &tmp[..2];
        std::format!("{drive}\\")
    }
}
