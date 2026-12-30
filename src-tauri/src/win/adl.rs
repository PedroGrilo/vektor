//! What every caller of AMD's Display Library (ADL) needs: the DLL that comes
//! with the driver, the memory callback it asks for and the list of adapters.
//! Structures and constants from AMD's display-library SDK (include/*.h).

use std::alloc::Layout;
use std::ffi::{c_char, c_void};

use libloading::Library;

use crate::error::{Error, Result};

pub const ADL_OK: i32 = 0; // adl_defines.h, line 109
pub const ADL_MAX_PATH: usize = 256; // adl_defines.h, line 53

pub type MallocCb = unsafe extern "system" fn(i32) -> *mut c_void;

// adl_structures.h: AdapterInfo (Windows layout, line 42)
#[repr(C)]
pub struct AdapterInfo {
    i_size: i32,
    pub i_adapter_index: i32,
    str_udid: [c_char; ADL_MAX_PATH],
    pub i_bus_number: i32,
    i_device_number: i32,
    i_function_number: i32,
    i_vendor_id: i32,
    str_adapter_name: [c_char; ADL_MAX_PATH],
    str_display_name: [c_char; ADL_MAX_PATH],
    i_present: i32,
    i_exist: i32,
    str_driver_path: [c_char; ADL_MAX_PATH],
    str_driver_path_ext: [c_char; ADL_MAX_PATH],
    str_pnp_string: [c_char; ADL_MAX_PATH],
    i_os_display_index: i32,
}

impl AdapterInfo {
    /// Windows' name of the display on this output ("\\.\DISPLAY1").
    pub fn display_name(&self) -> String {
        let bytes: Vec<u8> = self.str_display_name.iter().take_while(|&&c| c != 0).map(|&c| c as u8).collect();
        String::from_utf8_lossy(&bytes).into_owned()
    }
}

pub fn library() -> Option<Library> {
    // SAFETY: loading a vendor DLL by name; symbols are checked before use.
    unsafe { Library::new("atiadlxx.dll").or_else(|_| Library::new("atiadlxy.dll")) }.ok()
}

// Allocation callback for ADL. A size header lets us free buffers ADL returns.
const HDR: usize = 16;
pub unsafe extern "system" fn alloc(size: i32) -> *mut c_void {
    let Ok(size) = usize::try_from(size) else { return std::ptr::null_mut() };
    let Ok(layout) = Layout::from_size_align(size + HDR, HDR) else { return std::ptr::null_mut() };
    // SAFETY: layout has non-zero size (HDR > 0).
    let p = unsafe { std::alloc::alloc_zeroed(layout) };
    if p.is_null() {
        return p.cast();
    }
    // SAFETY: p points to at least HDR bytes, aligned to 16.
    unsafe {
        (p as *mut usize).write(size);
        p.add(HDR).cast()
    }
}

/// # Safety
/// `ptr` must be null or a buffer ADL got from [`alloc`], freed only once.
pub unsafe fn free(ptr: *mut c_void) {
    if ptr.is_null() {
        return;
    }
    // SAFETY: ptr was produced by `alloc`, so the header sits HDR bytes before it.
    unsafe {
        let base = (ptr as *mut u8).sub(HDR);
        let size = (base as *const usize).read();
        std::alloc::dealloc(base, Layout::from_size_align_unchecked(size + HDR, HDR));
    }
}

/// Adapters as ADL lists them: one entry per display output, so the same card
/// shows up several times. `count` and `fill` are the library's own functions.
pub fn adapters(count: impl FnOnce(*mut i32) -> i32, fill: impl FnOnce(*mut AdapterInfo, i32) -> i32) -> Result<Vec<AdapterInfo>> {
    let mut n = 0i32;
    if count(&mut n) != ADL_OK || n <= 0 {
        return Err(Error::Unavailable("nenhum adaptador AMD encontrado".into()));
    }
    let mut infos: Vec<AdapterInfo> = (0..n)
        .map(|_| {
            // SAFETY: AdapterInfo is plain old data; all-zero is a valid value.
            let mut ai: AdapterInfo = unsafe { std::mem::zeroed() };
            ai.i_size = size_of::<AdapterInfo>() as i32;
            ai
        })
        .collect();
    let bytes = (size_of::<AdapterInfo>() * infos.len()) as i32;
    if fill(infos.as_mut_ptr(), bytes) != ADL_OK {
        return Err(Error::msg("ADL: falha ao ler os adaptadores"));
    }
    Ok(infos)
}
