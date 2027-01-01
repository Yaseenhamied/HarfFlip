//! The Mac app: keyboard listener, menu bar icon and replacing text.
//! Keys are followed on the main thread. Replacing text waits on other apps, so a worker does it.
use crate::{clipboard, convert::{self, History}, field, layout::{self, Key, Layout, Output}, typed::{on_screen, Replacement, Typed}};
use objc2::{class, define_class, msg_send, rc::{autoreleasepool, Retained}, runtime::{AnyObject, NSObject}, sel, ClassType};
use objc2_foundation::{NSString, NSURL};
use std::{
    cell::RefCell,
    ffi::c_void,
    path::PathBuf,
    process::Command,
    ptr::{null, null_mut},
    sync::{atomic::{AtomicBool, AtomicIsize, AtomicUsize, Ordering}, mpsc, OnceLock},
    thread::{sleep, spawn},
    time::Duration,
};

type Ref = *const c_void;
type TapCallback = extern "C" fn(Ref, u32, Ref, *mut c_void) -> Ref;

#[repr(C)]
#[derive(Clone, Copy, PartialEq)]
struct Point {
    x: f64,
    y: f64,
}

#[link(name = "AppKit", kind = "framework")]
extern "C" {}

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn CGEventTapCreate(tap: u32, place: u32, options: u32, events: u64, callback: TapCallback, info: *mut c_void) -> Ref;
    fn CGEventTapEnable(tap: Ref, on: bool);
    fn CGEventGetIntegerValueField(event: Ref, field: u32) -> i64;
    fn CGEventSetIntegerValueField(event: Ref, field: u32, value: i64);
    fn CGEventGetFlags(event: Ref) -> u64;
    fn CGEventSetFlags(event: Ref, flags: u64);
    fn CGEventGetLocation(event: Ref) -> Point;
    fn CGEventSourceCreate(state: i32) -> Ref;
    fn CGEventCreateKeyboardEvent(source: Ref, key: u16, down: bool) -> Ref;
    fn CGEventKeyboardSetUnicodeString(event: Ref, len: usize, text: *const u16);
    fn CGEventPost(tap: u32, event: Ref);
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    static kCFRunLoopCommonModes: Ref;
    fn CFRunLoopGetMain() -> Ref;
    fn CFRunLoopAddSource(run_loop: Ref, source: Ref, mode: Ref);
    fn CFRunLoopAddTimer(run_loop: Ref, timer: Ref, mode: Ref);
    fn CFRunLoopTimerCreate(allocator: Ref, first: f64, every: f64, flags: usize, order: isize,
        callback: extern "C" fn(Ref, *mut c_void), context: *const c_void) -> Ref;
    fn CFMachPortCreateRunLoopSource(allocator: Ref, port: Ref, order: isize) -> Ref;
    fn CFMachPortInvalidate(port: Ref);
    fn CFRelease(object: Ref);
}

extern "C" {
    static _dispatch_main_q: c_void;
    fn dispatch_async_f(queue: Ref, context: *mut c_void, work: extern "C" fn(*mut c_void));
}

/// Marks our own simulated keys so the listener ignores them.
const OURS: i64 = 0x464C_4950;
const SESSION: u32 = 1;

// CGEventType
const LEFT_DOWN: u32 = 1;
const LEFT_UP: u32 = 2;
const RIGHT_DOWN: u32 = 3;
const KEY_DOWN: u32 = 10;
const KEY_UP: u32 = 11;
const FLAGS_CHANGED: u32 = 12;
const OTHER_DOWN: u32 = 25;
const TAP_STOPPED: [u32; 2] = [0xFFFF_FFFE, 0xFFFF_FFFF];

// CGEventField
const CLICKS: u32 = 1;
const REPEAT: u32 = 8;
const KEYCODE: u32 = 9;
const USER_DATA: u32 = 42;

// CGEventFlags
const CAPS: u64 = 0x1_0000;
const SHIFT: u64 = 0x2_0000;
const CONTROL: u64 = 0x4_0000;
const OPTION: u64 = 0x8_0000;
const COMMAND: u64 = 0x10_0000;
const GLOBE: u64 = 0x80_0000;

