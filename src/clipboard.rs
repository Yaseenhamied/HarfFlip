//! Clipboard access that can put everything back the way it was.
use std::{ptr::copy_nonoverlapping, thread::sleep, time::Duration};
use windows_sys::{w, Win32::{Foundation::*, System::{DataExchange::*, Memory::*}}};

const CF_UNICODETEXT: u32 = 13;

pub type Contents = Vec<(u32, Vec<u8>)>;

struct Open;
impl Open {
    /// Another program may be holding the clipboard for a moment, so keep trying briefly.
    fn new(owner: isize) -> Option<Self> {
        for _ in 0..100 {
            if unsafe { OpenClipboard(owner as _) } != 0 {
                return Some(Open);
            }
            sleep(Duration::from_millis(10));
        }
        None
    }
}
impl Drop for Open {
    fn drop(&mut self) {
        unsafe { CloseClipboard() };
    }
}

unsafe fn get(format: u32) -> Option<Vec<u8>> {
    let handle = GetClipboardData(format);
    if handle.is_null() {
        return None;
    }
    let data = GlobalLock(handle) as *const u8;
    if data.is_null() {
        return None;
    }
    let bytes = std::slice::from_raw_parts(data, GlobalSize(handle)).to_vec();
    GlobalUnlock(handle);
    Some(bytes)
}

unsafe fn put(format: u32, bytes: &[u8]) {
    let handle = GlobalAlloc(GMEM_MOVEABLE, bytes.len().max(1));
    if handle.is_null() {
        return;
    }
    copy_nonoverlapping(bytes.as_ptr(), GlobalLock(handle) as *mut u8, bytes.len());
    GlobalUnlock(handle);
    if SetClipboardData(format, handle).is_null() {
        GlobalFree(handle);
    }
}

pub fn save(owner: isize) -> Option<Contents> {
    let _open = Open::new(owner)?;
    let mut all = Vec::new();
    unsafe {
        // Live links to the program that copied; meaningless once we own the clipboard.
        let skip = [RegisterClipboardFormatW(w!("DataObject")), RegisterClipboardFormatW(w!("Ole Private Data"))];
        let mut format = EnumClipboardFormats(0);
        while format != 0 {
            // These hold graphics handles, not memory. Windows rebuilds bitmaps from CF_DIB.
            let handle_based = matches!(format, 2 | 3 | 9 | 14 | 0x80..=0x8E | 0x200..=0x3FF);
            if !handle_based && !skip.contains(&format) {
                all.extend(get(format).map(|bytes| (format, bytes)));
            }
            format = EnumClipboardFormats(format);
        }
    }
    Some(all)
}

pub fn text(owner: isize) -> Option<String> {
    let _open = Open::new(owner)?;
    let bytes = unsafe { get(CF_UNICODETEXT) }?;
    let units: Vec<u16> = bytes.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).take_while(|u| *u != 0).collect();
    Some(String::from_utf16_lossy(&units))
}

/// Word's plain text is wrong about whether the selection included the final paragraph mark, which
/// would join two paragraphs or add an empty one. Its formatted copy gets it right.
/// None when the text didn't come from Word (or Outlook, which shares its editor).
pub fn word_paragraph_end(owner: isize) -> Option<bool> {
    let _open = Open::new(owner)?;
    let rtf = unsafe { get(RegisterClipboardFormatW(w!("Rich Text Format"))) }?;
    paragraph_end(&String::from_utf8_lossy(&rtf))
}

fn paragraph_end(rtf: &str) -> Option<bool> {
    let body = &rtf[..rtf.find("{\\*\\themedata")?];
    Some(body.trim_end_matches(|c: char| c.is_whitespace() || c == '}').ends_with("\\par"))
}

pub fn set(owner: isize, contents: &Contents) -> bool {
    let Some(_open) = Open::new(owner) else { return false };
    unsafe {
        EmptyClipboard();
        for (format, bytes) in contents {
            put(*format, bytes);
        }
        if !contents.is_empty() {
            // Keep our temporary changes out of Win+V history and cloud sync.
            put(RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing")), &[0; 4]);
        }
    }
    true
}

/// Waits until no other program is reading the clipboard. Clipboard managers do that right after
/// every change, and an app told to paste at that moment may erase the selection and insert nothing.
pub fn wait_until_free(owner: isize) -> bool {
    let mut free = 0;
    for _ in 0..200 {
        if unsafe { OpenClipboard(owner as _) } != 0 {
            unsafe { CloseClipboard() };
            free += 1;
            if free == 10 {
                return true;
            }
        } else {
            free = 0;
        }
        sleep(Duration::from_millis(5));
    }
    false
}

pub fn as_contents(text: &str) -> Contents {
    vec![(CF_UNICODETEXT, text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect())]
}

pub fn version() -> u32 {
    unsafe { GetClipboardSequenceNumber() }
}

#[cfg(test)]
mod tests {
    use super::paragraph_end;

    #[test]
    fn reads_the_paragraph_end_from_word() {
        // Shortened from what Word really puts on the clipboard.
        assert_eq!(paragraph_end("{\\rtf1 hello\r\n\\par }{\\*\\themedata 50}"), Some(true));
        assert_eq!(paragraph_end("{\\rtf1 hello}\r\n{\\*\\themedata 50}"), Some(false));
        assert_eq!(paragraph_end("{\\rtf1 hello\\par }"), None);
    }
}
