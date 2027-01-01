//! Asks Windows what a physical key means in a given keyboard layout.
use std::ptr::null_mut;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;

/// A keyboard layout handle (HKL), kept as a number so it is easy to compare and store.
pub type Layout = isize;

/// The keys that type letters, digits and symbols, leaving out the numpad.
pub const KEYS: std::ops::Range<u32> = 1..0x59;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Key {
    pub scan: u32,
    pub shift: bool,
    pub altgr: bool,
    pub caps: bool,
}

#[derive(Debug, PartialEq)]
pub enum Output {
    Text(String),
    /// An accent waiting for the next letter, e.g. ^ on a French keyboard.
    Dead(String),
    Nothing,
}

pub fn translate(key: Key, layout: Layout) -> Output {
    let vk = unsafe { MapVirtualKeyExW(key.scan, MAPVK_VSC_TO_VK_EX, layout as _) };
    if vk == 0 { Output::Nothing } else { translate_vk(vk, key, layout) }
}

pub fn translate_vk(vk: u32, key: Key, layout: Layout) -> Output {
    let mut state = [0u8; 256];
    if key.shift {
        state[VK_SHIFT as usize] = 0x80;
    }
    if key.altgr {
        state[VK_CONTROL as usize] = 0x80;
        state[VK_MENU as usize] = 0x80;
    }
    if key.caps {
        state[VK_CAPITAL as usize] = 1;
    }
    let mut buf = [0u16; 8];
    // Flag bit 2: don't disturb the system's own pending dead-key state.
    let n = unsafe { ToUnicodeEx(vk, key.scan, state.as_ptr(), buf.as_mut_ptr(), 8, 1 << 2, layout as _) };
    if n < 0 {
        return Output::Dead(String::from_utf16_lossy(&buf[..1]));
    }
    let text = String::from_utf16_lossy(&buf[..n as usize]);
    if text.is_empty() || text.chars().any(char::is_control) {
        Output::Nothing
    } else {
        Output::Text(text)
    }
}

/// Finds the key that types `text` in `layout`.
pub fn find_key(text: &str, layout: Layout) -> Option<Key> {
    KEYS.flat_map(|scan| [false, true].map(|shift| Key { scan, shift, altgr: false, caps: false }))
        .find(|k| matches!(translate(*k, layout), Output::Text(t) if t == text))
}

pub fn is_arabic(layout: Layout) -> bool {
    layout & 0x3ff == 0x01 // primary language id, so every Arabic country variant matches
}

pub fn installed() -> Vec<Layout> {
    unsafe {
        let n = GetKeyboardLayoutList(0, null_mut());
        let mut list = vec![null_mut(); n.max(0) as usize];
        let n = GetKeyboardLayoutList(n, list.as_mut_ptr());
        list.truncate(n.max(0) as usize);
        list.into_iter().map(|h| h as Layout).collect()
    }
}