const SPACE: u32 = 49;
const BACKSPACE: u32 = 51;
const KEY_A: u32 = 0;
const KEY_C: u32 = 8;
const KEY_V: u32 = 9;
/// Save, copy, bold, italic, underline, Tab and ` (switch app or window) keep the selection.
const KEEPS_SELECTION: [u32; 7] = [1, KEY_C, 11, 34, 32, 48, 50];
/// Home, Page Up, End, Page Down and the arrows.
const MOVES: [u32; 8] = [115, 116, 119, 121, 123, 124, 125, 126];

#[derive(Default)]
struct State {
    /// `typed.window` holds the app being typed into.
    typed: Typed,
    last_arabic: Layout,
    last_other: Layout,
    space_taken: bool,
    /// Letting go of fn (🌐 on newer Macs) may make macOS switch language as if it was pressed alone. Then
    /// `SHOULD_BE` has the language to go back to.
    after_globe: bool,
    after_dead_key: bool,
    /// Apps where the last thing done looked like selecting text. Only needed for apps that
    /// don't tell us what is selected.
    selected_in: Vec<i32>,
    pressed_at: Option<Point>,
    paused: bool,
    taps: Vec<Ref>,
}

impl State {
    fn set_selected(&mut self, app: i32, selected: bool) {
        self.selected_in.retain(|a| *a != app);
        if selected {
            self.selected_in.push(app);
        }
    }
}

thread_local! {
    static STATE: RefCell<State> = RefCell::default();
    static MENU: RefCell<Option<Menu>> = const { RefCell::new(None) };
}

/// The parts of the menu bar icon that show whether HarfFlip can work.
struct Menu {
    button: Retained<AnyObject>,
    status: Retained<AnyObject>,
    actions: Retained<Actions>,
    listening: bool,
}

enum Job {
    Typed { before: String, from: Layout, change: Replacement, target: Layout },
    /// `marked`: it looked like the user selected something.
    Selection { arabic: Layout, other: Layout, marked: bool, touched: usize },
}
static SHOULD_BE: AtomicIsize = AtomicIsize::new(0);
/// Counts real key presses and clicks. If it moves while we wait for a slow app, the selection may
/// have moved too.
static TOUCHED: AtomicUsize = AtomicUsize::new(0);
/// If everything is fine from the start, there is no need for a message.
static FIRST_CHECK: AtomicBool = AtomicBool::new(true);
static WORKER: OnceLock<mpsc::Sender<Job>> = OnceLock::new();

/// How HarfFlip asks a fresh copy of itself whether the permission is there.
const ASK: &str = "--allowed";
/// Opened by the previous copy, right after the permission was given.
const NOW_ALLOWED: &str = "--now-allowed";

pub fn main() {
    if started_with(ASK) {
        std::process::exit(!field::allowed() as i32);
    }
    autoreleasepool(|_| unsafe {
        let app: Retained<AnyObject> = msg_send![class!(NSApplication), sharedApplication];
        let menu_bar_only: isize = 1;
        let _: bool = msg_send![&*app, setActivationPolicy: menu_bar_only];

        let list = layout::installed();
        if !list.iter().any(|l| layout::is_arabic(*l)) || list.iter().all(|l| layout::is_arabic(*l)) {
            return alert(&app, "HarfFlip needs two keyboards",
                "Add an Arabic keyboard and one other (such as English) in System Settings > Keyboard > Input Sources, then open HarfFlip again.");
        }
        if std::env::current_exe().is_ok_and(|p| p.to_string_lossy().contains("/AppTranslocation/")) {
            return alert(&app, "Move HarfFlip first", "Drag HarfFlip to your Applications folder, then open it from there.");
        }

        let (send, jobs) = mpsc::channel();
        let _ = WORKER.set(send);
        spawn(move || work(jobs));
        add_menu();
        field::ask_permission();
        // Starts listening once the user has allowed it, and stops if they take that back: a
        // listener left running without permission can freeze the keyboard.
        let timer = CFRunLoopTimerCreate(null(), 0.0, 1.0, 0, 0, check_permission, null());
        CFRunLoopAddTimer(CFRunLoopGetMain(), timer, kCFRunLoopCommonModes);
        let _: () = msg_send![&*app, run];
    });
}

unsafe fn alert(app: &AnyObject, title: &str, text: &str) {
    let alert: Retained<AnyObject> = msg_send![class!(NSAlert), new];
    let _: () = msg_send![&*alert, setMessageText: &*NSString::from_str(title)];
    let _: () = msg_send![&*alert, setInformativeText: &*NSString::from_str(text)];
    let _: () = msg_send![app, activateIgnoringOtherApps: true];
    let _: isize = msg_send![&*alert, runModal];
}

