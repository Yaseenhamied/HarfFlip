//! Asks macOS what a physical key means in a given keyboard layout.
//! Everything here except `translate` must run on the main thread; macOS aborts otherwise.
use objc2_foundation::{NSArray, NSString};
use std::{ffi::c_void, ptr::null, sync::Mutex};

type Ref = *const c_void;

#[link(name = "Carbon", kind = "framework")]
extern "C" {
    static kTISPropertyInputSourceID: Ref;
    static kTISPropertyInputSourceLanguages: Ref;
    static kTISPropertyUnicodeKeyLayoutData: Ref;
    fn TISCreateInputSourceList(filter: Ref, include_all_installed: u8) -> Ref;
    fn TISCopyCurrentKeyboardInputSource() -> Ref;
    fn TISGetInputSourceProperty(source: Ref, key: Ref) -> Ref;
    fn TISSelectInputSource(source: Ref) -> i32;
    fn TISEnableInputSource(source: Ref) -> i32;
    fn LMGetKbdType() -> u8;
    fn UCKeyTranslate(layout: *const u32, key: u16, action: u16, modifiers: u32, keyboard: u32, options: u32,
        dead: *mut u32, max: usize, len: *mut usize, out: *mut u16) -> i32;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFRelease(object: Ref);
    fn CFArrayGetCount(array: Ref) -> isize;
    fn CFArrayGetValueAtIndex(array: Ref, index: isize) -> Ref;
    fn CFDataGetBytePtr(data: Ref) -> *const u8;
    fn CFDataGetLength(data: Ref) -> isize;
}

/// A position in `KNOWN`, counted from 1. 0 means "not a plain keyboard layout", such as a
/// Chinese input method, and types nothing we can flip.
pub type Layout = isize;

struct Known {
    id: String,
    arabic: bool,
    /// Our own copy, kept for as long as the app runs. There are only ever a few.
    table: &'static [u32],
}

static KNOWN: Mutex<Vec<Known>> = Mutex::new(Vec::new());

/// The keys that type letters, digits and symbols, leaving out the numpad.
pub const KEYS: std::ops::Range<u32> = 0..51;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Key {
    pub scan: u32,
    pub shift: bool,
    /// The Option key.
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
    let table = match KNOWN.lock().unwrap().get((layout - 1) as usize) {
        Some(known) => known.table,
        None => return Output::Nothing,
    };
    let modifiers = key.shift as u32 * 0x02 | key.caps as u32 * 0x04 | key.altgr as u32 * 0x08;
    let run = |options| unsafe {
        let (mut dead, mut len, mut out) = (0, 0, [0u16; 8]);
        let status = UCKeyTranslate(table.as_ptr(), key.scan as u16, 0, modifiers, LMGetKbdType() as u32, options,
            &mut dead, 8, &mut len, out.as_mut_ptr());
        let text = if status == 0 { String::from_utf16_lossy(&out[..len.min(8)]) } else { String::new() };
        (text, dead)
    };
    let (text, dead) = run(0);
    if dead != 0 {
        return Output::Dead(run(1).0); // 1: show the accent itself instead of waiting
    }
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
    KNOWN.lock().unwrap().get((layout - 1) as usize).is_some_and(|k| k.arabic)
}

/// Runs `f` on every keyboard the user has turned on, or on every one macOS comes with.
fn each_source(all: bool, mut f: impl FnMut(Ref)) {
    unsafe {
        let list = TISCreateInputSourceList(null(), all as u8);
        if list.is_null() {
            return;
        }
        for i in 0..CFArrayGetCount(list) {
            f(CFArrayGetValueAtIndex(list, i));
        }
        CFRelease(list);
    }
}

unsafe fn id(source: Ref) -> String {
    let id = TISGetInputSourceProperty(source, kTISPropertyInputSourceID) as *const NSString;
    id.as_ref().map(|s| s.to_string()).unwrap_or_default()
}

unsafe fn register(source: Ref) -> Layout {
    let data = TISGetInputSourceProperty(source, kTISPropertyUnicodeKeyLayoutData);
    if data.is_null() {
        return 0;
    }
    let id = id(source);
    let mut known = KNOWN.lock().unwrap();
    if let Some(at) = known.iter().position(|k| k.id == id) {
        return at as Layout + 1;
    }
    let bytes = std::slice::from_raw_parts(CFDataGetBytePtr(data), CFDataGetLength(data) as usize);
    let table: Vec<u32> = bytes.chunks(4).map(|c| {
        let mut word = [0; 4];
        word[..c.len()].copy_from_slice(c);
        u32::from_ne_bytes(word)
    }).collect();
    let languages = TISGetInputSourceProperty(source, kTISPropertyInputSourceLanguages) as *const NSArray<NSString>;
    let language = languages.as_ref().and_then(|l| l.firstObject()).map(|s| s.to_string()).unwrap_or_default();
    known.push(Known { id, arabic: language.split('-').next() == Some("ar"), table: table.leak() });
    known.len() as Layout
}

pub fn installed() -> Vec<Layout> {
    let mut list = Vec::new();
    each_source(false, |source| {
        let layout = unsafe { register(source) };
        if layout != 0 && !list.contains(&layout) {
            list.push(layout);
        }
    });
    list
}

pub fn current() -> Layout {
    unsafe {
        let source = TISCopyCurrentKeyboardInputSource();
        if source.is_null() {
            return 0;
        }
        let layout = register(source);
        CFRelease(source);
        layout
    }
}

pub fn select(layout: Layout) {
    let Some(wanted) = KNOWN.lock().unwrap().get((layout - 1) as usize).map(|k| k.id.clone()) else { return };
    each_source(false, |source| unsafe {
        if id(source) == wanted {
            TISSelectInputSource(source);
        }
    });
}

/// For the checks: a layout macOS comes with, whether or not the user has turned it on.
#[allow(dead_code)]
pub fn by_id(wanted: &str, turn_on: bool) -> Option<Layout> {
    let mut found = None;
    each_source(true, |source| unsafe {
        if id(source) == wanted {
            if turn_on {
                TISEnableInputSource(source);
            }
            found = Some(register(source));
        }
    });
    found
}
