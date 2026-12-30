//! HarfFlip: press Win+Space to flip what you just typed between Arabic and English.
#![windows_subsystem = "windows"]
mod clipboard;
mod convert;
mod layout;
mod typed;

use convert::History;
use layout::{Key, Layout, Output};
use std::{
    cell::RefCell,
    mem::{size_of, zeroed},
    ptr::{null, null_mut},
    sync::Mutex,
    thread::{sleep, spawn},
    time::{Duration, Instant},
};
use typed::Typed;
use windows_sys::{
    w,
    Win32::{
        Foundation::*,
        System::{LibraryLoader::GetModuleHandleW, Registry::*, Threading::CreateMutexW},
        UI::{Input::{KeyboardAndMouse::*, *}, Shell::*, WindowsAndMessaging::*},
    },
};

/// Marks our own simulated keys so the hook ignores them.
const OURS: usize = 0x464C_4950;
const WM_FLIP: u32 = WM_APP + 1;
const WM_TRAY: u32 = WM_APP + 2;
// From winuser.h; windows-sys keeps these with the common controls.
const EM_REPLACESEL: u32 = 0x00C2;
const ES_READONLY: i32 = 0x0800;
const MENU_PAUSE: usize = 1;
const MENU_AUTOSTART: usize = 2;
const MENU_EXIT: usize = 3;
const RUN_KEY: *const u16 = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const APP: *const u16 = w!("HarfFlip");

#[derive(Default)]
struct State {
    hwnd: isize,
    typed: Typed,
    last_arabic: Layout,
    last_other: Layout,
    /// We already told Windows the Win key is up, though the finger may still be on it.
    win_taken: bool,
    space_taken: bool,
    after_dead_key: bool,
    /// Windows where the last thing done looked like selecting text (drag, double-click,
    /// Shift+arrow, Ctrl+A). Per window, so leaving and coming back doesn't lose it.
    selected_in: Vec<isize>,
    /// The window where everything was selected with Ctrl+A, if that was the last thing done there.
    all_selected_in: isize,
    last_click: Option<(Instant, POINT)>,
    paused: bool,
    taskbar_created: u32,
}

/// Held while a selection is being replaced, so a quick second flip waits its turn.
static REPLACING: Mutex<()> = Mutex::new(());
static HISTORY: Mutex<History> = Mutex::new(History::new());

impl State {
    fn set_selected(&mut self, window: isize, selected: bool) {
        self.selected_in.retain(|w| *w != window);
        if self.all_selected_in == window {
            self.all_selected_in = 0;
        }
        if selected {
            self.selected_in.push(window);
            if self.selected_in.len() > 100 {
                self.selected_in.remove(0); // mostly windows that have closed since
            }
        }
    }
}

thread_local!(static STATE: RefCell<State> = RefCell::default());

fn main() {
    unsafe {
        CreateMutexW(null(), 0, w!("HarfFlip.SingleInstance"));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return;
        }
        let list = layout::installed();
        if !list.iter().any(|l| layout::is_arabic(*l)) || list.iter().all(|l| layout::is_arabic(*l)) {
            MessageBoxW(null_mut(),
                w!("HarfFlip needs an Arabic keyboard and one other keyboard (such as English).\n\nAdd them in Settings > Time & language > Language & region, then start HarfFlip again."),
                APP, MB_ICONWARNING);
            return;
        }

        let inst = GetModuleHandleW(null());
        let mut class: WNDCLASSW = zeroed();
        class.lpfnWndProc = Some(window_proc);
        class.hInstance = inst;
        class.lpszClassName = APP;
        RegisterClassW(&class);
        let hwnd = CreateWindowExW(0, APP, APP, 0, 0, 0, 0, 0, null_mut(), null_mut(), inst, null());
        STATE.with_borrow_mut(|s| {
            s.hwnd = hwnd as isize;
            s.taskbar_created = RegisterWindowMessageW(w!("TaskbarCreated"));
        });

        // Clicks move the cursor, so we need to hear about them. Raw input, unlike a
        // mouse hook, cannot slow the mouse down.
        let listen = |page, usage| {
            let device = RAWINPUTDEVICE { usUsagePage: page, usUsage: usage, dwFlags: RIDEV_INPUTSINK, hwndTarget: hwnd };
            RegisterRawInputDevices(&device, 1, size_of::<RAWINPUTDEVICE>() as u32) != 0
        };
        let mouse_ok = listen(1, 2);
        listen(0x0D, 0x04); // touchscreen, if there is one
        listen(0x0D, 0x02); // pen
        let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_hook), inst, 0);
        if !mouse_ok || hook.is_null() {
            MessageBoxW(null_mut(), w!("HarfFlip could not start listening to the keyboard and mouse."), APP, MB_ICONERROR);
            return;
        }
        tray(hwnd, NIM_ADD);

        let mut msg: MSG = zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            DispatchMessageW(&msg);
        }
        UnhookWindowsHookEx(hook);
        tray(hwnd, NIM_DELETE);
    }
}

