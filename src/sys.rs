//! Small Windows bits: file picker, notifications ("toasts"), single instance.

use windows::Data::Xml::Dom::XmlDocument;
use windows::Foundation::TypedEventHandler;
use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};
use windows::core::HSTRING;
use windows_sys::Win32::Foundation::GetLastError;
use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegSetKeyValueW};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::WindowsAndMessaging::{SW_RESTORE, SetForegroundWindow, ShowWindow};

pub const TITLE: &str = "Mero Chat";
const AUMID: &str = "MeroChat.Messages";

/// Set by `--demo` with `WRS_HEADLESS=<folder>`: automated UI tests without a window. Nothing
/// may then reach the PC (dialogs, sounds, notifications, the browser, the microphone); what
/// would have is written to files in that folder instead, for the test to check.
static TEST_DIR: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

/// The window-less test mode is on.
pub fn headless() -> bool {
    TEST_DIR.get().is_some()
}

/// The window-less test mode's folder, if it's on.
pub fn test_dir() -> Option<&'static std::path::Path> {
    TEST_DIR.get().map(|d| d.as_path())
}

/// Turns the window-less test mode on: settings, chats and caches go to a fresh folder inside
/// `dir`, so the real ones are never read or changed. Call first thing, before other threads.
pub fn start_headless(dir: &std::path::Path) {
    let _ = std::fs::create_dir_all(dir);
    for sub in ["appdata", "local", "home"] {
        let _ = std::fs::remove_dir_all(dir.join(sub));
        let _ = std::fs::create_dir_all(dir.join(sub));
    }
    for f in ["opened.txt", "copied.txt", "copied.png", "notified.txt", "sounds.txt"] {
        let _ = std::fs::remove_file(dir.join(f));
    }
    // SAFETY: called at the start of main, before any other thread exists
    unsafe {
        std::env::set_var("APPDATA", dir.join("appdata"));
        std::env::set_var("LOCALAPPDATA", dir.join("local"));
        std::env::set_var("USERPROFILE", dir.join("home"));
        std::env::set_var("WRS_MUTE", "1");
        std::env::set_var("WRS_TEST_AUDIO", "1");
        std::env::set_var("WRS_TEST_CAMERA", "1");
    }
    let _ = TEST_DIR.set(dir.to_path_buf());
}

/// In the test mode: adds a line to `<folder>/<file>` and says so (the caller then does nothing).
pub fn test_note(file: &str, line: &str) -> bool {
    let Some(dir) = TEST_DIR.get() else { return false };
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join(file)) {
        let _ = writeln!(f, "{line}");
    }
    true
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// Picks files with the standard Windows "Open" dialog (blocking; call off the UI thread).
/// Our own top-level window (as an integer, so it can cross threads), or 0.
pub fn own_window() -> usize {
    use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowThreadProcessId, IsWindowVisible};
    unsafe extern "system" fn each(h: HWND, out: LPARAM) -> BOOL {
        let mut pid = 0u32;
        unsafe {
            GetWindowThreadProcessId(h, &mut pid);
            if pid == std::process::id() && IsWindowVisible(h) != 0 {
                *(out as *mut usize) = h as usize;
                return 0;
            }
        }
        1
    }
    let mut found = 0usize;
    unsafe {
        EnumWindows(Some(each), &mut found as *mut usize as LPARAM);
    }
    found
}

/// The Open dialog, owned by `owner` (from [`own_window`]) so it opens on top of the app
/// instead of somewhere behind it.
pub fn pick_files(owner: usize) -> Vec<std::path::PathBuf> {
    open_dialog(
        owner,
        "Send files",
        "All files\0*.*\0Photos\0*.png;*.jpg;*.jpeg;*.webp;*.bmp\0Documents\0*.pdf;*.doc;*.docx;*.xls;*.xlsx;*.ppt;*.pptx;*.txt;*.zip\0\0",
        true,
    )
}

/// Picks photos and videos to send.
pub fn pick_media(owner: usize) -> Vec<std::path::PathBuf> {
    open_dialog(
        owner,
        "Send photos and videos",
        "Photos and videos\0*.png;*.jpg;*.jpeg;*.webp;*.bmp;*.gif;*.mp4;*.mov;*.m4v;*.webm;*.3gp;*.mkv\0All files\0*.*\0\0",
        true,
    )
}

/// Picks one picture (for a profile or group photo).
pub fn pick_photo(owner: usize) -> Option<std::path::PathBuf> {
    open_dialog(owner, "Choose a photo", "Photos\0*.png;*.jpg;*.jpeg;*.webp;*.bmp;*.gif\0All files\0*.*\0\0", false).into_iter().next()
}

/// Picks one sound file for notifications.
pub fn pick_sound(owner: usize) -> Option<std::path::PathBuf> {
    open_dialog(owner, "Notification sound", "Sounds\0*.wav;*.mp3;*.wma;*.m4a\0All files\0*.*\0\0", false).into_iter().next()
}

fn open_dialog(owner: usize, title: &str, filter: &str, multi: bool) -> Vec<std::path::PathBuf> {
    if headless() {
        // the files a test "picks": `WRS_PICK=a.jpg|b.mp4`
        test_note("opened.txt", &format!("dialog: {title}"));
        return std::env::var("WRS_PICK").unwrap_or_default().split('|').filter(|p| !p.is_empty()).map(Into::into).collect();
    }
    use windows_sys::Win32::UI::Controls::Dialogs::*;
    let mut buf = vec![0u16; 32768];
    let filter: Vec<u16> = filter.encode_utf16().collect();
    let title = wide(title);
    unsafe {
        let mut ofn: OPENFILENAMEW = std::mem::zeroed();
        ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
        ofn.hwndOwner = owner as _;
        ofn.lpstrFile = buf.as_mut_ptr();
        ofn.nMaxFile = buf.len() as u32;
        ofn.lpstrFilter = filter.as_ptr();
        ofn.lpstrTitle = title.as_ptr();
        ofn.Flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_EXPLORER | OFN_NOCHANGEDIR | if multi { OFN_ALLOWMULTISELECT } else { 0 };
        if GetOpenFileNameW(&mut ofn) == 0 {
            return vec![];
        }
    }
    // single file: "C:\dir\file.txt\0"; several: "C:\dir\0a.txt\0b.txt\0\0"
    let parts: Vec<String> = buf.split(|&c| c == 0).take_while(|s| !s.is_empty()).map(String::from_utf16_lossy).collect();
    match parts.len() {
        0 => vec![],
        1 => vec![parts[0].clone().into()],
        _ => {
            let dir = std::path::PathBuf::from(&parts[0]);
            parts[1..].iter().map(|f| dir.join(f)).collect()
        }
    }
}

/// Plays a sound file (WAV, MP3, WMA…) once, in the background, through Windows' MCI.
pub fn play_sound(path: &std::path::Path) {
    use windows_sys::Win32::Media::Multimedia::mciSendStringW;
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    if test_note("sounds.txt", &path.display().to_string()) {
        return;
    }
    let alias = format!("wsnd{}", N.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
    let path = path.display().to_string().replace('"', "");
    std::thread::spawn(move || {
        let send = |cmd: String| unsafe { mciSendStringW(wide(&cmd).as_ptr(), std::ptr::null_mut(), 0, std::ptr::null_mut()) };
        if send(format!("open \"{path}\" type mpegvideo alias {alias}")) == 0 {
            send(format!("play {alias} wait"));
            send(format!("close {alias}"));
        }
    });
}

/// Plays the Windows notification sound (for the "Play" button when no custom sound is set).
pub fn play_default_sound() {
    use windows_sys::Win32::Media::Audio::{PlaySoundW, SND_ALIAS, SND_ASYNC};
    if test_note("sounds.txt", "default") {
        return;
    }
    let name = wide("Notification.Default");
    unsafe {
        PlaySoundW(name.as_ptr(), std::ptr::null_mut(), SND_ALIAS | SND_ASYNC);
    }
}

fn set(key: &str, name: Option<&str>, value: &str) {
    let k = wide(key);
    let n = name.map(wide);
    let v = wide(value);
    unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            k.as_ptr(),
            n.as_ref().map_or(std::ptr::null(), |n| n.as_ptr()),
            REG_SZ,
            v.as_ptr() as *const _,
            (v.len() * 2) as u32,
        );
    }
}

