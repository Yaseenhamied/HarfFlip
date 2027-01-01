//! Clipboard access that can put everything back the way it was.
use objc2::{class, msg_send, rc::Retained, runtime::AnyObject};
use objc2_foundation::{NSArray, NSData, NSString};

#[link(name = "AppKit", kind = "framework")]
extern "C" {}

/// For each copied item, its data in every format it came in.
pub type Contents = Vec<Vec<(Retained<NSString>, Retained<NSData>)>>;

const TEXT: &str = "public.utf8-plain-text";

fn board() -> Retained<AnyObject> {
    unsafe { msg_send![class!(NSPasteboard), generalPasteboard] }
}

pub fn save() -> Contents {
    unsafe {
        let items: Option<Retained<NSArray<AnyObject>>> = msg_send![&*board(), pasteboardItems];
        items.iter().flat_map(|items| items.iter()).map(|item| {
            let types: Retained<NSArray<NSString>> = msg_send![&*item, types];
            types.iter().filter_map(|kind| {
                let data: Option<Retained<NSData>> = msg_send![&*item, dataForType: &*kind];
                Some((kind, data?))
            }).collect()
        }).collect()
    }
}

pub fn text() -> Option<String> {
    let text: Option<Retained<NSString>> = unsafe { msg_send![&*board(), stringForType: &*NSString::from_str(TEXT)] };
    text.map(|t| t.to_string())
}

pub fn set(contents: &Contents) {
    unsafe {
        let items: Vec<Retained<AnyObject>> = contents.iter().map(|formats| {
            let item: Retained<AnyObject> = msg_send![class!(NSPasteboardItem), new];
            for (kind, data) in formats {
                let _: bool = msg_send![&*item, setData: &**data, forType: &**kind];
            }
            item
        }).collect();
        let board = board();
        let _: isize = msg_send![&*board, clearContents];
        if !items.is_empty() {
            let _: bool = msg_send![&*board, writeObjects: &*NSArray::from_retained_slice(&items)];
        }
    }
}

pub fn as_contents(text: &str) -> Contents {
    // The last two ask clipboard managers not to keep our temporary text (nspasteboard.org).
    vec![[(TEXT, text), ("org.nspasteboard.TransientType", ""), ("org.nspasteboard.ConcealedType", "")]
        .map(|(kind, data)| (NSString::from_str(kind), NSData::with_bytes(data.as_bytes()))).into()]
}

pub fn version() -> isize {
    unsafe { msg_send![&*board(), changeCount] }
}