// ---------------------------------------------------------------- keyboard

unsafe extern "system" fn keyboard_hook(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let kb = &*(lp as *const KBDLLHOOKSTRUCT);
        let down = wp as u32 == WM_KEYDOWN || wp as u32 == WM_SYSKEYDOWN;
        // OURS is checked first: SendInput can re-enter this hook while STATE is borrowed.
        if kb.dwExtraInfo != OURS {
            let swallow = STATE.with(|s| s.try_borrow_mut().is_ok_and(|mut s| on_key(&mut s, kb, down)));
            if swallow {
                return 1;
            }
        }
    }
    CallNextHookEx(null_mut(), code, wp, lp)
}

/// Returns true to hide the key from Windows and every other app.
unsafe fn on_key(s: &mut State, kb: &KBDLLHOOKSTRUCT, down: bool) -> bool {
    let vk = kb.vkCode as u16;
    let is_win = vk == VK_LWIN || vk == VK_RWIN;
    if !down {
        if is_win {
            s.win_taken = false;
        }
        return vk == VK_SPACE && std::mem::take(&mut s.space_taken);
    }
    if s.paused {
        return false;
    }
    if is_win {
        return s.win_taken; // auto-repeat of a Win key we already released
    }
    if matches!(vk, VK_SHIFT | VK_CONTROL | VK_MENU | VK_LSHIFT..=VK_RMENU | VK_CAPITAL | VK_NUMLOCK) {
        return false;
    }
    // Dummy keys that other tools send with Win to keep the Start menu closed. They type nothing.
    if matches!(vk, 0x07 | 0xE8 | 0xFF) {
        return false;
    }

    let (window, current) = focus();
    if window != s.typed.window {
        s.typed.clear();
        s.typed.window = window;
    }
    let shift = held(VK_SHIFT);
    let (ctrl, alt) = (held(VK_CONTROL), held(VK_MENU));
    let win = held(VK_LWIN) || held(VK_RWIN);

    if vk == VK_SPACE && (win || s.win_taken) {
        if s.space_taken {
            return true; // auto-repeat
        }
        // Nothing to flip, or Win+Shift+Space: leave Windows' own language switch alone.
        let selection = s.selected_in.contains(&(GetForegroundWindow() as isize)) && !in_terminal();
        if (s.typed.is_empty() && !selection) || shift || ctrl || alt {
            return s.win_taken;
        }
        s.space_taken = true;
        s.win_taken = true;
        release_win();
        PostMessageW(s.hwnd as _, WM_FLIP, 0, 0);
        return true;
    }
    s.win_taken = false;
    // Copying, formatting, saving or switching windows leaves the selection as it is.
    let keeps_selection = win || (alt && !ctrl)
        || (ctrl && !alt && matches!(vk, VK_C | VK_INSERT | VK_B | VK_I | VK_U | VK_S | VK_TAB));
    if !keeps_selection {
        let window = GetForegroundWindow() as isize;
        let all = ctrl && !alt && vk == VK_A;
        s.set_selected(window, all || (shift && (VK_PRIOR..=VK_DOWN).contains(&vk)));
        if all {
            s.all_selected_in = window;
        }
    }

    if win || (ctrl != alt) {
        s.typed.clear(); // a shortcut: may have pasted, undone or moved something
        return false;
    }
    if current != s.typed.layout {
        s.typed.clear();
        s.typed.layout = current;
    }
    if vk == VK_BACK {
        s.typed.backspace();
        return false;
    }

    let scan = if kb.scanCode != 0 { kb.scanCode } else { MapVirtualKeyExW(kb.vkCode, MAPVK_VK_TO_VSC, current as _) };
    let key = Key { scan, shift, altgr: ctrl && alt, caps: GetKeyState(VK_CAPITAL as i32) & 1 != 0 };
    let numpad = (VK_NUMPAD0..=VK_DIVIDE).contains(&vk);
    let output = if numpad {
        layout::translate_vk(kb.vkCode, key, current)
    } else if vk == VK_PACKET || kb.flags & LLKHF_EXTENDED != 0 {
        Output::Nothing
    } else {
        layout::translate(key, current)
    };
    let after_dead_key = std::mem::take(&mut s.after_dead_key);
    match output {
        Output::Text(text) if !after_dead_key => s.typed.push((!numpad).then_some(key), text),
        // Enter, Tab, arrows, Esc... the cursor is no longer right after the text we know.
        // Accents also reset: we can't be sure how many letters they produced.
        other => {
            s.after_dead_key = matches!(other, Output::Dead(_));
            s.typed.clear();
        }
    }
    false
}