/// Registers the notification identity (name + icon) and the `whatsapprs:` link that brings
/// the window back when a notification is clicked.
pub fn register_notifications() {
    if headless() {
        return;
    }
    // Windows caches toast icons by path, so a redesigned icon gets a new file name.
    let dir = crate::store::data_dir();
    let _ = std::fs::remove_file(dir.join("icon.png"));
    let icon = dir.join("icon-v2.png");
    let (rgba, w, h) = crate::icon::rgba(128);
    let png = crate::icon::png(&rgba, w, h);
    if std::fs::read(&icon).ok().as_deref() != Some(&png[..]) {
        let _ = std::fs::write(&icon, png);
    }
    // the arrow on a notification's reply box
    let send = dir.join("send-v1.png");
    let png = crate::icon::png(&send_arrow(32), 32, 32);
    if std::fs::read(&send).ok().as_deref() != Some(&png[..]) {
        let _ = std::fs::write(&send, png);
    }
    let _ = SEND_ICON.set(send.to_string_lossy().replace('\\', "/"));
    let key = format!(r"Software\Classes\AppUserModelId\{AUMID}");
    set(&key, Some("DisplayName"), TITLE);
    set(&key, Some("IconUri"), &icon.to_string_lossy());
    // The URL protocol points at this exe's path, which changes when a portable copy moves,
    // so a portable copy does not register one.
    if !crate::store::portable() {
        if let Ok(exe) = std::env::current_exe() {
            set(r"Software\Classes\whatsapprs", None, "URL:WhatsApp (Rust)");
            set(r"Software\Classes\whatsapprs", Some("URL Protocol"), "");
            set(r"Software\Classes\whatsapprs\shell\open\command", None, &format!("\"{}\" \"%1\"", exe.display()));
        }
    }
}

/// The reply box's send arrow file (forward slashes, for a `file:///` link).
static SEND_ICON: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// A grey paper-plane arrow pointing right, `n`×`n` RGBA, smoothed by 4×4 samples a pixel.
fn send_arrow(n: u32) -> Vec<u8> {
    let k = n as f32 / 32.0;
    let poly = [(4.0, 5.0), (28.0, 16.0), (4.0, 27.0), (8.5, 16.0)].map(|(x, y)| (x * k, y * k));
    let inside = |x: f32, y: f32| {
        let mut odd = false;
        for i in 0..poly.len() {
            let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
            if (a.1 > y) != (b.1 > y) && x < a.0 + (y - a.1) * (b.0 - a.0) / (b.1 - a.1) {
                odd = !odd;
            }
        }
        odd
    };
    let mut out = Vec::with_capacity((n * n * 4) as usize);
    for py in 0..n {
        for px in 0..n {
            let hits = (0..16).filter(|i| inside(px as f32 + (i % 4) as f32 / 4.0 + 0.125, py as f32 + (i / 4) as f32 / 4.0 + 0.125)).count();
            out.extend_from_slice(&[0x86, 0x96, 0xa0, (hits * 255 / 16) as u8]);
        }
    }
    out
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&apos;")
}

/// The choices in a notification's "Mute for" list: id, label, seconds (-1 = always).
pub const MUTE_TIMES: [(&str, &str, i64); 5] =
    [("15m", "15 minutes", 15 * 60), ("1h", "1 hour", 3600), ("8h", "8 hours", 8 * 3600), ("1w", "1 week", 7 * 86400), ("always", "Always", -1)];

/// Mutes picked in notifications: the chat and an id from `MUTE_TIMES`. The UI thread takes
/// them, woken by `TOAST_WAKE`.
pub static TOAST_MUTES: std::sync::Mutex<Vec<(String, String)>> = std::sync::Mutex::new(Vec::new());
/// Chats whose notification's "Mark as read" button was clicked (taken the same way).
pub static TOAST_READS: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
/// Replies typed in a notification's box: the chat and the text (taken the same way).
pub static TOAST_REPLIES: std::sync::Mutex<Vec<(String, String)>> = std::sync::Mutex::new(Vec::new());
pub static TOAST_WAKE: std::sync::OnceLock<Box<dyn Fn() + Send + Sync>> = std::sync::OnceLock::new();

/// The newest notification of each chat. Windows only reports button clicks while these live.
static TOASTS: std::sync::Mutex<std::collections::BTreeMap<String, ToastNotification>> = std::sync::Mutex::new(std::collections::BTreeMap::new());

/// What a click on a notification's Mute button picked, if that's what was clicked.
fn picked_mute(args: &windows::core::Ref<windows::core::IInspectable>) -> Option<String> {
    use windows::Foundation::IPropertyValue;
    use windows::UI::Notifications::ToastActivatedEventArgs;
    use windows::core::Interface;
    let a = args.as_ref()?.cast::<ToastActivatedEventArgs>().ok()?;
    if a.Arguments().ok()? != "mute" {
        return None;
    }
    let v = a.UserInput().ok()?.Lookup(&HSTRING::from("time")).ok()?;
    Some(v.cast::<IPropertyValue>().ok()?.GetString().ok()?.to_string())
}

/// The text typed in a notification's reply box, if its send button was what was clicked.
fn typed_reply(args: &windows::core::Ref<windows::core::IInspectable>) -> Option<String> {
    use windows::Foundation::IPropertyValue;
    use windows::UI::Notifications::ToastActivatedEventArgs;
    use windows::core::Interface;
    let a = args.as_ref()?.cast::<ToastActivatedEventArgs>().ok()?;
    if a.Arguments().ok()? != "reply" {
        return None;
    }
    let v = a.UserInput().ok()?.Lookup(&HSTRING::from("reply")).ok()?;
    let t = v.cast::<IPropertyValue>().ok()?.GetString().ok()?.to_string();
    let t = t.trim().replace("\r\n", "\n").replace('\r', "\n");
    (!t.is_empty()).then_some(t)
}

/// Whether this notification button (by its `arguments`) was the one clicked.
fn clicked(args: &windows::core::Ref<windows::core::IInspectable>, what: &str) -> bool {
    use windows::UI::Notifications::ToastActivatedEventArgs;
    use windows::core::Interface;
    args.as_ref().and_then(|a| a.cast::<ToastActivatedEventArgs>().ok()).and_then(|a| a.Arguments().ok()).is_some_and(|a| a == what)
}

