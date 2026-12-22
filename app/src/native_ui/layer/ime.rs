//! IME composition window position (imm32, not exposed by the crate features in use).

use std::ffi::c_void;

use windows::Win32::Foundation::{HWND, POINT, RECT};

#[repr(C)]
struct CompositionForm {
    style: u32,
    pos: POINT,
    area: RECT,
}

#[link(name = "imm32")]
extern "system" {
    fn ImmGetContext(hwnd: *mut c_void) -> *mut c_void;
    fn ImmSetCompositionWindow(himc: *mut c_void, form: *const CompositionForm) -> i32;
    fn ImmReleaseContext(hwnd: *mut c_void, himc: *mut c_void) -> i32;
}

pub(super) fn place_ime(hwnd: HWND, x: i32, y: i32) {
    const CFS_POINT: u32 = 2;
    let form = CompositionForm { style: CFS_POINT, pos: POINT { x, y }, area: RECT::default() };
    // SAFETY: the context is released on the same window it was taken from.
    unsafe {
        let himc = ImmGetContext(hwnd.0);
        if !himc.is_null() {
            ImmSetCompositionWindow(himc, &form);
            ImmReleaseContext(hwnd.0, himc);
        }
    }
}
