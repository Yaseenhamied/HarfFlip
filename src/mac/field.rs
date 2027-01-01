//! The text field being typed into, seen through macOS Accessibility. Many apps answer all of
//! this, some (mostly browsers) answer nothing, so every caller needs a way to do without.
use objc2::{class, msg_send, runtime::AnyObject};
use objc2_foundation::NSString;
use std::{ffi::c_void, ptr::null, thread::sleep, time::{Duration, Instant}};

type Ref = *const c_void;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Range {
    start: isize,
    len: isize,
}
const RANGE: u32 = 4;
/// The app didn't answer in time, usually because it is busy.
const CANNOT_COMPLETE: i32 = -25204;

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn AXIsProcessTrusted() -> u8;
    fn AXIsProcessTrustedWithOptions(options: Ref) -> u8;
    fn AXUIElementCreateSystemWide() -> Ref;
    fn AXUIElementSetMessagingTimeout(element: Ref, seconds: f32) -> i32;
    fn AXUIElementCopyAttributeValue(element: Ref, name: Ref, value: *mut Ref) -> i32;
    fn AXUIElementCopyParameterizedAttributeValue(element: Ref, name: Ref, input: Ref, value: *mut Ref) -> i32;
    fn AXUIElementIsAttributeSettable(element: Ref, name: Ref, settable: *mut u8) -> i32;
    fn AXUIElementSetAttributeValue(element: Ref, name: Ref, value: Ref) -> i32;
    fn AXValueCreate(kind: u32, value: *const Range) -> Ref;
    fn AXValueGetValue(value: Ref, kind: u32, out: *mut Range) -> u8;
    fn AXValueGetTypeID() -> usize;
    fn CFStringGetTypeID() -> usize;
    fn CFGetTypeID(object: Ref) -> usize;
    fn CFRelease(object: Ref);
}

struct Owned(Ref);
impl Drop for Owned {
    fn drop(&mut self) {
        unsafe { CFRelease(self.0) };
    }
}
impl Owned {
    fn text(&self) -> Option<String> {
        // CFString and NSString are the same object.
        unsafe { (CFGetTypeID(self.0) == CFStringGetTypeID()).then(|| (*(self.0 as *const NSString)).to_string()) }
    }
}

pub fn allowed() -> bool {
    unsafe { AXIsProcessTrusted() != 0 }
}

/// Shows the system's own "HarfFlip would like to control this computer" message if needed.
pub fn ask_permission() {
    unsafe {
        let key = NSString::from_str("AXTrustedCheckOptionPrompt");
        let yes: *mut AnyObject = msg_send![class!(NSNumber), numberWithBool: true];
        let options: *mut AnyObject = msg_send![class!(NSDictionary), dictionaryWithObject: yes, forKey: &*key];
        AXIsProcessTrustedWithOptions(options as Ref);
    }
}

pub struct Field(Owned);

/// An app that is frozen for a moment gets up to `patience` to answer.
pub fn focused(patience: Duration) -> Option<Field> {
    let give_up = Instant::now() + patience;
    unsafe {
        let system = AXUIElementCreateSystemWide();
        if system.is_null() {
            return None;
        }
        let system = Field(Owned(system));
        // On the system-wide element this covers every later question too. Never wait long on a
        // frozen app.
        AXUIElementSetMessagingTimeout(system.0 .0, 0.3);
        loop {
            match system.ask("AXFocusedUIElement") {
                Err(CANNOT_COMPLETE) if Instant::now() < give_up => sleep(Duration::from_millis(50)),
                answer => return answer.ok().map(Field),
            }
        }
    }
}

impl Field {
    fn ask(&self, name: &str) -> Result<Owned, i32> {
        let name = NSString::from_str(name);
        let mut value = null();
        let error = unsafe { AXUIElementCopyAttributeValue(self.0 .0, &*name as *const _ as Ref, &mut value) };
        if error == 0 && !value.is_null() { Ok(Owned(value)) } else { Err(error) }
    }

    fn get(&self, name: &str) -> Option<Owned> {
        self.ask(name).ok()
    }

    fn selection(&self) -> Option<Range> {
        let value = self.get("AXSelectedTextRange")?;
        let mut range = Range::default();
        let ok = unsafe { CFGetTypeID(value.0) == AXValueGetTypeID() && AXValueGetValue(value.0, RANGE, &mut range) != 0 };
        ok.then_some(range)
    }

    /// Up to `max` UTF-16 units of the text before the cursor.
    pub fn before_cursor(&self, max: usize) -> Option<String> {
        let cursor = self.selection()?.start;
        let start = (cursor - max as isize).max(0);
        let range = Range { start, len: cursor - start };
        if range.len <= 0 {
            return Some(String::new());
        }
        let name = NSString::from_str("AXStringForRange");
        let mut value = null();
        unsafe {
            let range = Owned(AXValueCreate(RANGE, &range));
            let error = AXUIElementCopyParameterizedAttributeValue(self.0 .0, &*name as *const _ as Ref, range.0, &mut value);
            (error == 0 && !value.is_null()).then(|| Owned(value))?.text()
        }
    }

    pub fn selected_text(&self) -> Option<String> {
        self.get("AXSelectedText")?.text()
    }

    /// Replaces the selection. False if the app doesn't support it, or only says that it does.
    pub fn replace_selected(&self, text: &str) -> bool {
        let Some(before) = self.selected_text() else { return false };
        let name = NSString::from_str("AXSelectedText");
        let name = &*name as *const _ as Ref;
        let text = NSString::from_str(text);
        unsafe {
            let mut settable = 0;
            if AXUIElementIsAttributeSettable(self.0 .0, name, &mut settable) != 0 || settable == 0
                || AXUIElementSetAttributeValue(self.0 .0, name, &*text as *const _ as Ref) != 0
            {
                return false;
            }
        }
        self.selected_text().is_none_or(|now| now != before)
    }
}