fn toast_xml(title: &str, body: &str, sound: bool) -> String {
    let mut x = String::new();
    x += r#"<toast activationType="protocol" launch="whatsapprs:open">"#;
    x += r#"<visual><binding template="ToastGeneric">"#;
    x += &format!("<text>{}</text>", esc(title));
    x += &format!("<text>{}</text>", esc(body));
    x += "</binding></visual>";
    // a box to answer right there (its send arrow sits in the box), then mute and read
    x += r#"<actions><input id="reply" type="text" placeHolderContent="Type a reply"/>"#;
    x += r#"<input id="time" type="selection" title="Mute this chat for" defaultInput="1h">"#;
    for (id, label, _) in MUTE_TIMES {
        x += &format!(r#"<selection id="{id}" content="{label}"/>"#);
    }
    x += "</input>";
    let img = SEND_ICON.get().map(|p| format!(r#" imageUri="file:///{}""#, esc(p))).unwrap_or_default();
    x += &format!(r#"<action content="Send" arguments="reply" activationType="foreground" hint-inputId="reply"{img}/>"#);
    x += r#"<action content="Mute" arguments="mute" activationType="foreground"/>"#;
    x += r#"<action content="Mark as read" arguments="read" activationType="foreground"/></actions>"#;
    if !sound {
        x += r#"<audio silent="true"/>"#;
    }
    x + "</toast>"
}

/// Shows a message notification, with a box to reply, a list to mute the chat for a while
/// and a button to mark it read. There is one per chat: a newer one replaces the older one.
pub fn notify(title: &str, body: &str, chat: &str, sound: bool) {
    if test_note("notified.txt", &format!("{title}: {body}")) {
        return;
    }
    let x = toast_xml(title, body, sound);
    let r: windows::core::Result<()> = (|| {
        let doc = XmlDocument::new()?;
        doc.LoadXml(&HSTRING::from(x))?;
        let toast = ToastNotification::CreateToastNotification(&doc)?;
        let jid = chat.to_string();
        toast.Activated(&TypedEventHandler::new(move |_, args| {
            let picked = if let Some(time) = picked_mute(&args) {
                TOAST_MUTES.lock().unwrap().push((jid.clone(), time));
                true
            } else if let Some(text) = typed_reply(&args) {
                TOAST_REPLIES.lock().unwrap().push((jid.clone(), text));
                true
            } else if clicked(&args, "read") {
                TOAST_READS.lock().unwrap().push(jid.clone());
                true
            } else {
                false
            };
            if let (true, Some(wake)) = (picked, TOAST_WAKE.get()) {
                wake();
            }
            Ok(())
        }))?;
        let tag: String = chat.chars().filter(|c| c.is_ascii_alphanumeric()).take(60).collect();
        toast.SetTag(&HSTRING::from(tag))?;
        ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(AUMID))?.Show(&toast)?;
        TOASTS.lock().unwrap().insert(chat.to_string(), toast);
        Ok(())
    })();
    if let Err(e) = r {
        log::warn!("notification: {e}");
    }
}

/// Calls answered (true) or declined in their notification, by call id; taken like the mutes.
pub static TOAST_CALLS: std::sync::Mutex<Vec<(String, bool)>> = std::sync::Mutex::new(Vec::new());

/// A call ringing: a notification that stays up, with Answer and Decline. Silent (the app
/// plays the ringtone itself).
pub fn notify_call(title: &str, body: &str, id: &str) {
    if test_note("notified.txt", &format!("call {title}: {body}")) {
        return;
    }
    let mut x = String::new();
    x += r#"<toast scenario="incomingCall" activationType="protocol" launch="whatsapprs:open">"#;
    x += r#"<visual><binding template="ToastGeneric">"#;
    x += &format!("<text>{}</text><text>{}</text>", esc(title), esc(body));
    x += "</binding></visual><actions>";
    x += r#"<action content="Decline" arguments="decline" activationType="foreground"/>"#;
    x += r#"<action content="Answer" arguments="accept" activationType="foreground"/>"#;
    x += r#"</actions><audio silent="true"/></toast>"#;
    let r: windows::core::Result<()> = (|| {
        let doc = XmlDocument::new()?;
        doc.LoadXml(&HSTRING::from(x))?;
        let toast = ToastNotification::CreateToastNotification(&doc)?;
        let call = id.to_string();
        toast.Activated(&TypedEventHandler::new(move |_, args| {
            let answer = if clicked(&args, "accept") {
                Some(true)
            } else if clicked(&args, "decline") {
                Some(false)
            } else {
                None
            };
            if let Some(a) = answer {
                TOAST_CALLS.lock().unwrap().push((call.clone(), a));
                if let Some(wake) = TOAST_WAKE.get() {
                    wake();
                }
            }
            Ok(())
        }))?;
        toast.SetTag(&HSTRING::from("call"))?;
        ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(AUMID))?.Show(&toast)?;
        TOASTS.lock().unwrap().insert("call".to_string(), toast);
        Ok(())
    })();
    if let Err(e) = r {
        log::warn!("call notification: {e}");
    }
}

/// Takes the ringing call's notification away (answered, declined or over).
pub fn hide_call_notification() {
    if let Some(t) = TOASTS.lock().unwrap().remove("call") {
        if let Ok(n) = ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(AUMID)) {
            let _ = n.Hide(&t);
        }
    }
}

/// The open window; its title may start with an unread count, "(3) Mero Chat".
fn find_main_window() -> windows_sys::Win32::Foundation::HWND {
    use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::{EnumWindows, GetClassNameW, GetWindowTextW};
    unsafe extern "system" fn each(h: HWND, out: LPARAM) -> BOOL {
        let mut buf = [0u16; 256];
        unsafe {
            let n = GetClassNameW(h, buf.as_mut_ptr(), 256);
            if String::from_utf16_lossy(&buf[..n.max(0) as usize]) != "Window Class" {
                return 1;
            }
            let n = GetWindowTextW(h, buf.as_mut_ptr(), 256);
            let t = String::from_utf16_lossy(&buf[..n.max(0) as usize]);
            if t == TITLE || (t.starts_with('(') && t.ends_with(&format!(") {TITLE}"))) {
                *(out as *mut HWND) = h;
                return 0;
            }
        }
        1
    }
    let mut found: HWND = std::ptr::null_mut();
    unsafe {
        EnumWindows(Some(each), &mut found as *mut HWND as LPARAM);
    }
    found
}

/// Single-instance guard. Returns false if another copy is already running (and, with
/// `show`, brings its window to the front, even if it was hidden in the background).
pub fn claim_main_instance(show: bool) -> bool {
    unsafe {
        let name = wide("mero-chat-main-window");
        // the handle is deliberately never closed: it lives as long as the process
        let _ = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
        if GetLastError() == windows_sys::Win32::Foundation::ERROR_ALREADY_EXISTS {
            let h = find_main_window();
            if show && !h.is_null() {
                ShowWindow(h, SW_RESTORE);
                SetForegroundWindow(h);
            }
            return false;
        }
        true
    }
}

/// A file's thumbnail as Explorer shows it (for a video, a frame from it): width, height and
/// top-down BGRA pixels, at least `size` on its longer side when Windows has one that big.
/// Call it on a thread of its own: it sets up a single-threaded COM apartment.
/// What a drop turned out to be.
pub enum Dropped {
    Files(Vec<std::path::PathBuf>),
    /// Something was dragged over the window, but it offered nothing that can be turned into
    /// a file: the window says so rather than ignoring it.
    Unusable(String),
}

static DROP_SINK: std::sync::Mutex<Option<std::sync::mpsc::Sender<Dropped>>> = std::sync::Mutex::new(None);
static DROP_CTX: std::sync::Mutex<Option<egui::Context>> = std::sync::Mutex::new(None);
static DROP_HOVER: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static DROP_READY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Where a finished drop goes, and what wakes the window to collect it.
pub fn drop_sink(tx: std::sync::mpsc::Sender<Dropped>, ctx: egui::Context) {
    *DROP_SINK.lock().unwrap() = Some(tx);
    *DROP_CTX.lock().unwrap() = Some(ctx);
}

/// Whether something is being dragged over the window right now.
pub fn drop_hover() -> bool {
    DROP_HOVER.load(std::sync::atomic::Ordering::Relaxed)
}

fn drop_wake() {
    if let Some(ctx) = DROP_CTX.lock().unwrap().as_ref() {
        ctx.request_repaint();
    }
}

fn drop_send(d: Dropped) {
    if let Some(tx) = DROP_SINK.lock().unwrap().as_ref() {
        let _ = tx.send(d);
    }
    drop_wake();
}

/// Takes over the window's drops. Windows hands a drag to one target per window, and the
/// default one only understands a plain file path, which is why a thumbnail dragged out of a
/// PDF reader arrived as nothing at all.
pub fn register_drop(hwnd: *mut core::ffi::c_void) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Com::COINIT_APARTMENTTHREADED;
    use windows::Win32::System::Com::CoInitializeEx;
    use windows::Win32::System::Ole::{IDropTarget, OleInitialize, RegisterDragDrop};
    static LAST_HWND: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
    let h = hwnd as isize;
    let same = LAST_HWND.swap(h, std::sync::atomic::Ordering::SeqCst) == h;
    let was = DROP_READY.load(std::sync::atomic::Ordering::Acquire);
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let _ = OleInitialize(None);
        let target: IDropTarget = drop_target::Target.into();
        match RegisterDragDrop(HWND_(hwnd), Some(&target)) {
            Ok(()) => {
                DROP_READY.store(true, std::sync::atomic::Ordering::Release);
                if !was || !same {
                    log::info!("drops: this window now takes its own, at {h:x}");
                }
            }
            Err(e) => {
                DROP_READY.store(false, std::sync::atomic::Ordering::Release);
                log::warn!("drops: couldn't take over this window's drops: {e}");
            }
        }
    }
}

