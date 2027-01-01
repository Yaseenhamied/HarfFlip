![HarfFlip: typed in the wrong language? Press Win + Space to flip it.](assets/banner.png)

# HarfFlip

**You look up and the whole sentence is in the wrong language. Press Win + Space and it's fixed.**

HarfFlip is a tiny tool for Windows, now with a Mac beta, that turns text typed with the wrong keyboard language into what you meant, Arabic ⇄ English. *Harf* (حرف) is Arabic for *letter*.

[![Demo: a sentence typed in the wrong keyboard language turns into the right one when Win + Space is pressed, first into Arabic, then into English.](assets/demo.gif)](assets/demo.mp4)

| You typed | You meant |
|---|---|
| `lvpfh` | مرحبا |
| `hgsghl ugd;l` | السلام عليكم |
| `اثممخ` | hello |

### [⬇ Download HarfFlip.exe](https://github.com/Yaseenhamied/HarfFlip/releases/latest/download/HarfFlip.exe)

**On a Mac?** [⬇ Download the Mac beta](https://github.com/Yaseenhamied/HarfFlip/releases/download/v0.2.0-beta.1/HarfFlip-mac.zip) and follow [the Mac steps](#on-a-mac-beta). The shortcut there is **fn + Space**.

One small download. No installer, no account, no internet connection used.

[اقرأ بالعربية](#بالعربية)

## Get started

1. Download `HarfFlip.exe` and put it in a folder where it will stay.
2. Double-click it. The app isn't code-signed, so Windows may show a blue warning: choose **More info → Run anyway**. The full source code is here if you'd rather check it or build it yourself.
3. Look for the **ع** icon near the clock. Right-click it to **Start with Windows**, **Pause** or **Exit**.

**What you need:** 64-bit Windows 10 or 11, with an Arabic keyboard and one other keyboard added in Windows settings. Nothing else: no Rust, no .NET, no Visual C++ package. Everything it uses is already part of Windows.

## How to use it

| Do this | And this happens |
|---|---|
| Type, then **Win + Space** | What you just typed is flipped, and the keyboard language switches so you can carry on |
| **Win + Space** again | Flips it back |
| Select any text, even an old paragraph, then **Win + Space** | The selected text is flipped. Select it and press again to get the original back |
| **Win + Space** with nothing to flip | Switches language, as Windows normally does |
| **Win + Shift + Space** | Always just switches language |

"What you just typed" means everything since you last clicked, pressed Enter, Tab or an arrow key, used a shortcut, or changed windows.

## On a Mac (beta)

1. In **System Settings > Keyboard > Input Sources**, make sure you have an Arabic keyboard and one other.
2. [Download HarfFlip-mac.zip](https://github.com/Yaseenhamied/HarfFlip/releases/download/v0.2.0-beta.1/HarfFlip-mac.zip), unzip it and drag **HarfFlip** to your **Applications** folder.
3. Open it. macOS blocks it the first time, because the app has no paid Apple certificate. Close the message, go to **System Settings > Privacy & Security**, scroll down to **Security** and click **Open Anyway**.
4. Allow HarfFlip under **Accessibility** when it asks. It needs this to see what you typed and replace it.
5. **⚠️ ع⇄A** in the menu bar means the permission is still missing. Once it is on, the ⚠️ goes away and HarfFlip tells you it is ready.

| Do this | And this happens |
|---|---|
| Type, then **fn + Space** | What you just typed is flipped, and the keyboard language switches |
| **fn + Space** again | Flips it back |
| Select any text, then **fn + Space** | The selected text is flipped |
| **Control + Option + Command + Space** | The same, for keyboards without an fn key |

**fn** is the bottom left key on every MacBook; newer ones also print 🌐 on it. Click the menu bar icon to pause, start at login or quit.

- **Still ⚠️ although the permission is on?** This can happen after an update. Remove HarfFlip from the Accessibility list with **−**, open it again and allow it again.
- **Using Wispr Flow?** It uses fn + Space too, so use the longer shortcut.

Works on macOS 11 or newer, on Intel and Apple chips. This is a beta: it is tested automatically in TextEdit and has been tried by hand on one MacBook. [Tell me](https://github.com/Yaseenhamied/HarfFlip/issues) how it does in your apps.

## Privacy

A tool that reacts to typing has to see your keys, so here is exactly what it does with them:

- Recent keys are held in memory only, and forgotten when you click, press Enter or type in another window.
- Your last 20 flips are also kept in memory until you exit HarfFlip, so it can give you back the exact original.
- Nothing you type is written to disk. There is no log.
- It has no network code at all.
- To flip *selected* text it copies the selection, pastes the result, and then restores your clipboard. On a Mac it does this only in apps that don't let it replace the text directly. The original selection may appear in your Win + V history, because the app you are in does the copying.

## How it's made

HarfFlip is written in [Rust](https://www.rust-lang.org/) and talks directly to Windows through [`windows-sys`](https://crates.io/crates/windows-sys), its only direct dependency there. The Mac version shares the flipping logic and talks to macOS through [`objc2`](https://crates.io/crates/objc2). It was built with the help of [Claude Code](https://claude.com/claude-code).

**It remembers keys, not letters.** Most converters use a fixed table: `h` becomes `ا`, and so on. That breaks as soon as someone has a different keyboard. HarfFlip records which *physical key* was pressed and asks the system what that key types in your other layout. Arabic 101, Arabic 102 and French AZERTY each follow their own key positions, with no tables to maintain.

**One key can make two letters.** On Arabic 101, the B key types `لا`. HarfFlip counts letters on screen, not key presses, so it erases exactly the right amount.

**Selected text is worked out backwards.** There is no key history for it, so each letter is traced back to the key that types it. `لا` could then be B, or G followed by H. HarfFlip looks at the neighbouring letters to tell *about* from *light*, and if it flipped that text earlier, it simply restores the original.

**It shares Win + Space with Windows.** A keyboard hook takes the shortcut over only when there is something to flip.

| File | What it does |
|---|---|
| [`src/typed.rs`](src/typed.rs) | Remembers what you just typed |
| [`src/convert.rs`](src/convert.rs) | Flips selected text |
| [`src/windows/`](src/windows) | Windows: keyboard hook, tray icon, layouts, clipboard |
| [`src/mac/`](src/mac) | Mac: keyboard listener, menu bar icon, layouts, clipboard, text fields |

## Known limits

- On Windows, it can't work inside programs running as administrator, unless HarfFlip is too.
- Select text with the mouse or keyboard. HarfFlip doesn't notice a *Select all* chosen from a menu, or text selected by touch.
- In Word, flipping a selection that includes the very last paragraph can leave an empty line at the end of the document.
- Selected text in terminals is left alone, because pasting there could run commands.
- Flipped selections are pasted as plain text, so bold or links inside them are lost.
- If an app autocorrects a word to a different length while you type, the flip can be off by a letter or so.
- When flipping *selected* English to Arabic, a capital at the start of a word may be treated as autocorrect: `Hg` becomes `ال`, not `أل`.
- When flipping *selected* Arabic to English, a rare word may get `b` where you meant `gh`, or the reverse.

This is an early version. It has been tested in Microsoft Word, Google Chrome, Microsoft Edge and standard Windows text boxes; reports about other apps are very welcome.

## Rate it, or tell me what's wrong

- **Like it?** Press **⭐ Star** at the top of this page. It helps other people find it.
- **Want to leave a review or an idea?** Post in [Discussions](https://github.com/Yaseenhamied/HarfFlip/discussions).
- **Something broken?** Open an [issue](https://github.com/Yaseenhamied/HarfFlip/issues) with the name of the app you were typing in and your two keyboard types.

## Build it yourself

You need Rust with a GNU-type Windows toolchain, and `windres` on your PATH (it comes with [LLVM-MinGW](https://github.com/mstorsjo/llvm-mingw)).

```
cargo test --bins
cargo build --release
```

On a Mac, `bash packaging/mac.sh` builds the app.

With HarfFlip running on Windows, `cargo run --example live` opens a small text box and tests it with real key presses. Don't type while it runs.

## License

[MIT](LICENSE): free to use, change and share.

---

<div dir="rtl">

## بالعربية

**كتبت جملة كاملة ثم اكتشفت أن لغة لوحة المفاتيح خاطئة؟ اضغط Win + Space وسيتم تصحيحها.**

حرف فليب أداة صغيرة لويندوز، ولها نسخة تجريبية للماك، تحوّل النص المكتوب بلغة خاطئة إلى ما كنت تقصده، من الإنجليزية إلى العربية وبالعكس. مثلًا `lvpfh` تصبح «مرحبا».

[![عرض توضيحي: جملة مكتوبة بلغة خاطئة تتحوّل إلى الصحيحة عند الضغط على Win + Space](assets/demo-arabic.gif)](assets/demo-arabic.mp4)

**طريقة التشغيل**

1. [حمّل HarfFlip.exe](https://github.com/Yaseenhamied/HarfFlip/releases/latest/download/HarfFlip.exe) وضعه في مجلد ثابت.
2. افتحه بنقرتين. قد يعرض ويندوز تحذيرًا لأن البرنامج غير موقّع رقميًا: اختر **More info** ثم **Run anyway**.
3. ستجد أيقونة **ع** بجانب الساعة. انقر عليها بالزر الأيمن لتشغيله تلقائيًا مع ويندوز أو إيقافه مؤقتًا أو إغلاقه.

**طريقة الاستخدام**

- اكتب ثم اضغط **Win + Space**: يتحوّل ما كتبته وتتغيّر لغة لوحة المفاتيح لتكمل الكتابة. اضغط مرة أخرى للتراجع.
- حدّد أي نص ثم اضغط **Win + Space** لتحويله.
- اضغط **Win + Shift + Space** لتغيير اللغة فقط.

**على الماك (نسخة تجريبية)**

1. [حمّل HarfFlip-mac.zip](https://github.com/Yaseenhamied/HarfFlip/releases/download/v0.2.0-beta.1/HarfFlip-mac.zip)، وفك الضغط، وانقل HarfFlip إلى مجلد **Applications**. يوجد بجانبه دليل مفصّل بالعربية.
2. افتحه. سيمنعه الماك أول مرة: اذهب إلى **System Settings > Privacy & Security** واضغط **Open Anyway**.
3. فعّل HarfFlip في **Accessibility** عندما يطلب ذلك. وجود ⚠️ بجانب الأيقونة في الشريط العلوي يعني أن الإذن ما زال ناقصًا.
4. اكتب ثم اضغط **fn + Space**. زر fn هو الأول من أسفل اليسار.

**الخصوصية:** لا يُحفظ ما تكتبه على الجهاز ولا يُرسل إلى أي مكان، والبرنامج لا يتصل بالإنترنت.

**أعجبك؟** اضغط ⭐ في أعلى الصفحة، أو اكتب رأيك في [النقاشات](https://github.com/Yaseenhamied/HarfFlip/discussions).

</div>