extern "C" fn check_permission(_: Ref, _: *mut c_void) {
    let allowed = field::allowed();
    let listening = STATE.with_borrow_mut(|s| unsafe {
        if allowed && s.taps.is_empty() {
            let keys = tap(0, [KEY_DOWN, KEY_UP, FLAGS_CHANGED].as_slice(), on_key_event);
            // Clicks move the cursor, so we need to hear about them. Only listening, unlike for
            // keys, cannot slow the mouse down.
            let mouse = tap(1, [LEFT_DOWN, LEFT_UP, RIGHT_DOWN, OTHER_DOWN].as_slice(), on_mouse_event);
            s.taps = [keys, mouse].into_iter().flatten().collect();
            if s.taps.len() == 2 {
                return true;
            }
        } else if allowed {
            return true;
        }
        if !allowed {
            reopen_if_allowed();
        }
        for tap in s.taps.drain(..) {
            CFMachPortInvalidate(tap);
            CFRelease(tap);
        }
        s.typed.clear();
        false
    });
    autoreleasepool(|_| show_listening(listening));
}

fn started_with(option: &str) -> bool {
    std::env::args().nth(1).is_some_and(|a| a == option)
}

/// macOS may keep telling a running app "no" after the user has allowed it, but a new process gets
/// the current answer.
fn reopen_if_allowed() {
    if started_with(NOW_ALLOWED) {
        return; // once is enough: never go round in circles
    }
    let (Ok(exe), Some(app)) = (std::env::current_exe(), app_folder()) else { return };
    if Command::new(exe).arg(ASK).status().is_ok_and(|s| s.success())
        && Command::new("/usr/bin/open").arg("-n").arg(app).args(["--args", NOW_ALLOWED]).status().is_ok_and(|s| s.success())
    {
        std::process::exit(0);
    }
}

/// Without the permission the shortcut does nothing, so the icon has to say so.
fn show_listening(listening: bool) {
    MENU.with_borrow_mut(|menu| unsafe {
        let Some(menu) = menu.as_mut().filter(|m| m.listening != listening) else { return };
        menu.listening = listening;
        let (title, status) = if listening { (TITLE, READY) } else { (TITLE_WAITING, WAITING) };
        let _: () = msg_send![&*menu.button, setTitle: &*NSString::from_str(title)];
        let _: () = msg_send![&*menu.status, setTitle: &*NSString::from_str(status)];
        if listening && (started_with(NOW_ALLOWED) || !FIRST_CHECK.load(Ordering::Relaxed)) {
            // From a timer of its own: a message opened right here would stop the permission
            // checks until it is closed.
            let none: Option<&AnyObject> = None;
            let _: () = msg_send![&*menu.actions, performSelector: sel!(ready:), withObject: none, afterDelay: 0.0f64];
        }
    });
    FIRST_CHECK.store(false, Ordering::Relaxed);
}

unsafe fn tap(only_listen: u32, events: &[u32], callback: TapCallback) -> Option<Ref> {
    let mask = events.iter().fold(0, |mask, e| mask | 1 << e);
    let tap = CGEventTapCreate(SESSION, 0, only_listen, mask, callback, null_mut());
    if tap.is_null() {
        return None;
    }
    let source = CFMachPortCreateRunLoopSource(null(), tap, 0);
    CFRunLoopAddSource(CFRunLoopGetMain(), source, kCFRunLoopCommonModes);
    CFRelease(source);
    Some(tap)
}

/// macOS turns a listener off if it was ever slow to answer. Keys were missed, so start over.
fn restart_taps() {
    STATE.with(|s| {
        if let Ok(mut s) = s.try_borrow_mut() {
            s.typed.clear();
            s.taps.iter().for_each(|tap| unsafe { CGEventTapEnable(*tap, true) });
        }
    });
}

// ---------------------------------------------------------------- keyboard & mouse

