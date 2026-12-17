//! Plain text on the Windows clipboard, for "copy link address" in the page menu.

use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL};
use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};

/// The clipboard format for UTF-16 text (`CF_UNICODETEXT`).
const UNICODE_TEXT: u32 = 13;

/// `text` as the NUL-terminated UTF-16 the clipboard wants.
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Replaces the clipboard with `text`. False when Windows refused (another program holds it).
pub fn set_text(text: &str) -> bool {
    let data = wide(text);
    let bytes = data.len() * std::mem::size_of::<u16>();
    // SAFETY: the block is allocated, filled while locked, and either handed to the clipboard
    // (which then owns it) or freed here; the clipboard is closed on every path after opening.
    unsafe {
        if OpenClipboard(None).is_err() {
            return false;
        }
        let stored = (|| {
            EmptyClipboard().ok()?;
            let block = GlobalAlloc(GMEM_MOVEABLE, bytes).ok()?;
            if fill(block, &data).is_none() || SetClipboardData(UNICODE_TEXT, Some(HANDLE(block.0))).is_err() {
                let _ = GlobalFree(Some(block));
                return None;
            }
            Some(())
        })();
        let _ = CloseClipboard();
        stored.is_some()
    }
}

/// Reads plain UTF-16 text from the Windows clipboard (`None` when absent or busy).
pub fn get_text() -> Option<String> {
    // SAFETY: opens clipboard, locks handle as NUL-terminated UTF-16 if present, always closes.
    unsafe {
        if OpenClipboard(None).is_err() {
            return None;
        }
        let result = (|| {
            let handle = GetClipboardData(UNICODE_TEXT).ok()?;
            let block = HGLOBAL(handle.0);
            let ptr = GlobalLock(block).cast::<u16>();
            if ptr.is_null() {
                return None;
            }
            let mut len = 0usize;
            while len < 16_384 && *ptr.add(len) != 0 {
                len += 1;
            }
            let slice = std::slice::from_raw_parts(ptr, len);
            let text = String::from_utf16_lossy(slice);
            let _ = GlobalUnlock(block);
            Some(text)
        })();
        let _ = CloseClipboard();
        result
    }
}

/// Copies `data` into the locked block.
///
/// # Safety
/// `block` must be a live allocation of at least `data.len()` UTF-16 units.
unsafe fn fill(block: HGLOBAL, data: &[u16]) -> Option<()> {
    let target = unsafe { GlobalLock(block) }.cast::<u16>();
    if target.is_null() {
        return None;
    }
    unsafe {
        std::ptr::copy_nonoverlapping(data.as_ptr(), target, data.len());
        let _ = GlobalUnlock(block);
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_utf16_with_a_terminator() {
        assert_eq!(wide("a"), vec![0x61, 0]);
        assert_eq!(wide(""), vec![0]);
        assert_eq!(wide("é𝄞"), vec![0xE9, 0xD834, 0xDD1E, 0]);
    }
}