/// Whether the window's drops are ours (a failed takeover is worth knowing about).
pub fn drop_ready() -> bool {
    DROP_READY.load(std::sync::atomic::Ordering::Acquire)
}

fn HWND_(h: *mut core::ffi::c_void) -> windows::Win32::Foundation::HWND {
    windows::Win32::Foundation::HWND(h)
}

/// The drop target: what Windows talks to while something is dragged over the window.
mod drop_target {
    use super::{Dropped, drop_send, DROP_HOVER};
    use windows::core::{implement, Ref, Result};
    use windows::Win32::System::Com::{DVASPECT_CONTENT, FORMATETC, IDataObject, IStream, STGMEDIUM, TYMED, TYMED_GDI, TYMED_HGLOBAL, TYMED_ISTREAM};
    use windows::Win32::System::Ole::{IDropTarget, IDropTarget_Impl, ReleaseStgMedium};
    use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
    use windows::Win32::UI::Shell::DROPFILES;
    use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
    use windows_sys::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
    use windows_sys::Win32::UI::Shell::DragQueryFileW;

    const CF_HDROP: u16 = 15;
    const CF_DIB: u16 = 8;

    #[implement(IDropTarget)]
    pub struct Target;

    /// What this drag says it can give, in its own words.
    fn offered(data: &IDataObject) -> String {
        let mut names = Vec::new();
        let checks: [(&str, u16, TYMED); 6] = [
            ("file list", CF_HDROP, TYMED_HGLOBAL),
            ("file descriptor", clipboard_format("FileGroupDescriptorW"), TYMED_HGLOBAL),
            ("file descriptor (ANSI)", clipboard_format("FileGroupDescriptor"), TYMED_HGLOBAL),
            ("file contents", clipboard_format("FileContents"), TYMED_ISTREAM),
            ("bitmap", CF_DIB, TYMED_HGLOBAL),
            ("bitmap handle", 2, TYMED_GDI),
        ];
        for (name, format, tymed) in checks {
            if format != 0 && unsafe { has(data, format, tymed) } {
                names.push(name);
            }
        }
        if names.is_empty() { "nothing this app knows".to_string() } else { names.join(", ") }
    }

    unsafe fn has(data: &IDataObject, format: u16, tymed: TYMED) -> bool {
        let fe = FORMATETC { cfFormat: format, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: tymed.0 as u32 };
        unsafe { data.QueryGetData(&fe).is_ok() }
    }

    impl IDropTarget_Impl for Target_Impl {
        fn DragEnter(&self, data: Ref<'_, IDataObject>, _keys: MODIFIERKEYS_FLAGS, _pt: &windows::Win32::Foundation::POINTL, effect: *mut windows::Win32::System::Ole::DROPEFFECT) -> Result<()> {
            DROP_HOVER.store(true, std::sync::atomic::Ordering::Relaxed);
            if let Ok(d) = data.ok() {
                log::info!("drops: something dragged in, offering {}", offered(d));
            }
            super::drop_wake();
            unsafe { *effect = windows::Win32::System::Ole::DROPEFFECT_COPY };
            Ok(())
        }

        fn DragOver(&self, _keys: MODIFIERKEYS_FLAGS, _pt: &windows::Win32::Foundation::POINTL, effect: *mut windows::Win32::System::Ole::DROPEFFECT) -> Result<()> {
            unsafe { *effect = windows::Win32::System::Ole::DROPEFFECT_COPY };
            Ok(())
        }

        fn DragLeave(&self) -> Result<()> {
            DROP_HOVER.store(false, std::sync::atomic::Ordering::Relaxed);
            super::drop_wake();
            Ok(())
        }

        fn Drop(&self, data: Ref<'_, IDataObject>, _keys: MODIFIERKEYS_FLAGS, _pt: &windows::Win32::Foundation::POINTL, effect: *mut windows::Win32::System::Ole::DROPEFFECT) -> Result<()> {
            DROP_HOVER.store(false, std::sync::atomic::Ordering::Relaxed);
            unsafe { *effect = windows::Win32::System::Ole::DROPEFFECT_COPY };
            let Ok(data) = data.ok() else {
                drop_send(Dropped::Unusable("That drag had nothing in it.".into()));
                return Ok(());
            };
            log::info!("drops: let go, offering {}", offered(data));
            let files = unsafe { extract(data) };
            log::info!("drops: took {} file(s): {}", files.len(), files.iter().map(|p| p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()).collect::<Vec<_>>().join(", "));
            if files.is_empty() {
                drop_send(Dropped::Unusable("That drag didn't offer a file this app can take. Save it first, then drag the saved file.".into()));
            } else {
                drop_send(Dropped::Files(files));
            }
            Ok(())
        }
    }

    fn clipboard_format(name: &str) -> u16 {
        let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        unsafe { RegisterClipboardFormatW(windows::core::PCWSTR(wide.as_ptr())) as u16 }
    }

    unsafe fn get(data: &IDataObject, format: u16, index: i32, tymed: TYMED) -> Option<STGMEDIUM> {
        let fe = FORMATETC { cfFormat: format, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: index, tymed: tymed.0 as u32 };
        unsafe { data.GetData(&fe).ok() }
    }

    unsafe fn bytes(handle: *mut core::ffi::c_void) -> Option<Vec<u8>> {
        if handle.is_null() {
            return None;
        }
        unsafe {
            let p = GlobalLock(handle);
            if p.is_null() {
                return None;
            }
            let n = GlobalSize(handle);
            let out = std::slice::from_raw_parts(p as *const u8, n).to_vec();
            GlobalUnlock(handle);
            Some(out)
        }
    }

    /// The paths in a plain file list (Explorer, and anything that hands over real files).
    unsafe fn hdrop_paths(handle: *mut core::ffi::c_void) -> Vec<std::path::PathBuf> {
        let mut out = Vec::new();
        let hdrop = handle;
        let n = unsafe { DragQueryFileW(hdrop, u32::MAX, std::ptr::null_mut(), 0) };
        for i in 0..n {
            let len = unsafe { DragQueryFileW(hdrop, i, std::ptr::null_mut(), 0) } as usize;
            let mut buf = vec![0u16; len + 1];
            let got = unsafe { DragQueryFileW(hdrop, i, buf.as_mut_ptr(), buf.len() as u32) } as usize;
            if got > 0 {
                out.push(std::path::PathBuf::from(String::from_utf16_lossy(&buf[..got])));
            }
        }
        out
    }

