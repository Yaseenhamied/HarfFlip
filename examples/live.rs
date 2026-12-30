//! End-to-end check. Start harfflip.exe first; this opens its own text box and presses real keys in it.
//! Stops at once if its window loses focus, so nothing is typed elsewhere.
use std::{mem::{size_of, zeroed}, ptr::{null, null_mut}, time::{Duration, Instant}};
use windows_sys::{w, Win32::{Foundation::*, System::{DataExchange::*, LibraryLoader::GetModuleHandleW, Memory::*},
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*}}};

unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT { DefWindowProcW(h, m, w, l) }

unsafe fn pump(ms: u64) {
    let end = Instant::now() + Duration::from_millis(ms);
    let mut m: MSG = zeroed();
    while Instant::now() < end {
        while PeekMessageW(&mut m, null_mut(), 0, 0, PM_REMOVE) != 0 { TranslateMessage(&m); DispatchMessageW(&m); }
        std::thread::sleep(Duration::from_millis(2));
    }
}
unsafe fn clip_text(owner: HWND) -> Option<Vec<u16>> {
    if OpenClipboard(owner) == 0 { return None }
    let h = GetClipboardData(13);
    let r = if h.is_null() { None } else {
        let p = GlobalLock(h) as *const u16; let mut n = 0; while *p.add(n) != 0 { n += 1 }
        let v = std::slice::from_raw_parts(p, n).to_vec(); GlobalUnlock(h); Some(v)
    };
    CloseClipboard(); r
}
struct T { top: HWND, edit: HWND, failed: u32 }
impl T {
    unsafe fn ev(&self, scan: u16, flags: u32) {
        if GetForegroundWindow() != self.top { println!("ABORT: test window lost focus"); std::process::exit(2); }
        let i = INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: 0, wScan: scan, dwFlags: KEYEVENTF_SCANCODE | flags, time: 0, dwExtraInfo: 0 } } };
        SendInput(1, &i, size_of::<INPUT>() as i32);
        pump(12);
    }
    unsafe fn tap(&self, scan: u16) { self.ev(scan, 0); self.ev(scan, KEYEVENTF_KEYUP); }
    unsafe fn keys(&self, s: &[u16]) { for k in s { self.tap(*k) } }
    unsafe fn win_space(&self, times: u32) {
        self.ev(0x5B, KEYEVENTF_EXTENDEDKEY);
        for _ in 0..times { self.tap(0x39); pump(120); }
        // The Win key was physically "held" until here.
        self.ev(0x5B, KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP);
        pump(150);
    }
    unsafe fn shift(&self, scan: u16) {
        self.ev(0x2A, 0);
        self.ev(scan, KEYEVENTF_EXTENDEDKEY); self.ev(scan, KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP);
        self.ev(0x2A, KEYEVENTF_KEYUP);
    }
    unsafe fn double_click(&self) {
        let (mut p, mut r): (POINT, RECT) = (zeroed(), zeroed()); GetCursorPos(&mut p); GetWindowRect(self.edit, &mut r);
        SetCursorPos(r.left + 8, r.top + 8); pump(600);
        for f in [MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP] {
            let i = INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dx: 0, dy: 0, mouseData: 0, dwFlags: f, time: 0, dwExtraInfo: 0 } } };
            SendInput(1, &i, size_of::<INPUT>() as i32); pump(30);
        }
        SetCursorPos(p.x, p.y); pump(30);
    }
    unsafe fn text(&self) -> String {
        let mut b = [0u16; 256];
        let n = SendMessageW(self.edit, WM_GETTEXT, 256, b.as_mut_ptr() as _);
        String::from_utf16_lossy(&b[..n as usize])
    }
    unsafe fn reset(&self, l: HKL) {
        self.tap(0x01); // Esc: makes harfflip forget
        SetWindowTextW(self.edit, w!(""));
        ActivateKeyboardLayout(l, 0);
        pump(80);
    }
    unsafe fn check(&mut self, name: &str, want: &str) {
        let got = self.text();
        if got != want { self.failed += 1 }
        println!("{} {name}: {got:?}{}", if got == want { "ok  " } else { "FAIL" }, if got == want { String::new() } else { format!(" wanted {want:?}") });
    }
    unsafe fn check_arabic(&mut self, name: &str, want: bool) {
        let got = GetKeyboardLayout(0) as isize & 0x3ff == 1;
        if got != want { self.failed += 1 }
        println!("{} {name}: arabic={got}", if got == want { "ok  " } else { "FAIL" });
    }
}
fn main() { unsafe {
    let inst = GetModuleHandleW(null());
    let mut c: WNDCLASSW = zeroed(); c.lpfnWndProc = Some(proc); c.hInstance = inst; c.lpszClassName = w!("FlipLive"); RegisterClassW(&c);
    let top = CreateWindowExW(WS_EX_TOPMOST, w!("FlipLive"), w!("HarfFlip live test - please don't type"), WS_OVERLAPPEDWINDOW | WS_VISIBLE, 200, 200, 600, 120, null_mut(), null_mut(), inst, null());
    let edit = CreateWindowExW(0, w!("EDIT"), null(), WS_CHILD | WS_VISIBLE, 0, 0, 580, 60, top, null_mut(), inst, null());
    SetForegroundWindow(top); pump(200);
    if GetForegroundWindow() != top { println!("ABORT: could not get focus"); std::process::exit(2); }
    SetFocus(edit); pump(100);
    let original = GetKeyboardLayout(0);
    let mut l = [null_mut(); 16]; let n = GetKeyboardLayoutList(16, l.as_mut_ptr()) as usize;
    let ar = *l[..n].iter().find(|h| **h as isize & 0x3ff == 1).unwrap();
    let en = *l[..n].iter().find(|h| **h as isize & 0x3ff == 9).unwrap();
    let mut t = T { top, edit, failed: 0 };
    const MARHABA: [u16; 5] = [0x26, 0x2F, 0x19, 0x21, 0x23];
    const HELLO: [u16; 5] = [0x23, 0x12, 0x26, 0x26, 0x18];

    t.reset(en); t.keys(&MARHABA); t.check("typed on English", "lvpfh");
    t.win_space(1); t.check("flipped to Arabic", "مرحبا"); t.check_arabic("keyboard switched", true);
    t.keys(&[0x39, 0x23]); t.check("typing continues in Arabic", "مرحبا ا");
    t.win_space(1); t.check("flipped back, including new keys", "lvpfh h"); t.check_arabic("keyboard switched back", false);

    t.reset(ar); t.keys(&HELLO); t.check("typed on Arabic", "اثممخ");
    t.win_space(1); t.check("flipped to English", "hello");
    t.win_space(2); t.check("Win held, Space twice = no change", "hello");

    t.reset(ar); t.keys(&[0x30, 0x30]); t.check("lam-alef twice", "لالا");
    t.win_space(1); t.check("lam-alef is one key", "bb");
    t.reset(en); t.keys(&[0x26, 0x2F, 0x2D, 0x0E, 0x19]); t.win_space(1); t.check("after a correction", "مرح");

    t.reset(en); t.ev(0x2A, 0); t.tap(0x23); t.ev(0x2A, KEYEVENTF_KEYUP); t.tap(0x17);
    t.win_space(1); t.win_space(1); t.check("capital survives round trip", "Hi");
    t.tap(0x3A); t.reset(en); t.keys(&[0x23, 0x17]); t.check("caps lock", "HI");
    t.win_space(1); t.win_space(1); t.check("caps lock survives round trip", "HI"); t.tap(0x3A);

    // A click moves the cursor: must forget, and leave Win+Space to Windows.
    t.reset(en); t.keys(&HELLO);
    let (mut p, mut r): (POINT, RECT) = (zeroed(), zeroed()); GetCursorPos(&mut p); GetWindowRect(edit, &mut r);
    SetCursorPos(r.left + 5, r.top + 8); pump(30);
    for f in [MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP] {
        let i = INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dx: 0, dy: 0, mouseData: 0, dwFlags: f, time: 0, dwExtraInfo: 0 } } };
        SendInput(1, &i, size_of::<INPUT>() as i32); pump(40);
    }
    SetCursorPos(p.x, p.y);
    t.win_space(1); t.check("untouched after a click", "hello");

    // Selected text. The clipboard must end up as it was; its contents are never printed.
    let (clip, formats) = (clip_text(top), CountClipboardFormats());
    t.reset(en); t.keys(&MARHABA); t.shift(0x47); t.win_space(1); pump(1000);
    t.check("Shift+Home selection flipped", "مرحبا"); t.check_arabic("keyboard switched", true);
    t.reset(en); t.keys(&HELLO); t.tap(0x39); t.keys(&MARHABA);
    for _ in 0..5 { t.shift(0x4B) }
    t.win_space(1); pump(1000); t.check("only the selected part", "hello مرحبا");
    t.reset(ar); t.keys(&HELLO); t.double_click(); t.win_space(1); pump(1000);
    t.check("double-clicked word flipped", "hello"); t.check_arabic("keyboard switched", false);
    // Looked like a selection, but the box is empty.
    t.reset(en); t.shift(0x47); t.win_space(1); pump(800);
    t.check("empty selection", ""); t.check_arabic("still switches language", true);
    let same = clip_text(top) == clip;
    println!("{} clipboard text restored (formats {formats} -> {})", if same { "ok  " } else { t.failed += 1; "FAIL" }, CountClipboardFormats());

    pump(300);
    println!("{} Start menu stayed closed", if GetForegroundWindow() == top { "ok  " } else { t.failed += 1; "FAIL" });
    ActivateKeyboardLayout(original, 0);
    println!("failed: {}", t.failed);
    std::process::exit(t.failed.min(1) as i32);
} }
