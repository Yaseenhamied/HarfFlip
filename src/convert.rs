//! Flips text we did not see being typed, by working out which keys would have produced it.
use crate::layout::{is_arabic, translate, Key, Layout, Output, KEYS};
use std::collections::HashMap;

/// Some(true) if the text is mostly Arabic, None if it has no letters at all.
pub fn mostly_arabic(text: &str) -> Option<bool> {
    let letters = text.chars().filter(|c| c.is_alphabetic());
    let (ar, other): (Vec<char>, Vec<char>) = letters.partition(|c| ('\u{600}'..='\u{6FF}').contains(c));
    (ar.len() + other.len() > 0).then_some(ar.len() > other.len())
}

/// Letters that `from` cannot type (such as English words inside Arabic text) stay as they are.
pub fn convert(text: &str, from: Layout, to: Layout) -> String {
    let mut keys: HashMap<String, Key> = HashMap::new();
    for scan in KEYS {
        for shift in [false, true] {
            let key = Key { scan, shift, altgr: false, caps: false };
            if let Output::Text(t) = translate(key, from) {
                keys.entry(t).or_insert(key);
            }
        }
    }
    let flip = |s: &str| match translate(*keys.get(s)?, to) {
        Output::Text(t) | Output::Dead(t) => Some(t),
        Output::Nothing => None,
    };

    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let one = chars[i].to_string();
        let mut single = flip(&one).unwrap_or(one);
        let word_start = i == 0 || !chars[i - 1].is_alphabetic();
        if is_arabic(to) && word_start && chars[i].is_uppercase() {
            let next = chars.get(i + 1).and_then(|c| flip(&c.to_string()));
            if capital_was_automatic(&single, next.as_deref()) {
                single = flip(&chars[i].to_lowercase().to_string()).unwrap_or(single);
            }
        }
        if let Some(second) = chars.get(i + 1).map(char::to_string) {
            // Two letters from one key: "لا" is B on Arabic 101.
            if let Some(joined) = flip(&format!("{}{second}", chars[i])) {
                let apart = single.clone() + &flip(&second).unwrap_or(second);
                let next = chars.get(i + 2).map(|c| flip(&c.to_string()).unwrap_or(c.to_string()));
                out += if is_arabic(from) && apart == "gh" && looks_like_gh(&out, next.as_deref()) { &apart } else { &joined };
                i += 2;
                continue;
            }
        }
        out += &single;
        i += 1;
    }
    out
}

/// Word and phones capitalise the first letter by themselves, but Shift+L on an Arabic keyboard
/// is "/". No Arabic word starts with a symbol or vowel mark, so there the capital wasn't typed.
/// Shift+H is a real letter, "أ", but before "ل" the word is far more likely to start with "ال".
fn capital_was_automatic(shifted: &str, next: Option<&str>) -> bool {
    let letter = shifted.starts_with(|c| matches!(c, '\u{621}'..='\u{63A}' | '\u{641}'..='\u{64A}'));
    !letter || (shifted == "أ" && next == Some("ل"))
}

/// "لا" can be B, or G then H. Guess GH only where English usually has it:
/// light, thought, high, though, weigh. Everything else (about, trouble) is B.
fn looks_like_gh(before: &str, next: Option<&str>) -> bool {
    let ends = |s: &[&str]| s.iter().any(|e| before.ends_with(e));
    let word_ends = next.is_none_or(|n| !n.chars().all(char::is_alphabetic));
    ends(&["ei"]) || (ends(&["i", "ou", "au"]) && (word_ends || next == Some("t")))
}

/// The last few flips, in memory only, so selecting a flipped text and flipping it again gives
/// back exactly what was there. Working it out from the letters can't always tell B from GH.
pub struct History(Vec<[(String, Layout); 2]>);

impl History {
    pub const fn new() -> Self {
        Self(Vec::new())
    }

    pub fn remember(&mut self, before: (String, Layout), after: (String, Layout)) {
        if self.0.len() == 20 {
            self.0.remove(0);
        }
        self.0.push([before, after]);
    }

    /// The other side of an earlier flip of exactly this text.
    pub fn recall(&self, text: &str) -> Option<(String, Layout)> {
        self.0.iter().rev().find_map(|[a, b]| {
            if b.0 == text { Some(a.clone()) } else if a.0 == text { Some(b.clone()) } else { None }
        })
    }
}

#[cfg(all(test, windows))] // the Mac has examples/mac_check.rs
mod tests {
    use super::*;

    #[test]
    fn converts_existing_text() {
        // Uses the installed layouts; needs US English and Arabic 101.
        let list = crate::layout::installed();
        let en = *list.iter().find(|l| **l & 0x3ff == 9).unwrap();
        let ar = *list.iter().find(|l| is_arabic(**l)).unwrap();

        assert_eq!(convert("lvpfh", en, ar), "مرحبا");
        assert_eq!(convert("اثممخ", ar, en), "hello");
        assert_eq!(convert("lvpfh\r\nhgsghl 12", en, ar), "مرحبا\r\nالسلام 12");
        assert_eq!(convert("lvpfh مرحبا", en, ar), "مرحبا مرحبا");
        // Automatic capitals are undone; a deliberate Shift+H is kept.
        assert_eq!(convert("Lvpfh\r\nHgsghl", en, ar), "مرحبا\r\nالسلام");
        assert_eq!(convert("Hpl]", en, ar), "أحمد");
        for text in ["about", "trouble", "light", "thought", "high", "eight", "Big job", "it is high, ok?"] {
            assert_eq!(convert(&convert(text, en, ar), ar, en), text);
        }

        let mut history = History::new();
        history.remember(("hgsghl".into(), en), ("السلام".into(), ar));
        assert_eq!(history.recall("السلام"), Some(("hgsghl".into(), en)));
        assert_eq!(history.recall("hgsghl"), Some(("السلام".into(), ar)));
        assert_eq!(history.recall("سلام"), None);

        assert_eq!(mostly_arabic("مرحبا ok"), Some(true));
        assert_eq!(mostly_arabic("hello"), Some(false));
        assert_eq!(mostly_arabic("12 - 3"), None);
    }
}
