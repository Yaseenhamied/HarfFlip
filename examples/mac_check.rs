//! Checks for the Mac version. macOS only answers keyboard questions on the main thread, which
//! `cargo test` doesn't use, so these run as a program:
//!   cargo run --example mac_check                 the flipping logic
//!   cargo run --example mac_check -- <harfflip>   also types into TextEdit for real, with that
//!                                                 program running (needs Accessibility permission)
#![allow(dead_code)]
#[cfg(target_os = "macos")]
#[path = "../src/mac/clipboard.rs"]
mod clipboard;
#[cfg(target_os = "macos")]
#[path = "../src/convert.rs"]
mod convert;
#[cfg(target_os = "macos")]
#[path = "../src/mac/field.rs"]
mod field;
#[cfg(target_os = "macos")]
#[path = "../src/mac/layout.rs"]
mod layout;
#[cfg(target_os = "macos")]
#[path = "../src/typed.rs"]
mod typed;

#[cfg(not(target_os = "macos"))]
fn main() {
    println!("Only for macOS.");
}

#[cfg(target_os = "macos")]
fn main() {
    let mut t = mac::Checks::default();
    t.logic();
    if let Some(app) = std::env::args().nth(1) {
        t.live(&app);
    }
    println!("{} failed", t.failed);
    std::process::exit((t.failed > 0) as i32);
}

#[cfg(target_os = "macos")]
mod mac {
    use crate::{clipboard, convert::{convert, mostly_arabic}, field, layout::{self, *}, typed::Typed};
    use std::{ffi::c_void, fmt::Debug, process::Command, ptr::null, thread::sleep, time::Duration};

    type Ref = *const c_void;
    #[link(name = "ApplicationServices", kind = "framework")]
    extern "C" {
        fn CGEventCreateKeyboardEvent(source: Ref, key: u16, down: bool) -> Ref;
        fn CGEventSetFlags(event: Ref, flags: u64);
        fn CGEventPost(tap: u32, event: Ref);
        fn CFRelease(object: Ref);
        static kCFRunLoopDefaultMode: Ref;
        fn CFRunLoopRunInMode(mode: Ref, seconds: f64, return_after_one: u8) -> i32;
    }
    const SHIFT: u64 = 0x2_0000;
    const COMMAND: u64 = 0x10_0000;
    const GLOBE: u64 = 0x80_0000;
    const BACKUP: u64 = 0x1C_0000; // Control + Option + Command

    #[derive(Default)]
    pub struct Checks {
        pub failed: u32,
    }

    fn type_text(text: &str, layout: Layout) -> Typed {
        let mut t = Typed::default();
        t.layout = layout;
        for c in text.chars().map(String::from) {
            t.push(Some(find_key(&c, layout).unwrap_or_else(|| panic!("no key for {c}"))), c);
        }
        t
    }

    fn wait(ms: u64) {
        // Keeps our idea of the current keyboard up to date while waiting.
        unsafe { CFRunLoopRunInMode(kCFRunLoopDefaultMode, ms as f64 / 1000.0, 0) };
        sleep(Duration::from_millis(5));
    }

    fn tap(key: u32, flags: u64) {
        for down in [true, false] {
            unsafe {
                let event = CGEventCreateKeyboardEvent(null(), key as u16, down);
                CGEventSetFlags(event, flags);
                CGEventPost(0, event);
                CFRelease(event);
            }
            sleep(Duration::from_millis(8));
        }
    }

    fn keys(text: &str, layout: Layout) {
        for c in text.chars().map(String::from) {
            let key = find_key(&c, layout).unwrap();
            tap(key.scan, if key.shift { SHIFT } else { 0 });
        }
    }

    impl Checks {
        fn same<T: PartialEq + Debug>(&mut self, name: &str, got: T, want: T) {
            let ok = got == want;
            println!("{} {name}{}", if ok { "ok  " } else { "FAIL" }, if ok { String::new() } else { format!(": got {got:?}, want {want:?}") });
            self.failed += !ok as u32;
        }

        pub fn logic(&mut self) {
            let us = by_id("com.apple.keylayout.US", false).unwrap();
            let fr = by_id("com.apple.keylayout.French", false).unwrap();
            self.same("US is not Arabic", is_arabic(us), false);
            for name in ["Arabic", "ArabicPC", "Arabic-QWERTY"] {
                let Some(ar) = by_id(&format!("com.apple.keylayout.{name}"), false) else {
                    println!("     {name} is not on this Mac");
                    continue;
                };
                let row = |keys: &str| keys.chars().map(|c| match translate(find_key(&c.to_string(), us).unwrap(), ar) {
                    Output::Text(t) | Output::Dead(t) => t,
                    Output::Nothing => "-".into(),
                }).collect::<Vec<_>>().join(" ");
                println!("     {name}: {} | {} | {}", row("`qwertyuiop[]\\"), row("asdfghjkl;'"), row("zxcvbnm,./"));
                self.same(&format!("{name} is Arabic"), is_arabic(ar), true);

                for text in ["hello", "Hi 2 U", "b", "about", "it is high, ok?", "Big job"] {
                    let mut t = type_text(text, us);
                    t.flip(ar);
                    self.same(&format!("{name}: typed {text:?} there and back"), t.flip(us).text, text.into());
                }
                if name == "Arabic-QWERTY" {
                    continue; // arranged by sound, so the words below are different there
                }
                // Apple's own Arabic keyboard has RA on N. The PC one has it on V, like Windows.
                let marhaba = if name == "Arabic" { "lnpfh" } else { "lvpfh" };
                let capital = marhaba.replacen('l', "L", 1);
                self.same(&format!("{name}: typed"), type_text(marhaba, us).flip(ar).text, "مرحبا".into());
                self.same(&format!("{name}: selected"), convert(&format!("{marhaba}\nhgsghl 12"), us, ar), "مرحبا\nالسلام ١٢".into());
                self.same(&format!("{name}: back"), convert("مرحبا", ar, us), marhaba.into());
                self.same(&format!("{name}: automatic capital"), convert(&capital, us, ar), "مرحبا".into());
                for text in ["about", "trouble", "light", "thought", "high", "eight", "it is high, ok?"] {
                    self.same(&format!("{name}: selected {text:?} there and back"), convert(&convert(text, us, ar), ar, us), text.into());
                }
            }
            self.same("French", type_text("qwerty", us).flip(fr).text, "azerty".into());
            self.same("mostly Arabic", mostly_arabic("مرحبا ok"), Some(true));
        }