unsafe fn flip() {
    if STATE.with_borrow(|s| s.typed.is_empty()) {
        return flip_selection();
    }
    let Some((window, target, change)) = STATE.with_borrow_mut(|s| {
        if s.typed.is_empty() {
            return None;
        }
        let from = s.typed.layout;
        let to_arabic = !layout::is_arabic(from);
        let target = pick_layout(s, to_arabic)?;
        if to_arabic { s.last_other = from } else { s.last_arabic = from }
        let before = s.typed.text();
        let change = s.typed.flip(target);
        remember((before, from), (change.text.clone(), target));
        Some((s.typed.window, target, change))
    }) else { return };

    // Switch the keyboard too, so the next letter is already in the right language.
    PostMessageW(window as _, WM_INPUTLANGCHANGEREQUEST, 0, target);

    let mut keys = Vec::new();
    // Typing one odd character first dismisses any autocomplete suggestion (address bars,
    // Excel) that would otherwise swallow the first Backspace. It is then erased too.
    unicode(&mut keys, 0x202F);
    for _ in 0..=change.erase {
        keys.push(input(VK_BACK, 0x0E, 0));
        keys.push(input(VK_BACK, 0x0E, KEYEVENTF_KEYUP));
    }
    for unit in change.text.encode_utf16() {
        unicode(&mut keys, unit);
    }
    send(&keys);
}

fn remember(before: (String, Layout), after: (String, Layout)) {
    if let Ok(mut history) = HISTORY.lock() {
        history.remember(before, after);
    }
}

/// The keyboard to use for Arabic / not Arabic: the one last used, else the first installed.
fn pick_layout(s: &State, arabic: bool) -> Option<Layout> {
    let list = layout::installed();
    let preferred = if arabic { s.last_arabic } else { s.last_other };
    list.iter().copied().find(|l| *l == preferred)
        .or_else(|| list.iter().copied().find(|l| layout::is_arabic(*l) == arabic))
}

unsafe fn flip_selection() {
    let (window, current) = focus();
    let Some((hwnd, arabic, other, all)) = STATE.with_borrow_mut(|s| {
        let top = GetForegroundWindow() as isize;
        let all = s.all_selected_in == top;
        s.set_selected(top, false); // pasting will replace it
        if layout::is_arabic(current) { s.last_arabic = current } else { s.last_other = current }
        Some((s.hwnd, pick_layout(s, true)?, pick_layout(s, false)?, all))
    }) else { return };
    // Copying waits on other programs. Doing that here would stall the keyboard for everyone.
    spawn(move || {
        let _turn = REPLACING.lock();
        match unsafe { replace_selection(hwnd, arabic, other, all) } {
            Some(target) => unsafe { PostMessageW(window as _, WM_INPUTLANGCHANGEREQUEST, 0, target); },
            // No text was selected after all: hand Win+Space back to Windows.
            None => unsafe {
                send(&[
                    input(VK_LWIN, 0x5B, KEYEVENTF_EXTENDEDKEY),
                    input(VK_SPACE, 0x39, 0),
                    input(VK_SPACE, 0x39, KEYEVENTF_KEYUP),
                    input(VK_LWIN, 0x5B, KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP),
                ])
            },
        }
    });
}