extern "C" fn on_key_event(_: Ref, kind: u32, event: Ref, _: *mut c_void) -> Ref {
    if TAP_STOPPED.contains(&kind) {
        restart_taps();
        return event;
    }
    unsafe {
        if CGEventGetIntegerValueField(event, USER_DATA) == OURS {
            return event;
        }
    }
    let swallow = autoreleasepool(|_| STATE.with(|s| s.try_borrow_mut().is_ok_and(|mut s| unsafe {
        if kind == FLAGS_CHANGED {
            on_modifiers(&mut s, CGEventGetFlags(event));
            return false;
        }
        on_key(&mut s, event, kind == KEY_DOWN)
    })));
    if swallow { null() } else { event }
}

fn on_modifiers(s: &mut State, flags: u64) {
    if flags & GLOBE != 0 {
        return;
    }
    if std::mem::take(&mut s.after_globe) {
        spawn(|| {
            sleep(Duration::from_millis(250));
            switch_to(SHOULD_BE.load(Ordering::Relaxed));
        });
    }
}

/// Returns true to hide the key from every app.
unsafe fn on_key(s: &mut State, event: Ref, down: bool) -> bool {
    let code = CGEventGetIntegerValueField(event, KEYCODE) as u32;
    let repeat = CGEventGetIntegerValueField(event, REPEAT) != 0;
    let flags = CGEventGetFlags(event);
    let on = |flag| flags & flag != 0;
    let (shift, control, option, command) = (on(SHIFT), on(CONTROL), on(OPTION), on(COMMAND));

    if !down {
        return code == SPACE && std::mem::take(&mut s.space_taken);
    }
    if s.paused {
        return false;
    }
    let app = front_app();
    if app as isize != s.typed.window {
        s.typed.clear();
        s.typed.window = app as isize;
    }
    let current = layout::current();

    if code == SPACE {
        if repeat && s.space_taken {
            return true;
        }
        let globe = on(GLOBE) && !(shift || control || option || command);
        // For keyboards without an fn key, such as most not made by Apple.
        let backup = control && option && command && !shift;
        if globe || backup {
            s.space_taken = true;
            let target = flip(s, app, current);
            if globe {
                SHOULD_BE.store(target.unwrap_or(current), Ordering::Relaxed);
                s.after_globe = true;
            }
            return true;
        }
    }

    TOUCHED.fetch_add(1, Ordering::Relaxed);
    let moves = MOVES.contains(&code);
    if !(command && KEEPS_SELECTION.contains(&code)) {
        s.set_selected(app, (command && code == KEY_A) || (shift && moves));
    }
    if command || control || moves || (code == BACKSPACE && option) {
        s.typed.clear(); // may have pasted, undone or moved something
        return false;
    }
    if current != s.typed.layout {
        s.typed.clear();
        s.typed.layout = current;
    }
    if code == BACKSPACE {
        s.typed.backspace();
        return false;
    }

    let key = Key { scan: code, shift, altgr: option, caps: on(CAPS) };
    let numpad = (65..=92).contains(&code);
    let output = layout::translate(key, current);
    let after_dead_key = std::mem::take(&mut s.after_dead_key);
    match output {
        // Holding a letter down opens the accent menu in some apps and repeats in others, so we
        // can't know what ended up on screen.
        Output::Text(text) if repeat && text.chars().any(char::is_alphabetic) => s.typed.clear(),
        Output::Text(text) if !after_dead_key => s.typed.push((!numpad).then_some(key), text),
        // Enter, Tab, Esc... the cursor is no longer right after the text we know.
        // Accents also reset: we can't be sure how many letters they produced.
        other => {
            s.after_dead_key = matches!(other, Output::Dead(_));
            s.typed.clear();
        }
    }
    false
}

extern "C" fn on_mouse_event(_: Ref, kind: u32, event: Ref, _: *mut c_void) -> Ref {
    if TAP_STOPPED.contains(&kind) {
        restart_taps();
        return event;
    }
    autoreleasepool(|_| STATE.with(|s| unsafe {
        let Ok(mut s) = s.try_borrow_mut() else { return };
        let at = CGEventGetLocation(event);
        if kind != LEFT_UP {
            TOUCHED.fetch_add(1, Ordering::Relaxed);
            s.typed.clear();
            s.pressed_at = (kind == LEFT_DOWN).then_some(at);
        } else if let Some(from) = s.pressed_at.take() {
            let dragged = (from.x - at.x).abs() > 4.0 || (from.y - at.y).abs() > 4.0;
            let several = CGEventGetIntegerValueField(event, CLICKS) > 1;
            s.set_selected(front_app(), dragged || several || CGEventGetFlags(event) & SHIFT != 0);
        }
    }));
    event
}