    /// The file names in a "file group descriptor": one entry per dragged item, each 592 bytes
    /// with its name at byte 72.
    fn descriptor_names(handle: *mut core::ffi::c_void) -> Vec<String> {
        let Some(b) = (unsafe { bytes(handle) }) else { return vec![] };
        if b.len() < 4 {
            return vec![];
        }
        let count = u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize;
        let mut out = Vec::new();
        for i in 0..count {
            let at = 4 + i * 592;
            if at + 72 + 520 > b.len() {
                break;
            }
            let name: Vec<u16> = b[at + 72..at + 72 + 520].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|c| *c != 0).collect();
            let name = String::from_utf16_lossy(&name);
            out.push(if name.is_empty() { format!("Dropped file {}", i + 1) } else { name });
        }
        out
    }

    /// A file name from the source program, made safe to write here.
    fn safe_name(name: &str) -> String {
        let base = name.rsplit(['\\', '/']).next().unwrap_or(name);
        let cleaned: String = base.chars().map(|c| if matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|') { '_' } else { c }).collect();
        let cleaned = cleaned.trim().trim_matches('.').to_string();
        if cleaned.is_empty() { "Dropped file".into() } else { cleaned }
    }

    fn unique_path(name: &str) -> std::path::PathBuf {
        let dir = crate::media::paste_dir();
        let mut path = dir.join(safe_name(name));
        let mut n = 2;
        while path.exists() {
            let base = safe_name(name);
            let (stem, ext) = match base.rsplit_once('.') {
                Some((s, e)) => (s.to_string(), format!(".{e}")),
                None => (base.clone(), String::new()),
            };
            path = dir.join(format!("{stem} ({n}){ext}"));
            n += 1;
        }
        path
    }

    /// Pulls the contents behind a file descriptor entry into a file of our own.
    unsafe fn save_stream(stream: Option<&IStream>, name: &str) -> Option<std::path::PathBuf> {
        let stream = stream?;
        let path = unique_path(name);
        let mut file = std::fs::File::create(&path).ok()?;
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            let mut read = 0u32;
            let hr = unsafe { stream.Read(buf.as_mut_ptr() as *mut core::ffi::c_void, buf.len() as u32, Some(&mut read)) };
            if hr.is_err() {
                break;
            }
            if read == 0 {
                break;
            }
            use std::io::Write;
            file.write_all(&buf[..read as usize]).ok()?;
        }
        Some(path)
    }

    /// A bitmap offered as a device-independent bitmap, written as a .bmp.
    unsafe fn save_dib(handle: *mut core::ffi::c_void) -> Option<std::path::PathBuf> {
        let dib = unsafe { bytes(handle) }?;
        if dib.len() < 40 {
            return None;
        }
        let header = u32::from_le_bytes([dib[0], dib[1], dib[2], dib[3]]) as usize;
        let bits = u16::from_le_bytes([dib[14], dib[15]]);
        let compression = u32::from_le_bytes([dib[16], dib[17], dib[18], dib[19]]);
        let colours = u32::from_le_bytes([dib[32], dib[33], dib[34], dib[35]]) as usize;
        let mut offset = 14 + header;
        if bits <= 8 {
            let n = if colours != 0 { colours } else { 1usize << bits };
            offset += n * 4;
        }
        if compression == 3 || compression == 6 {
            offset += 12;
        }
        if offset > 14 + dib.len() {
            return None;
        }
        let mut out = Vec::with_capacity(14 + dib.len());
        out.extend_from_slice(b"BM");
        out.extend_from_slice(&((14 + dib.len()) as u32).to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&(offset as u32).to_le_bytes());
        out.extend_from_slice(&dib);
        let path = unique_path("Dropped picture.bmp");
        std::fs::write(&path, &out).ok()?;
        Some(path)
    }

    /// The name Windows knows a clipboard format by ("PNG", "image/png", …).
    fn format_name(format: u16) -> String {
        match format {
            2 => return "Bitmap".into(),
            8 => return "DIB".into(),
            15 => return "HDROP".into(),
            13 => return "UnicodeText".into(),
            _ => {}
        }
        let mut buf = [0u16; 128];
        let n = unsafe { windows::Win32::System::DataExchange::GetClipboardFormatNameW(format as u32, &mut buf) };
        String::from_utf16_lossy(&buf[..n.max(0) as usize])
    }

    /// What a blob of bytes actually is, whatever the format called itself.
    fn sniff(bytes: &[u8]) -> Option<(&'static str, &'static str)> {
        let start = |sig: &[u8]| bytes.len() >= sig.len() && &bytes[..sig.len()] == sig;
        if start(&[0x89, b'P', b'N', b'G']) {
            Some(("png", "image/png"))
        } else if start(&[0xFF, 0xD8, 0xFF]) {
            Some(("jpg", "image/jpeg"))
        } else if start(b"%PDF") {
            Some(("pdf", "application/pdf"))
        } else if start(b"GIF8") {
            Some(("gif", "image/gif"))
        } else if start(b"BM") {
            Some(("bmp", "image/bmp"))
        } else if start(b"II*\0") || start(b"MM\0*") {
            Some(("tif", "image/tiff"))
        } else if start(b"PK\x03\x04") {
            Some(("zip", "application/zip"))
        } else {
            None
        }
    }

    /// A picture offered only as a bitmap handle (no DIB): read its pixels out and write a
    /// .bmp, which is what a reader offers when it renders the page itself.
    unsafe fn save_hbitmap(handle: *mut core::ffi::c_void) -> Option<std::path::PathBuf> {
        use windows_sys::Win32::Graphics::Gdi::{BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, GetDC, GetDIBits, GetObjectW, ReleaseDC};
        if handle.is_null() {
            return None;
        }
        unsafe {
            let mut bm: BITMAP = std::mem::zeroed();
            if GetObjectW(handle as _, std::mem::size_of::<BITMAP>() as i32, &mut bm as *mut _ as *mut core::ffi::c_void) == 0 {
                return None;
            }
            let (w, h) = (bm.bmWidth, bm.bmHeight.abs());
            if w <= 0 || h <= 0 {
                return None;
            }
            let dc = GetDC(std::ptr::null_mut());
            let mut bi: BITMAPINFO = std::mem::zeroed();
            bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            bi.bmiHeader.biWidth = w;
            bi.bmiHeader.biHeight = h;
            bi.bmiHeader.biPlanes = 1;
            bi.bmiHeader.biBitCount = 24;
            bi.bmiHeader.biCompression = BI_RGB;
            let stride = (w * 3 + 3) & !3;
            let mut pixels = vec![0u8; (stride * h) as usize];
            let got = GetDIBits(dc, handle as _, 0, h as u32, pixels.as_mut_ptr() as *mut core::ffi::c_void, &mut bi, DIB_RGB_COLORS);
            ReleaseDC(std::ptr::null_mut(), dc);
            if got == 0 {
                return None;
            }
            let header = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            let offset = 14 + header;
            let mut out = Vec::with_capacity(offset as usize + pixels.len());
            out.extend_from_slice(b"BM");
            out.extend_from_slice(&((offset as usize + pixels.len()) as u32).to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes());
            out.extend_from_slice(&offset.to_le_bytes());
            out.extend_from_slice(&bi.bmiHeader.biSize.to_le_bytes());
            out.extend_from_slice(&bi.bmiHeader.biWidth.to_le_bytes());
            out.extend_from_slice(&bi.bmiHeader.biHeight.to_le_bytes());
            out.extend_from_slice(&bi.bmiHeader.biPlanes.to_le_bytes());
            out.extend_from_slice(&bi.bmiHeader.biBitCount.to_le_bytes());
            out.extend_from_slice(&bi.bmiHeader.biCompression.to_le_bytes());
            out.extend_from_slice(&bi.bmiHeader.biSizeImage.to_le_bytes());
            out.extend_from_slice(&bi.bmiHeader.biXPelsPerMeter.to_le_bytes());
            out.extend_from_slice(&bi.bmiHeader.biYPelsPerMeter.to_le_bytes());
            out.extend_from_slice(&bi.bmiHeader.biClrUsed.to_le_bytes());
            out.extend_from_slice(&bi.bmiHeader.biClrImportant.to_le_bytes());
            out.extend_from_slice(&pixels);
            let path = unique_path("Dropped page.bmp");
            std::fs::write(&path, &out).ok()?;
            Some(path)
        }
    }

    /// Anything else the source is willing to hand over as a blob: taken by what the bytes
    /// turn out to be, so a page dragged out of a reader arrives whichever format that reader
    /// chose to advertise.
    unsafe fn generic(data: &IDataObject) -> Option<std::path::PathBuf> {
        use windows::Win32::System::Com::{DATADIR_GET, IEnumFORMATETC};
        let enumerator: IEnumFORMATETC = unsafe { data.EnumFormatEtc(DATADIR_GET.0 as u32) }.ok()?;
        for _ in 0..32 {
            let mut one = [FORMATETC::default()];
            let mut got = 0u32;
            if unsafe { enumerator.Next(&mut one, Some(&mut got)) }.is_err() || got == 0 {
                break;
            }
            let fe = one[0];
            if fe.cfFormat == CF_HDROP || fe.cfFormat == CF_DIB {
                continue; // already tried properly above
            }
            let Some(mut m) = (unsafe { get(data, fe.cfFormat, fe.lindex.max(-1), TYMED_HGLOBAL) }) else { continue };
            let bytes = unsafe { bytes(m.u.hGlobal.0) };
            unsafe { ReleaseStgMedium(&mut m) };
            let Some(bytes) = bytes.filter(|b| b.len() > 8) else { continue };
            if let Some((ext, _mime)) = sniff(&bytes) {
                let name = format!("Dropped {}.{ext}", format_name(fe.cfFormat));
                let path = unique_path(&name);
                if std::fs::write(&path, &bytes).is_ok() {
                    return Some(path);
                }
            }
        }
        None
    }

    unsafe fn extract(data: &IDataObject) -> Vec<std::path::PathBuf> {
        let mut out = Vec::new();
        // 1. real files
        if let Some(mut m) = unsafe { get(data, CF_HDROP, -1, TYMED_HGLOBAL) } {
            out = unsafe { hdrop_paths(m.u.hGlobal.0) };
            unsafe { ReleaseStgMedium(&mut m) };
            if !out.is_empty() {
                return out;
            }
        }
        // 2. a virtual file: a name, and its contents as a stream (PDF readers, browsers,
        //    mail programs and anything else that shows a thumbnail of something it hasn't
        //    saved anywhere)
        let descriptor = clipboard_format("FileGroupDescriptorW");
        if descriptor != 0
            && let Some(mut m) = unsafe { get(data, descriptor, -1, TYMED_HGLOBAL) }
        {
            let names = descriptor_names(m.u.hGlobal.0);
            unsafe { ReleaseStgMedium(&mut m) };
            let contents = clipboard_format("FileContents");
            if contents != 0 {
                for (i, name) in names.iter().enumerate() {
                    if let Some(mut s) = unsafe { get(data, contents, i as i32, TYMED_ISTREAM) } {
                        if let Some(path) = unsafe { save_stream(s.u.pstm.as_ref(), name) } {
                            out.push(path);
                        }
                        unsafe { ReleaseStgMedium(&mut s) };
                    }
                }
            }
            if !out.is_empty() {
                return out;
            }
        }
        // 3. a picture offered as a bitmap
        if let Some(mut m) = unsafe { get(data, CF_DIB, -1, TYMED_HGLOBAL) } {
            if let Some(path) = unsafe { save_dib(m.u.hGlobal.0) } {
                out.push(path);
            }
            unsafe { ReleaseStgMedium(&mut m) };
            if !out.is_empty() {
                return out;
            }
        }
        // 3b. a picture offered only as a bitmap handle
        if let Some(mut m) = unsafe { get(data, 2, -1, TYMED_GDI) } {
            if let Some(path) = unsafe { save_hbitmap(m.u.hBitmap.0 as *mut core::ffi::c_void) } {
                out.push(path);
            }
            unsafe { ReleaseStgMedium(&mut m) };
            if !out.is_empty() {
                return out;
            }
        }
        // 4. anything else it will hand over as a blob, taken by what the bytes are
        if let Some(path) = unsafe { generic(data) } {
            out.push(path);
        }
        out
    }

    // DROPFILES is what a file list is made of; kept so the format is documented here.
    #[allow(dead_code)]
    fn _dropfiles_shape(_d: DROPFILES) {}
}