/// Returns the layout the text is now in, or None if there was nothing to flip.
unsafe fn replace_selection(hwnd: isize, arabic: Layout, other: Layout, all: bool) -> Option<Layout> {
    let saved = clipboard::save(hwnd)?;
    let before = clipboard::version();
    // Ctrl+Insert rather than Ctrl+C, which would stop a running program in a terminal.
    chord(VK_INSERT, 0x52, KEYEVENTF_EXTENDEDKEY);
    let deadline = Instant::now() + Duration::from_millis(800);
    while clipboard::version() == before {
        if Instant::now() > deadline {
            return None; // clipboard untouched, nothing to restore
        }
        sleep(Duration::from_millis(10));
    }
    sleep(Duration::from_millis(30)); // some apps add formats one by one

    let flipped = clipboard::text(hwnd).and_then(|text| {
        // Selecting a whole paragraph often takes its line break along.
        let body = text.trim_end_matches(['\r', '\n']);
        let line_end = match clipboard::word_paragraph_end(hwnd) {
            Some(true) if all => "", // a document always keeps its very last paragraph mark
            Some(true) => "\r\n\r\n", // Word drops the last one when it pastes
            Some(false) => "",
            None => &text[body.len()..],
        };
        let (from, to) = if convert::mostly_arabic(body)? { (arabic, other) } else { (other, arabic) };
        let known = HISTORY.lock().ok().and_then(|h| h.recall(body));
        let (flipped, to) = known.unwrap_or_else(|| {
            let flipped = convert::convert(body, from, to);
            remember((body.to_string(), from), (flipped.clone(), to));
            (flipped, to)
        });
        Some((flipped + line_end, to))
    });
    let mut ours = clipboard::version();
    if let Some((text, _)) = &flipped {
        // Pasting, not typing: line breaks can't send a chat message, and nothing happens
        // on a read-only page instead of triggering its keyboard shortcuts.
        if replace_in_text_box(text) {
            // Done without the clipboard.
        } else if clipboard::set(hwnd, &clipboard::as_contents(text)) {
            ours = clipboard::version();
            if clipboard::wait_until_free(hwnd) {
                chord(VK_V, 0x2F, 0);
                sleep(Duration::from_millis(700)); // the app reads the clipboard in its own time
            }
        }
    }
    if clipboard::version() == ours {
        clipboard::set(hwnd, &saved); // unless the user copied something new meanwhile
    }
    flipped.map(|(_, to)| to)
}

/// Standard Windows text boxes accept a replacement for the selection directly, which can't fail
/// halfway the way a paste can.
unsafe fn replace_in_text_box(text: &str) -> bool {
    let (window, _) = focus();
    let window = window as HWND;
    if class_name(window) != "Edit" || GetWindowLongW(window, GWL_STYLE) & ES_READONLY != 0 {
        return false;
    }
    let text: Vec<u16> = text.encode_utf16().chain([0]).collect();
    let can_undo = 1;
    SendMessageTimeoutW(window, EM_REPLACESEL, can_undo, text.as_ptr() as _, SMTO_ABORTIFHUNG, 2000, null_mut()) != 0
}

unsafe fn class_name(window: HWND) -> String {
    let mut name = [0u16; 64];
    let n = GetClassNameW(window, name.as_mut_ptr(), 64);
    String::from_utf16_lossy(&name[..n.max(0) as usize])
}

unsafe fn chord(vk: u16, scan: u16, flags: u32) {
    send(&[
        input(VK_CONTROL, 0x1D, 0),
        input(vk, scan, flags),
        input(vk, scan, flags | KEYEVENTF_KEYUP),
        input(VK_CONTROL, 0x1D, KEYEVENTF_KEYUP),
    ]);
}