fn front_app() -> i32 {
    unsafe {
        let workspace: Retained<AnyObject> = msg_send![class!(NSWorkspace), sharedWorkspace];
        let app: Option<Retained<AnyObject>> = msg_send![&*workspace, frontmostApplication];
        app.map_or(0, |app| msg_send![&*app, processIdentifier])
    }
}

/// Text selected in a terminal can't be replaced, and pasting there could run commands.
fn in_terminal() -> bool {
    let id: Option<Retained<NSString>> = unsafe {
        let workspace: Retained<AnyObject> = msg_send![class!(NSWorkspace), sharedWorkspace];
        let app: Option<Retained<AnyObject>> = msg_send![&*workspace, frontmostApplication];
        app.and_then(|app| msg_send![&*app, bundleIdentifier])
    };
    let id = id.map(|id| id.to_string()).unwrap_or_default();
    ["com.apple.Terminal", "com.googlecode.iterm2", "com.mitchellh.ghostty", "dev.warp.Warp-Stable",
        "net.kovidgoyal.kitty", "org.alacritty", "com.github.wez.wezterm"].contains(&id.as_str())
}

// ---------------------------------------------------------------- flipping

/// Hands the work over. Returns the language the keyboard will be in, if already known.
fn flip(s: &mut State, app: i32, current: Layout) -> Option<Layout> {
    let worker = WORKER.get()?;
    if s.typed.is_empty() {
        if layout::is_arabic(current) { s.last_arabic = current } else { s.last_other = current }
        let marked = s.selected_in.contains(&app);
        s.set_selected(app, false);
        let (arabic, other) = (pick_layout(s, true)?, pick_layout(s, false)?);
        let _ = worker.send(Job::Selection { arabic, other, marked, touched: TOUCHED.load(Ordering::Relaxed) });
        return None;
    }
    let from = s.typed.layout;
    let to_arabic = !layout::is_arabic(from);
    let target = pick_layout(s, to_arabic)?;
    if to_arabic { s.last_other = from } else { s.last_arabic = from }
    let before = s.typed.text();
    let change = s.typed.flip(target);
    let _ = worker.send(Job::Typed { before, from, change, target });
    Some(target)
}

/// The keyboard to use for Arabic / not Arabic: the one last used, else the first installed.
fn pick_layout(s: &State, arabic: bool) -> Option<Layout> {
    let list = layout::installed();
    let preferred = if arabic { s.last_arabic } else { s.last_other };
    list.iter().copied().find(|l| *l == preferred)
        .or_else(|| list.iter().copied().find(|l| layout::is_arabic(*l) == arabic))
}

fn work(jobs: mpsc::Receiver<Job>) {
    let mut history = History::new();
    for job in jobs {
        autoreleasepool(|_| match job {
            Job::Typed { before, from, change, target } => {
                replace_typed(&before, &change);
                switch_to(target);
                history.remember((before, from), (change.text, target));
            }
            Job::Selection { arabic, other, marked, touched } => {
                if let Some(target) = replace_selection(&mut history, arabic, other, marked, touched) {
                    switch_to(target);
                }
            }
        });
    }
}

fn replace_typed(before: &str, change: &Replacement) {
    // The last letters may still be on their way to the app, so ask again before believing that
    // autocorrect changed something.
    let mut erase = change.erase;
    if let Some(field) = field::focused(Duration::from_millis(400)) {
        for _ in 0..6 {
            let Some(screen) = field.before_cursor(before.encode_utf16().count() + 200) else { break };
            if screen.ends_with(before) {
                erase = change.erase;
                break;
            }
            erase = on_screen(&screen, before).unwrap_or(change.erase);
            sleep(Duration::from_millis(40));
        }
    }
    // Typing one odd letter first replaces any suggestion (address bars) that would otherwise
    // swallow the first Backspace. It is then erased too. Not a space: that triggers autocorrect.
    type_text("\u{640}");
    for _ in 0..=erase {
        press(BACKSPACE, 0);
    }
    type_text(&change.text);
    sleep(Duration::from_millis(60)); // so a quick second flip sees the result of this one
}