/// Hands a file to Windows as a real drag, so it can be dropped on the desktop, into a
/// folder, or on another program (which gets it as a normal file). The drag runs on its own
/// thread because it blocks until the drop finishes.
pub fn drag_out(path: std::path::PathBuf) {
    std::thread::spawn(move || {
        if let Err(e) = drag::file_drag(&path) {
            log::warn!("drag out failed: {e}");
        }
    });
}

mod drag {
    use windows::core::{implement, BOOL, HSTRING, Result};
    use windows::Win32::Foundation::{DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, S_OK};
    use windows::Win32::System::Com::{CoTaskMemFree, IDataObject, COINIT_APARTMENTTHREADED, CoInitializeEx};
    use windows::Win32::System::Ole::{DoDragDrop, IDropSource, IDropSource_Impl, OleInitialize, DROPEFFECT, DROPEFFECT_COPY};
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
    use windows::Win32::UI::Shell::Common::ITEMIDLIST;
    use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
    use windows::Win32::UI::Shell::{SHCreateDataObject, SHParseDisplayName};

    /// The drag source Windows asks while the mouse is down: keep going, drop, or cancel.
    #[implement(IDropSource)]
    struct Source;

    impl IDropSource_Impl for Source_Impl {
        fn QueryContinueDrag(&self, fescapepressed: BOOL, _keys: MODIFIERKEYS_FLAGS) -> windows::core::HRESULT {
            if fescapepressed.as_bool() {
                return DRAGDROP_S_CANCEL;
            }
            // still holding the left button? otherwise the drop has happened
            let down = unsafe { GetAsyncKeyState(VK_LBUTTON.0 as i32) } as u16 & 0x8000 != 0;
            if down { S_OK } else { DRAGDROP_S_DROP }
        }

        fn GiveFeedback(&self, _effect: DROPEFFECT) -> windows::core::HRESULT {
            DRAGDROP_S_USEDEFAULTCURSORS
        }
    }

    pub fn file_drag(path: &std::path::Path) -> Result<()> {
        unsafe {
            // drag and drop lives in an OLE apartment; harmless if this thread already has one
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let _ = OleInitialize(None);
            let name = HSTRING::from(path.as_os_str());
            let mut pidl: *mut ITEMIDLIST = std::ptr::null_mut();
            SHParseDisplayName(&name, None, &mut pidl, 0, None)?;
            // the shell builds the data object itself: a file list (CF_HDROP) plus the
            // formats Explorer and other programs ask for
            let list: [*const ITEMIDLIST; 1] = [pidl as *const ITEMIDLIST];
            let data: IDataObject = SHCreateDataObject(None, Some(&list), None)?;
            let source: IDropSource = Source.into();
            let mut effect = DROPEFFECT_COPY;
            let _ = DoDragDrop(Some(&data), Some(&source), DROPEFFECT_COPY, &mut effect);
            CoTaskMemFree(Some(pidl as *const core::ffi::c_void));
            Ok(())
        }
    }
}

pub fn shell_thumbnail(path: &std::path::Path, size: i32) -> Option<(u32, u32, Vec<u8>)> {
    use windows::Win32::Foundation::SIZE;
    use windows::Win32::Graphics::Gdi::{BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDIBits, GetObjectW, HGDIOBJ};
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
    use windows::Win32::UI::Shell::{IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_BIGGERSIZEOK, SIIGBF_THUMBNAILONLY};
    unsafe {
        let inited = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let r = (|| {
            let p = windows::core::HSTRING::from(path.as_os_str());
            let f: IShellItemImageFactory = SHCreateItemFromParsingName(&p, None).ok()?;
            let bmp = f.GetImage(SIZE { cx: size, cy: size }, SIIGBF_THUMBNAILONLY | SIIGBF_BIGGERSIZEOK).ok()?;
            let mut info = BITMAP::default();
            GetObjectW(HGDIOBJ(bmp.0), std::mem::size_of::<BITMAP>() as i32, Some(&mut info as *mut BITMAP as *mut _));
            let (w, h) = (info.bmWidth, info.bmHeight.abs());
            let mut bi = BITMAPINFO::default();
            bi.bmiHeader = BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            };
            let mut px = vec![0u8; (w.max(0) * h * 4) as usize];
            let dc = CreateCompatibleDC(None);
            let n = GetDIBits(dc, bmp, 0, h as u32, Some(px.as_mut_ptr() as *mut _), &mut bi, DIB_RGB_COLORS);
            let _ = DeleteDC(dc);
            let _ = DeleteObject(HGDIOBJ(bmp.0));
            (n > 0 && w > 0 && h > 0).then_some((w as u32, h as u32, px))
        })();
        if inited {
            CoUninitialize();
        }
        r
    }
}

