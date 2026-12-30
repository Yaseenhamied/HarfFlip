//! Remembers the keys behind the text just before the cursor. In memory only.
use crate::layout::{find_key, translate, Key, Layout, Output};

const MAX_STROKES: usize = 2000;

struct Stroke {
    /// None for keys that are the same in every layout (numpad).
    key: Option<Key>,
    /// What this key put on screen. Can be two letters: B types "لا" on Arabic 101.
    shown: String,
}

#[derive(Default)]
pub struct Typed {
    strokes: Vec<Stroke>,
    pub layout: Layout,
    pub window: isize,
}

#[derive(Debug, PartialEq)]
pub struct Replacement {
    pub erase: usize,
    pub text: String,
}

impl Typed {
    pub fn clear(&mut self) {
        self.strokes.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.strokes.is_empty()
    }

    pub fn text(&self) -> String {
        self.strokes.iter().map(|s| s.shown.as_str()).collect()
    }

    pub fn push(&mut self, key: Option<Key>, shown: String) {
        if self.strokes.len() == MAX_STROKES {
            self.strokes.remove(0);
        }
        self.strokes.push(Stroke { key, shown });
    }

    pub fn backspace(&mut self) {
        let Some(last) = self.strokes.last_mut() else { return };
        last.shown.pop();
        if last.shown.is_empty() {
            self.strokes.pop();
        } else {
            // Half of "لا" was deleted: what is left belongs to a different key.
            last.key = find_key(&last.shown, self.layout);
        }
    }

    /// Re-reads every key in `target`. Keys are kept, so flipping again restores the text.
    pub fn flip(&mut self, target: Layout) -> Replacement {
        let erase = self.strokes.iter().map(|s| s.shown.chars().count()).sum();
        for s in &mut self.strokes {
            if let Some(Output::Text(t) | Output::Dead(t)) = s.key.map(|k| translate(k, target)) {
                s.shown = t;
            }
        }
        self.layout = target;
        Replacement { erase, text: self.text() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;

    /// Loads a layout just for one test and removes it again if it wasn't installed.
    struct Loaded(Layout, bool);
    impl Loaded {
        fn new(id: &str) -> Self {
            let before = crate::layout::installed();
            let id: Vec<u16> = id.encode_utf16().chain([0]).collect();
            let h = unsafe { LoadKeyboardLayoutW(id.as_ptr(), KLF_NOTELLSHELL) } as Layout;
            assert_ne!(h, 0);
            Loaded(h, !before.contains(&h))
        }
    }
    impl Drop for Loaded {
        fn drop(&mut self) {
            if self.1 {
                unsafe { UnloadKeyboardLayout(self.0 as _) };
            }
        }
    }

    fn type_text(text: &str, layout: Layout) -> Typed {
        let mut t = Typed { layout, ..Default::default() };
        for c in text.chars() {
            let c = c.to_string();
            t.push(Some(find_key(&c, layout).unwrap_or_else(|| panic!("no key for {c}"))), c);
        }
        t
    }

    // One test, so layouts are never loaded and unloaded by parallel threads.
    #[test]
    fn flips_between_real_layouts() {
        let us = Loaded::new("00000409");
        let ar = Loaded::new("00000401");

        // English layout, meant Arabic - and back again.
        let mut t = type_text("lvpfh", us.0);
        assert_eq!(t.flip(ar.0), Replacement { erase: 5, text: "مرحبا".into() });
        assert_eq!(t.flip(us.0), Replacement { erase: 5, text: "lvpfh".into() });

        // Arabic layout, meant English.
        assert_eq!(type_text("اثممخ", ar.0).flip(us.0).text, "hello");

        // B <-> lam-alef: one key, two letters.
        let mut t = type_text("b", us.0);
        assert_eq!(t.flip(ar.0).text, "لا");
        assert_eq!(t.flip(us.0), Replacement { erase: 2, text: "b".into() });

        // Deleting half of lam-alef leaves a lam, which is G.
        t.flip(ar.0);
        t.backspace();
        assert_eq!(t.flip(us.0), Replacement { erase: 1, text: "g".into() });

        // Capitals, digits and spaces survive a round trip.
        let mut t = type_text("Hi 2 U", us.0);
        t.flip(ar.0);
        assert_eq!(t.flip(us.0).text, "Hi 2 U");

        // The keyboard type matters: the same words on other physical layouts.
        let fr = Loaded::new("0000040c");
        assert_eq!(type_text("qwerty", us.0).flip(fr.0).text, "azerty");
        let ar102 = Loaded::new("00010401");
        let backquote = Key { scan: 0x29, shift: false, altgr: false, caps: false };
        assert_ne!(translate(backquote, ar.0), translate(backquote, ar102.0));
    }
}