/// Returns the layout the text is now in, or None if there was nothing to flip.
fn replace_selection(history: &mut History, arabic: Layout, other: Layout, marked: bool, touched: usize) -> Option<Layout> {
    if in_terminal() {
        return None;
    }
    let field = field::focused(Duration::from_millis(1500));
    let seen = field.as_ref().and_then(|f| f.selected_text()).filter(|t| !t.is_empty());
    if seen.is_none() && !marked {
        return None;
    }
    let mut saved = None;
    let text = match seen {
        Some(text) => text,
        None => {
            saved = Some(clipboard::save());
            let before = clipboard::version();
            press(KEY_C, COMMAND);
            // A busy app can take a while. Giving up too early would leave its late copy on the
            // clipboard.
            if !(0..300).any(|_| {
                sleep(Duration::from_millis(10));
                clipboard::version() != before
            }) {
                return None; // clipboard untouched, nothing to restore
            }
            sleep(Duration::from_millis(30)); // some apps add formats one by one
            clipboard::text().unwrap_or_default()
        }
    };

    // Selecting a whole paragraph often takes its line break along.
    let body = text.trim_end_matches(['\r', '\n']);
    let untouched = TOUCHED.load(Ordering::Relaxed) == touched;
    let flipped = convert::mostly_arabic(body).filter(|_| untouched).map(|is_arabic| {
        let (from, to) = if is_arabic { (arabic, other) } else { (other, arabic) };
        let (flipped, to) = history.recall(body).unwrap_or_else(|| {
            let flipped = convert::convert(body, from, to);
            history.remember((body.to_string(), from), (flipped.clone(), to));
            (flipped, to)
        });
        (flipped + &text[body.len()..], to)
    });

    let mut ours = clipboard::version();
    if let Some((new, _)) = &flipped {
        if !field.is_some_and(|f| f.replace_selected(new)) {
            // Pasting, not typing: line breaks can't send a chat message, and nothing happens on
            // a read-only page instead of triggering its keyboard shortcuts.
            saved.get_or_insert_with(clipboard::save);
            clipboard::set(&clipboard::as_contents(new));
            ours = clipboard::version();
            press(KEY_V, COMMAND);
            sleep(Duration::from_millis(700)); // the app reads the clipboard in its own time
        }
    }
    if let Some(saved) = saved.filter(|_| clipboard::version() == ours) {
        clipboard::set(&saved); // unless the user copied something new meanwhile
    }
    flipped.map(|(_, to)| to)
}

/// Switches the keyboard too, so the next letter is already in the right language.
fn switch_to(layout: Layout) {
    SHOULD_BE.store(layout, Ordering::Relaxed);
    extern "C" fn on_main(layout: *mut c_void) {
        let layout = layout as Layout;
        autoreleasepool(|_| {
            if layout::current() != layout {
                layout::select(layout);
            }
        });
    }
    unsafe { dispatch_async_f(&raw const _dispatch_main_q, layout as *mut c_void, on_main) };
}

fn press(key: u32, flags: u64) {
    send(key, flags, &[]);
}

fn type_text(text: &str) {
    // macOS takes at most 20 units per key press. Arabic and Latin letters are one unit each, but
    // don't cut anything longer in half.
    let mut units = Vec::new();
    for c in text.chars() {
        if units.len() + c.len_utf16() > 20 {
            send(0, 0, &std::mem::take(&mut units));
        }
        units.extend_from_slice(c.encode_utf16(&mut [0; 2]));
    }
    if !units.is_empty() {
        send(0, 0, &units);
    }
}

fn send(key: u32, flags: u64, text: &[u16]) {
    unsafe {
        // A private source: keys the user is still holding must not mix into ours.
        let source = CGEventSourceCreate(-1);
        for down in [true, false] {
            let event = CGEventCreateKeyboardEvent(source, key as u16, down);
            if event.is_null() {
                continue;
            }
            CGEventSetFlags(event, flags);
            CGEventSetIntegerValueField(event, USER_DATA, OURS);
            if !text.is_empty() {
                CGEventKeyboardSetUnicodeString(event, text.len(), text.as_ptr());
            }
            CGEventPost(SESSION, event);
            CFRelease(event);
        }
        if !source.is_null() {
            CFRelease(source);
        }
    }
    sleep(Duration::from_millis(1)); // some apps drop keys that arrive all at once
}

// ---------------------------------------------------------------- menu