// ------------------------------------------------------------------ running in the background

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

/// Starts the app hidden (`--background`) when you sign in to Windows, or stops doing so.
pub fn set_autostart(on: bool) {
    if headless() {
        return;
    }
    use windows_sys::Win32::System::Registry::RegDeleteKeyValueW;
    // A portable copy only adds itself when "Start with Windows" is turned on, and clears the
    // entry when it is turned off again.
    if on {
        if let Ok(exe) = std::env::current_exe() {
            set(RUN_KEY, Some(TITLE), &format!("\"{}\" --background", exe.display()));
        }
    } else {
        let (k, n) = (wide(RUN_KEY), wide(TITLE));
        unsafe {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, k.as_ptr(), n.as_ptr());
        }
    }
}

/// Set by the tray icon: show the window again / quit the app. The UI thread takes them.
pub static TRAY_SHOW: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub static TRAY_QUIT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The tray icon's hidden window (0 = no icon), and what wakes the UI thread.
static TRAY_HWND: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static TRAY_WAKE: std::sync::Mutex<Option<std::sync::Arc<dyn Fn() + Send + Sync>>> = std::sync::Mutex::new(None);

const WM_TRAY: u32 = windows_sys::Win32::UI::WindowsAndMessaging::WM_APP + 1;
const CMD_OPEN: usize = 1;
const CMD_QUIT: usize = 2;
const CMD_UNMUTE: usize = 3;
/// The first of `QUIET_TIMES`; the rest follow.
const CMD_QUIET: usize = 10;

/// The tray menu's ways to mute all notifications: label and seconds (-1 = until unmuted).
const QUIET_TIMES: [(&str, i64); 5] =
    [("Mute for 30 minutes", 30 * 60), ("Mute for 1 hour", 3600), ("Mute for 3 hours", 3 * 3600), ("Mute for 8 hours", 8 * 3600), ("Mute until I unmute", -1)];

/// All notifications are muted until then (unix seconds; -1 = until unmuted, 0 = not muted).
/// Set by the tray menu and by `set_quiet`; the UI thread keeps it in the settings.
pub static QUIET_UNTIL: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);

/// Tells the tray icon's window that `QUIET_UNTIL` changed.
const WM_QUIET: u32 = windows_sys::Win32::UI::WindowsAndMessaging::WM_APP + 2;

/// Mutes all notifications until then, or unmutes them (0).
pub fn set_quiet(until: i64) {
    use std::sync::atomic::Ordering;
    QUIET_UNTIL.store(until, Ordering::SeqCst);
    let hwnd = TRAY_HWND.load(Ordering::SeqCst);
    if hwnd > 1 {
        unsafe {
            windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW(hwnd as _, WM_QUIET, 0, 0);
        }
    }
}

/// "muted" or "muted until 14:30" while all notifications are muted.
pub fn quiet_label() -> Option<String> {
    quiet_text(QUIET_UNTIL.load(std::sync::atomic::Ordering::SeqCst), chrono::Local::now())
}

fn quiet_text(until: i64, now: chrono::DateTime<chrono::Local>) -> Option<String> {
    use chrono::TimeZone;
    if until == -1 {
        return Some("muted".into());
    }
    if until <= now.timestamp() {
        return None;
    }
    let t = chrono::Local.timestamp_opt(until, 0).single()?;
    Some(format!("muted until {}", t.format("%H:%M")))
}

/// The tray icon's tooltip says whether notifications are muted, also once the time is up.
unsafe fn tray_tip(hwnd: windows_sys::Win32::Foundation::HWND) {
    use windows_sys::Win32::UI::Shell::{NIF_TIP, NIM_MODIFY, NOTIFYICONDATAW, Shell_NotifyIconW};
    use windows_sys::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};
    unsafe {
        let mut d: NOTIFYICONDATAW = std::mem::zeroed();
        d.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        d.hWnd = hwnd;
        d.uID = 1;
        d.uFlags = NIF_TIP;
        fill_tip(&mut d);
        Shell_NotifyIconW(NIM_MODIFY, &d);
        KillTimer(hwnd, 1);
        let left = QUIET_UNTIL.load(std::sync::atomic::Ordering::SeqCst) - chrono::Local::now().timestamp();
        if left > 0 {
            // at most an hour at a time: the PC may sleep in between
            SetTimer(hwnd, 1, (left.min(3600) as u32 + 1) * 1000, None);
        }
    }
}

fn fill_tip(d: &mut windows_sys::Win32::UI::Shell::NOTIFYICONDATAW) {
    let tip = match quiet_label() {
        Some(q) => format!("{TITLE} ({q})"),
        None => TITLE.to_string(),
    };
    for (i, c) in tip.encode_utf16().take(d.szTip.len() - 1).enumerate() {
        d.szTip[i] = c;
    }
}

/// Shows or removes the notification-area icon. Clicking it opens the window; right-click
/// offers Open, muting all notifications for a while, and Quit. It runs its own little window and message loop on a thread.
pub fn tray(on: bool, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
    if headless() {
        return;
    }
    use std::sync::atomic::Ordering;
    use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};
    *TRAY_WAKE.lock().unwrap() = Some(wake);
    let hwnd = TRAY_HWND.load(Ordering::SeqCst);
    if on && hwnd == 0 {
        TRAY_HWND.store(1, Ordering::SeqCst); // starting
        let _ = std::thread::Builder::new().name("tray".into()).spawn(tray_thread);
    } else if !on && hwnd > 1 {
        unsafe {
            PostMessageW(hwnd as _, WM_CLOSE, 0, 0);
        }
    }
}

/// Removes the tray icon right away (before the process exits, so no stale icon is left).
pub fn tray_remove() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SendMessageW, WM_CLOSE};
    let hwnd = TRAY_HWND.load(std::sync::atomic::Ordering::SeqCst);
    if hwnd > 1 {
        unsafe {
            SendMessageW(hwnd as _, WM_CLOSE, 0, 0);
        }
    }
}

fn tray_wake() {
    if let Some(w) = TRAY_WAKE.lock().unwrap().as_ref() {
        w();
    }
}

fn tray_icon_data(hwnd: windows_sys::Win32::Foundation::HWND) -> windows_sys::Win32::UI::Shell::NOTIFYICONDATAW {
    use std::sync::atomic::Ordering;
    use windows_sys::Win32::UI::Shell::{NIF_ICON, NIF_MESSAGE, NIF_TIP, NOTIFYICONDATAW};
    use windows_sys::Win32::UI::WindowsAndMessaging::{CreateIconFromResourceEx, LR_DEFAULTCOLOR};
    // The size the notification area draws at this display's scaling: 16 px at 100%, 20 at
    // 125%, 24 at 150%, 32 at 200%. Drawn at that size from his artwork, not one big picture
    // shrunk down, so the mark stays crisp and reads on a light taskbar as well as a dark one.
    let scale = TRAY_SCALE.load(Ordering::Relaxed).max(100) as f32 / 100.0;
    let size = ((16.0 * scale).round() as i32).clamp(16, 32);
    let (rgba, w, h) = crate::icon::rgba(size as usize);
    let png = crate::icon::png(&rgba, w, h);
    let icon = unsafe { CreateIconFromResourceEx(png.as_ptr(), png.len() as u32, 1, 0x0003_0000, size, size, LR_DEFAULTCOLOR) };
    let mut d: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    d.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    d.hWnd = hwnd;
    d.uID = 1;
    d.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    d.uCallbackMessage = WM_TRAY;
    d.hIcon = icon;
    fill_tip(&mut d);
    d
}