/// Text selected in a terminal can't be replaced, and pasting there could run commands.
unsafe fn in_terminal() -> bool {
    let name = class_name(GetForegroundWindow());
    ["ConsoleWindowClass", "CASCADIA_HOSTING_WINDOW_CLASS", "mintty", "PuTTY"].contains(&name.as_str())
}

/// Lets go of the Win key without the Start menu opening.
unsafe fn release_win() {
    let mut keys = vec![input(0xFF, 0, 0), input(0xFF, 0, KEYEVENTF_KEYUP)];
    for (vk, scan) in [(VK_LWIN, 0x5B), (VK_RWIN, 0x5C)] {
        if held(vk) {
            keys.push(input(vk, scan, KEYEVENTF_KEYUP | KEYEVENTF_EXTENDEDKEY));
        }
    }
    send(&keys);
}

fn input(vk: u16, scan: u16, flags: u32) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: OURS } },
    }
}

fn unicode(keys: &mut Vec<INPUT>, unit: u16) {
    keys.push(input(0, unit, KEYEVENTF_UNICODE));
    keys.push(input(0, unit, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP));
}

unsafe fn send(keys: &[INPUT]) {
    SendInput(keys.len() as u32, keys.as_ptr(), size_of::<INPUT>() as i32);
}

unsafe fn held(vk: u16) -> bool {
    GetAsyncKeyState(vk as i32) < 0
}

/// The control being typed into, and the layout active there (Windows keeps one per app).
unsafe fn focus() -> (isize, Layout) {
    let top = GetForegroundWindow();
    let thread = GetWindowThreadProcessId(top, null_mut());
    let mut info: GUITHREADINFO = zeroed();
    info.cbSize = size_of::<GUITHREADINFO>() as u32;
    GetGUIThreadInfo(thread, &mut info);
    let window = if info.hwndFocus.is_null() { top } else { info.hwndFocus };
    let thread = GetWindowThreadProcessId(window, null_mut());
    (window as isize, GetKeyboardLayout(thread) as Layout)
}

// ---------------------------------------------------------------- window & tray

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_FLIP => flip(),
        WM_INPUT => {
            match pointer_input(lp) {
                Pointer::Mouse(buttons) => on_mouse_button(buttons),
                Pointer::Touch => STATE.with_borrow_mut(|s| s.typed.clear()),
            }
            return DefWindowProcW(hwnd, msg, wp, lp);
        }
        WM_TRAY if matches!(lp as u32, WM_RBUTTONUP | WM_LBUTTONUP) => menu(hwnd),
        WM_DESTROY => PostQuitMessage(0),
        // Explorer restarted: put the icon back.
        _ if msg != 0 && STATE.with(|s| s.try_borrow().is_ok_and(|s| s.taskbar_created == msg)) => tray(hwnd, NIM_ADD),
        _ => return DefWindowProcW(hwnd, msg, wp, lp),
    }
    0
}

unsafe fn on_mouse_button(buttons: u32) {
    const ANY_DOWN: u32 = RI_MOUSE_LEFT_BUTTON_DOWN | RI_MOUSE_RIGHT_BUTTON_DOWN | RI_MOUSE_MIDDLE_BUTTON_DOWN
        | RI_MOUSE_BUTTON_4_DOWN | RI_MOUSE_BUTTON_5_DOWN;
    if buttons & (ANY_DOWN | RI_MOUSE_LEFT_BUTTON_UP) == 0 {
        return;
    }
    let mut at = POINT { x: 0, y: 0 };
    GetCursorPos(&mut at);
    // The window under the pointer: a click on the taskbar says nothing about the document.
    let window = GetAncestor(WindowFromPoint(at), GA_ROOT) as isize;
    let near = |p: POINT| (p.x - at.x).abs() <= 4 && (p.y - at.y).abs() <= 4;
    STATE.with_borrow_mut(|s| {
        if buttons & ANY_DOWN != 0 {
            s.typed.clear();
        }
        if buttons & RI_MOUSE_LEFT_BUTTON_DOWN != 0 {
            let double = s.last_click.is_some_and(|(when, p)| when.elapsed().as_millis() <= GetDoubleClickTime() as u128 && near(p));
            s.set_selected(window, double || held(VK_SHIFT));
            s.last_click = Some((Instant::now(), at));
        }
        if buttons & RI_MOUSE_LEFT_BUTTON_UP != 0 && s.last_click.is_some_and(|(_, p)| !near(p)) {
            // Dragged. The button may have been let go outside the window it started in.
            s.set_selected(GetForegroundWindow() as isize, true);
        }
    });
}