const TITLE: &str = "ع⇄A";
const TITLE_WAITING: &str = "⚠️ ع⇄A";
const READY: &str = "Ready: press fn + Space";
const WAITING: &str = "⚠️ Not working yet: allow Accessibility…";

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "HarfFlipMenu"]
    struct Actions;

    impl Actions {
        #[unsafe(method(pause:))]
        fn pause(&self, item: &AnyObject) {
            let paused = STATE.with_borrow_mut(|s| {
                s.paused = !s.paused;
                s.typed.clear();
                s.paused
            });
            check(item, paused);
        }

        #[unsafe(method(startAtLogin:))]
        fn start_at_login(&self, item: &AnyObject) {
            toggle_autostart();
            check(item, autostart_file().is_some_and(|f| f.exists()));
        }

        #[unsafe(method(ready:))]
        fn ready(&self, _: Option<&AnyObject>) {
            unsafe {
                let app: Retained<AnyObject> = msg_send![class!(NSApplication), sharedApplication];
                alert(&app, "HarfFlip is ready", "Typed in the wrong language? Press fn + Space to flip it. Press again to flip it back.");
            }
        }

        #[unsafe(method(permission:))]
        fn permission(&self, _item: &AnyObject) {
            let url = NSString::from_str("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility");
            if let Some(url) = NSURL::URLWithString(&url) {
                unsafe {
                    let workspace: Retained<AnyObject> = msg_send![class!(NSWorkspace), sharedWorkspace];
                    let _: bool = msg_send![&*workspace, openURL: &*url];
                }
            }
        }
    }
);

fn check(item: &AnyObject, on: bool) {
    let _: () = unsafe { msg_send![item, setState: on as isize] };
}

unsafe fn add_menu() {
    let bar: Retained<AnyObject> = msg_send![class!(NSStatusBar), systemStatusBar];
    let fit_title = -1.0f64;
    let status: Retained<AnyObject> = msg_send![&*bar, statusItemWithLength: fit_title];
    let button: Retained<AnyObject> = msg_send![&*status, button];
    let _: () = msg_send![&*button, setTitle: &*NSString::from_str(TITLE_WAITING)];
    let _: () = msg_send![&*button, setToolTip: &*NSString::from_str("HarfFlip: fn + Space flips Arabic / English")];

    let menu: Retained<AnyObject> = msg_send![class!(NSMenu), new];
    let actions: Retained<Actions> = msg_send![Actions::class(), new];
    let add = |title: &str, action, target: Option<&Actions>| -> Retained<AnyObject> {
        let item: Retained<AnyObject> = msg_send![&*menu, addItemWithTitle: &*NSString::from_str(title),
            action: action, keyEquivalent: &*NSString::from_str("")];
        if let Some(target) = target {
            let _: () = msg_send![&*item, setTarget: target];
        }
        item
    };
    let working = add(WAITING, sel!(permission:), Some(&actions));
    add("Pause", sel!(pause:), Some(&actions));
    let login = add("Start at Login", sel!(startAtLogin:), Some(&actions));
    check(&login, autostart_file().is_some_and(|f| f.exists()));
    add("Accessibility Permission…", sel!(permission:), Some(&actions));
    add("Quit HarfFlip", sel!(terminate:), None);
    let _: () = msg_send![&*status, setMenu: &*menu];
    MENU.set(Some(Menu { button, status: working, actions, listening: false }));
    std::mem::forget(status); // needed for as long as the app runs, and nothing else holds on to it
}

fn app_folder() -> Option<PathBuf> {
    // HarfFlip.app/Contents/MacOS/harfflip
    Some(std::env::current_exe().ok()?.ancestors().nth(3)?.to_path_buf())
}

fn autostart_file() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("HOME")?).join("Library/LaunchAgents/io.github.yaseenhamied.harfflip.plist"))
}

fn toggle_autostart() {
    let Some(file) = autostart_file() else { return };
    if file.exists() {
        let _ = std::fs::remove_file(file);
        return;
    }
    let Some(app) = app_folder() else { return };
    let app = app.to_string_lossy().replace('&', "&amp;").replace('<', "&lt;");
    let _ = std::fs::create_dir_all(file.parent().unwrap());
    let _ = std::fs::write(file, format!(r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>Label</key><string>io.github.yaseenhamied.harfflip</string>
<key>ProgramArguments</key><array><string>/usr/bin/open</string><string>{app}</string></array>
<key>RunAtLoad</key><true/>
</dict></plist>
"#));
}