/// The display's scaling as a percentage (100, 125, 150, 200). The notification-area icon is
/// drawn at the size the notification area actually uses for it.
static TRAY_SCALE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(100);
// its own number: it was WM_APP+2, the same as WM_QUIET, so a scaling change never redrew it
const WM_TRAY_SCALE: u32 = windows_sys::Win32::UI::WindowsAndMessaging::WM_APP + 3;

/// Tells the notification area the display's scaling, redrawing the icon when it changes.
pub fn tray_scale(percent: u32) {
    use std::sync::atomic::Ordering;
    use windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW;
    if headless() {
        return;
    }
    let percent = percent.clamp(100, 300);
    if TRAY_SCALE.swap(percent, Ordering::SeqCst) == percent {
        return;
    }
    let hwnd = TRAY_HWND.load(Ordering::SeqCst);
    if hwnd > 1 {
        unsafe {
            PostMessageW(hwnd as _, WM_TRAY_SCALE, 0, 0);
        }
    }
}

static TASKBAR_CREATED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

unsafe extern "system" fn tray_proc(hwnd: windows_sys::Win32::Foundation::HWND, msg: u32, wp: usize, lp: isize) -> isize {
    use std::sync::atomic::Ordering;
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::UI::Shell::{NIM_ADD, NIM_DELETE, Shell_NotifyIconW};
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    unsafe {
        if msg == TASKBAR_CREATED.load(Ordering::Relaxed) && msg != 0 {
            // Explorer restarted: put the icon back
            let d = tray_icon_data(hwnd);
            Shell_NotifyIconW(NIM_ADD, &d);
            return 0;
        }
        match msg {
            WM_TRAY => {
                match (lp & 0xffff) as u32 {
                    WM_LBUTTONUP | WM_LBUTTONDBLCLK => {
                        TRAY_SHOW.store(true, Ordering::SeqCst);
                        tray_wake();
                    }
                    WM_RBUTTONUP | WM_CONTEXTMENU => {
                        let menu = CreatePopupMenu();
                        let open = wide("Open Mero Chat");
                        let quit = wide("Quit");
                        AppendMenuW(menu, MF_STRING, CMD_OPEN, open.as_ptr());
                        AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
                        if let Some(q) = quiet_label() {
                            AppendMenuW(menu, MF_STRING, CMD_UNMUTE, wide(&format!("Unmute notifications ({q})")).as_ptr());
                        }
                        for (i, (label, _)) in QUIET_TIMES.iter().enumerate() {
                            AppendMenuW(menu, MF_STRING, CMD_QUIET + i, wide(label).as_ptr());
                        }
                        AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
                        AppendMenuW(menu, MF_STRING, CMD_QUIT, quit.as_ptr());
                        SetMenuDefaultItem(menu, CMD_OPEN as u32, 0);
                        let mut pt = POINT { x: 0, y: 0 };
                        GetCursorPos(&mut pt);
                        // needed so the menu closes when you click elsewhere
                        SetForegroundWindow(hwnd);
                        let cmd = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN, pt.x, pt.y, 0, hwnd, std::ptr::null());
                        DestroyMenu(menu);
                        match cmd as usize {
                            CMD_OPEN => TRAY_SHOW.store(true, Ordering::SeqCst),
                            CMD_QUIT => TRAY_QUIT.store(true, Ordering::SeqCst),
                            CMD_UNMUTE => set_quiet(0),
                            c if c >= CMD_QUIET && c - CMD_QUIET < QUIET_TIMES.len() => {
                                let secs = QUIET_TIMES[c - CMD_QUIET].1;
                                set_quiet(if secs < 0 { -1 } else { chrono::Local::now().timestamp() + secs });
                            }
                            _ => {}
                        }
                        tray_wake();
                    }
                    _ => {}
                }
                0
            }
            WM_QUIET | WM_TIMER => {
                tray_tip(hwnd);
                0
            }
            WM_TRAY_SCALE => {
                // the display's scaling changed: the same mark, redrawn at the new size
                let d = tray_icon_data(hwnd);
                Shell_NotifyIconW(windows_sys::Win32::UI::Shell::NIM_MODIFY, &d);
                if !d.hIcon.is_null() {
                    DestroyIcon(d.hIcon);
                }
                0
            }
            WM_CLOSE => {
                let d = tray_icon_data(hwnd);
                Shell_NotifyIconW(NIM_DELETE, &d);
                DestroyIcon(d.hIcon);
                DestroyWindow(hwnd);
                0
            }
            WM_DESTROY => {
                TRAY_HWND.store(0, Ordering::SeqCst);
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

fn tray_thread() {
    use std::sync::atomic::Ordering;
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Shell::{NIM_ADD, Shell_NotifyIconW};
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    unsafe {
        let inst = GetModuleHandleW(std::ptr::null());
        let class = wide("mero-chat-tray");
        let mut wc: WNDCLASSW = std::mem::zeroed();
        wc.lpfnWndProc = Some(tray_proc);
        wc.hInstance = inst;
        wc.lpszClassName = class.as_ptr();
        RegisterClassW(&wc);
        let tc = wide("TaskbarCreated");
        TASKBAR_CREATED.store(RegisterWindowMessageW(tc.as_ptr()), Ordering::Relaxed);
        let hwnd = CreateWindowExW(0, class.as_ptr(), std::ptr::null(), 0, 0, 0, 0, 0, std::ptr::null_mut(), std::ptr::null_mut(), inst, std::ptr::null());
        if hwnd.is_null() {
            TRAY_HWND.store(0, Ordering::SeqCst);
            return;
        }
        TRAY_HWND.store(hwnd as usize, Ordering::SeqCst);
        let d = tray_icon_data(hwnd);
        Shell_NotifyIconW(NIM_ADD, &d);
        tray_tip(hwnd);
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quiet_time_shows_until_it_is_over() {
        use chrono::TimeZone;
        let now = chrono::Local.with_ymd_and_hms(2026, 1, 5, 23, 45, 0).unwrap();
        assert_eq!(quiet_text(0, now), None);
        assert_eq!(quiet_text(now.timestamp(), now), None);
        assert_eq!(quiet_text(now.timestamp() + 1800, now).as_deref(), Some("muted until 00:15"));
        assert_eq!(quiet_text(-1, now).as_deref(), Some("muted"));
    }

    #[test]
    fn toast_is_valid_xml() {
        let doc = XmlDocument::new().unwrap();
        doc.LoadXml(&HSTRING::from(toast_xml("A & B <x>", "it's \"fine\"", false))).unwrap();
        assert_eq!(doc.GetElementsByTagName(&HSTRING::from("selection")).unwrap().Length().unwrap(), 5);
        // Send (beside the reply box), Mute and Mark as read
        assert_eq!(doc.GetElementsByTagName(&HSTRING::from("action")).unwrap().Length().unwrap(), 3);
        assert_eq!(doc.GetElementsByTagName(&HSTRING::from("input")).unwrap().Length().unwrap(), 2);
    }

    #[test]
    fn send_arrow_is_drawn() {
        let px = super::send_arrow(32);
        assert_eq!(px.len(), 32 * 32 * 4);
        let alpha = |x: usize, y: usize| px[(y * 32 + x) * 4 + 3];
        // solid in the middle of the arrow, clear outside it and in its notch
        assert_eq!(alpha(14, 16), 255);
        assert_eq!(alpha(30, 4), 0);
        assert_eq!(alpha(5, 16), 0);
    }
}