enum Pointer {
    Mouse(u32),
    Touch,
}

unsafe fn pointer_input(lp: LPARAM) -> Pointer {
    let mut header: RAWINPUTHEADER = zeroed();
    let mut size = size_of::<RAWINPUTHEADER>() as u32;
    GetRawInputData(lp as _, RID_HEADER, &mut header as *mut _ as _, &mut size, size_of::<RAWINPUTHEADER>() as u32);
    if header.dwType == RIM_TYPEHID {
        return Pointer::Touch;
    }
    let mut raw: RAWINPUT = zeroed();
    let mut size = size_of::<RAWINPUT>() as u32;
    let n = GetRawInputData(lp as _, RID_INPUT, &mut raw as *mut _ as _, &mut size, size_of::<RAWINPUTHEADER>() as u32);
    Pointer::Mouse(if n == u32::MAX { 0 } else { raw.data.mouse.Anonymous.Anonymous.usButtonFlags as u32 })
}

unsafe fn tray(hwnd: HWND, action: u32) {
    let mut icon: NOTIFYICONDATAW = zeroed();
    icon.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    icon.hWnd = hwnd;
    icon.uFlags = NIF_ICON | NIF_TIP | NIF_MESSAGE;
    icon.uCallbackMessage = WM_TRAY;
    let size = GetSystemMetrics(SM_CXSMICON);
    icon.hIcon = LoadImageW(GetModuleHandleW(null()), 1 as _, IMAGE_ICON, size, size, LR_SHARED) as _;
    for (to, from) in icon.szTip.iter_mut().zip("HarfFlip: Win+Space flips Arabic / English".encode_utf16()) {
        *to = from;
    }
    Shell_NotifyIconW(action, &icon);
}

unsafe fn menu(hwnd: HWND) {
    let check = |on| if on { MF_CHECKED } else { MF_UNCHECKED };
    let paused = STATE.with_borrow(|s| s.paused);
    let menu = CreatePopupMenu();
    AppendMenuW(menu, check(paused), MENU_PAUSE, w!("Pause"));
    AppendMenuW(menu, check(autostart_on()), MENU_AUTOSTART, w!("Start with Windows"));
    AppendMenuW(menu, MF_SEPARATOR, 0, null());
    AppendMenuW(menu, MF_STRING, MENU_EXIT, w!("Exit"));
    let mut at = POINT { x: 0, y: 0 };
    GetCursorPos(&mut at);
    SetForegroundWindow(hwnd); // otherwise the menu won't close on an outside click
    let choice = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, at.x, at.y, 0, hwnd, null());
    DestroyMenu(menu);
    match choice as usize {
        MENU_PAUSE => STATE.with_borrow_mut(|s| {
            s.paused = !paused;
            s.typed.clear();
        }),
        MENU_AUTOSTART => toggle_autostart(),
        MENU_EXIT => {
            DestroyWindow(hwnd);
        }
        _ => {}
    }
}

unsafe fn autostart_on() -> bool {
    RegGetValueW(HKEY_CURRENT_USER, RUN_KEY, APP, RRF_RT_REG_SZ, null_mut(), null_mut(), null_mut()) == ERROR_SUCCESS
}

unsafe fn toggle_autostart() {
    let result = if autostart_on() {
        RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, APP)
    } else {
        let exe = std::env::current_exe().unwrap_or_default();
        let value: Vec<u16> = format!("\"{}\"", exe.display()).encode_utf16().chain([0]).collect();
        RegSetKeyValueW(HKEY_CURRENT_USER, RUN_KEY, APP, REG_SZ, value.as_ptr() as _, value.len() as u32 * 2)
    };
    if result != ERROR_SUCCESS {
        MessageBoxW(null_mut(), w!("Could not change the startup setting."), APP, MB_ICONWARNING);
    }
}