        fn screen(&self) -> String {
            for tries in 0..20 {
                if let Some(text) = field::focused(Duration::ZERO).and_then(|f| f.before_cursor(10_000)) {
                    if tries > 0 {
                        println!("     TextEdit could be read only after {tries} more tries");
                    }
                    return text;
                }
                wait(200);
            }
            "(can't read the text field)".into()
        }

        fn start(&self, layout: Layout) {
            tap(0, COMMAND); // select all
            tap(51, 0);
            layout::select(layout);
            wait(350);
        }

        /// Types into TextEdit while the real app is running.
        pub fn live(&mut self, app: &str) {
            field::ask_permission();
            if !field::allowed() {
                println!("FAIL no Accessibility permission, so nothing was typed");
                self.failed += 1;
                return;
            }
            let us = by_id("com.apple.keylayout.US", true).unwrap();
            let ar = by_id("com.apple.keylayout.Arabic", true).unwrap();
            wait(500);
            let mut app = Command::new(app).spawn().unwrap();
            let file = std::env::temp_dir().join("harfflip-check.txt");
            std::fs::write(&file, "").unwrap();
            Command::new("open").args(["-a", "TextEdit"]).arg(&file).status().unwrap();
            wait(5000);
            self.same("app is running", app.try_wait().unwrap().is_none(), true);

            self.start(us);
            keys("lnpfh", us);
            wait(300);
            self.same("typed in the wrong language", self.screen(), "lnpfh".into());
            tap(49, GLOBE);
            wait(700);
            self.same("fn+Space", self.screen(), "مرحبا".into());
            self.same("keyboard is now Arabic", layout::current() == ar, true);
            tap(49, GLOBE);
            wait(700);
            // macOS itself capitalises the start of a sentence, as it does with normal typing.
            self.same("fn+Space again", self.screen().to_lowercase(), "lnpfh".into());
            self.same("keyboard is now English", layout::current() == us, true);
            tap(49, BACKUP);
            wait(700);
            self.same("backup shortcut", self.screen(), "مرحبا".into());

            self.start(ar);
            keys("اثممخ", ar);
            tap(49, GLOBE);
            wait(700);
            self.same("Arabic to English", self.screen(), "hello".into());
            keys(" ok", us);
            wait(200);
            self.same("keep typing afterwards", self.screen().to_lowercase(), "hello ok".into());

            self.start(us);
            keys("teh cat ", us); // macOS may correct "teh"
            wait(300);
            println!("     on screen: {:?}", self.screen());
            tap(49, GLOBE);
            wait(900);
            // macOS may then correct our nonsense Arabic as well, so only compare the length.
            let want = type_text("teh cat ", us).flip(ar).text;
            self.same("autocorrected words", self.screen().chars().count(), want.chars().count());
            self.same("autocorrected words are Arabic", mostly_arabic(&self.screen()), Some(true));

            self.start(ar);
            let marks = type_text("aQbE", us).flip(ar).text; // letters with vowel marks
            for key in ["a", "Q", "b", "E"] {
                keys(key, us);
            }
            wait(300);
            self.same("vowel marks typed", self.screen(), marks);
            tap(49, GLOBE);
            wait(700);
            self.same("vowel marks", self.screen(), "aQbE".into());

            self.start(us);
            clipboard::set(&clipboard::as_contents("keep me"));
            keys("lnpfh hgsghl", us);
            tap(123, 0); // Left: the app no longer knows what is before the cursor
            tap(0, COMMAND);
            wait(200);
            tap(49, GLOBE);
            // TextEdit sometimes freezes for seconds here. The keyboard switches last.
            for _ in 0..40 {
                wait(200);
                if layout::current() == ar {
                    break;
                }
            }
            tap(125, COMMAND); // to the end of the text
            wait(300);
            self.same("selected text", self.screen(), "مرحبا السلام".into());
            self.same("clipboard is untouched", clipboard::text(), Some("keep me".into()));

            self.start(us);
            keys("lnpfh", us);
            tap(123, 0);
            tap(0, COMMAND);
            wait(200);
            tap(49, GLOBE);
            tap(125, COMMAND); // the user moves on straight away
            wait(5000);
            let text = self.screen().to_lowercase();
            self.same("moving on never mixes the texts", text == "lnpfh" || text == "مرحبا", true);
            self.same("clipboard is still untouched", clipboard::text(), Some("keep me".into()));

            self.start(us);
            tap(49, GLOBE);
            wait(700);
            self.same("nothing to flip", self.screen(), String::new());
            keys("a b", us);
            wait(300);
            self.same("Space alone still works", self.screen().to_lowercase(), "a b".into());

            let _ = app.kill();
            Command::new("killall").arg("TextEdit").status().ok();
        }
    }
}
