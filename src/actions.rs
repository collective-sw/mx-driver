//! What a button can be mapped to, and how each mapping is carried out on macOS.

use serde::{Deserialize, Serialize};
use std::ffi::c_void;
use std::sync::OnceLock;

pub const MOD_CMD: u8 = 1;
pub const MOD_SHIFT: u8 = 2;
pub const MOD_ALT: u8 = 4;
pub const MOD_CTRL: u8 = 8;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum DockAction {
    MissionControl,
    AppExpose,
    ShowDesktop,
    Launchpad,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Action {
    /// Leave the button to the mouse's own firmware.
    #[default]
    Default,
    Disabled,
    Key {
        code: u16,
        mods: u8,
    },
    Mouse {
        button: u8,
    },
    Media {
        key: u8,
    },
    Dock {
        what: DockAction,
    },
    OpenApp {
        path: String,
    },
    /// Hold the button and move the mouse; a plain click runs `tap`.
    Gestures {
        tap: Box<Action>,
        up: Box<Action>,
        down: Box<Action>,
        left: Box<Action>,
        right: Box<Action>,
    },
}

pub struct Preset {
    pub name: &'static str,
    pub group: &'static str,
    pub action: Action,
}

const fn key(code: u16, mods: u8) -> Action {
    Action::Key { code, mods }
}

pub fn default_gestures() -> Action {
    Action::Gestures {
        tap: Box::new(Action::Dock { what: DockAction::MissionControl }),
        up: Box::new(Action::Dock { what: DockAction::MissionControl }),
        down: Box::new(Action::Dock { what: DockAction::AppExpose }),
        left: Box::new(key(124, MOD_CTRL)),
        right: Box::new(key(123, MOD_CTRL)),
    }
}

pub fn presets() -> &'static [Preset] {
    static P: OnceLock<Vec<Preset>> = OnceLock::new();
    P.get_or_init(|| {
        let p = |name, group, action| Preset { name, group, action };
        vec![
            p("Mission Control", "Windows and desktops", Action::Dock { what: DockAction::MissionControl }),
            p("App windows", "Windows and desktops", Action::Dock { what: DockAction::AppExpose }),
            p("Show desktop", "Windows and desktops", Action::Dock { what: DockAction::ShowDesktop }),
            if std::path::Path::new("/System/Applications/Apps.app").exists() {
                p("All apps", "Windows and desktops", Action::OpenApp { path: "/System/Applications/Apps.app".into() })
            } else {
                p("Launchpad", "Windows and desktops", Action::Dock { what: DockAction::Launchpad })
            },
            p("Desktop to the left", "Windows and desktops", key(123, MOD_CTRL)),
            p("Desktop to the right", "Windows and desktops", key(124, MOD_CTRL)),
            p("Switch app", "Windows and desktops", key(48, MOD_CMD)),
            p("Close window", "Windows and desktops", key(13, MOD_CMD)),
            p("Spotlight", "Windows and desktops", key(49, MOD_CMD)),
            p("Lock screen", "Windows and desktops", key(12, MOD_CMD | MOD_CTRL)),
            p("Back", "Browsing", key(33, MOD_CMD)),
            p("Forward", "Browsing", key(30, MOD_CMD)),
            p("New tab", "Browsing", key(17, MOD_CMD)),
            p("Reopen closed tab", "Browsing", key(17, MOD_CMD | MOD_SHIFT)),
            p("Next tab", "Browsing", key(48, MOD_CTRL)),
            p("Previous tab", "Browsing", key(48, MOD_CTRL | MOD_SHIFT)),
            p("Reload", "Browsing", key(15, MOD_CMD)),
            p("Zoom in", "Browsing", key(24, MOD_CMD)),
            p("Zoom out", "Browsing", key(27, MOD_CMD)),
            p("Copy", "Editing", key(8, MOD_CMD)),
            p("Paste", "Editing", key(9, MOD_CMD)),
            p("Cut", "Editing", key(7, MOD_CMD)),
            p("Undo", "Editing", key(6, MOD_CMD)),
            p("Redo", "Editing", key(6, MOD_CMD | MOD_SHIFT)),
            p("Select all", "Editing", key(0, MOD_CMD)),
            p("Save", "Editing", key(1, MOD_CMD)),
            p("Screenshot a region", "Editing", key(21, MOD_CMD | MOD_SHIFT)),
            p("Screenshot tools", "Editing", key(23, MOD_CMD | MOD_SHIFT)),
            p("Play or pause", "Media", Action::Media { key: 16 }),
            p("Next track", "Media", Action::Media { key: 17 }),
            p("Previous track", "Media", Action::Media { key: 18 }),
            p("Volume up", "Media", Action::Media { key: 0 }),
            p("Volume down", "Media", Action::Media { key: 1 }),
            p("Mute", "Media", Action::Media { key: 7 }),
            p("Middle click", "Mouse", Action::Mouse { button: 2 }),
            p("Left click", "Mouse", Action::Mouse { button: 0 }),
            p("Right click", "Mouse", Action::Mouse { button: 1 }),
            p("Mouse button 4", "Mouse", Action::Mouse { button: 3 }),
            p("Mouse button 5", "Mouse", Action::Mouse { button: 4 }),
        ]
    })
}

/// Names for mac virtual key codes, used to print shortcuts.
const KEY_NAMES: &[(u16, &str)] = &[
    (0, "A"), (1, "S"), (2, "D"), (3, "F"), (4, "H"), (5, "G"), (6, "Z"), (7, "X"), (8, "C"), (9, "V"),
    (11, "B"), (12, "Q"), (13, "W"), (14, "E"), (15, "R"), (16, "Y"), (17, "T"), (18, "1"), (19, "2"),
    (20, "3"), (21, "4"), (22, "6"), (23, "5"), (24, "="), (25, "9"), (26, "7"), (27, "-"), (28, "8"),
    (29, "0"), (30, "]"), (31, "O"), (32, "U"), (33, "["), (34, "I"), (35, "P"), (36, "Return"), (37, "L"),
    (38, "J"), (39, "'"), (40, "K"), (41, ";"), (42, "\\"), (43, ","), (44, "/"), (45, "N"), (46, "M"),
    (47, "."), (48, "Tab"), (49, "Space"), (50, "`"), (51, "Delete"), (53, "Esc"), (96, "F5"), (97, "F6"),
    (98, "F7"), (99, "F3"), (100, "F8"), (101, "F9"), (103, "F11"), (109, "F10"), (111, "F12"),
    (115, "Home"), (116, "Page Up"), (117, "Forward Delete"), (118, "F4"), (119, "End"), (120, "F2"),
    (121, "Page Down"), (122, "F1"), (123, "Left"), (124, "Right"), (125, "Down"), (126, "Up"),
];

pub fn key_name(code: u16) -> String {
    KEY_NAMES
        .iter()
        .find(|(c, _)| *c == code)
        .map(|(_, n)| n.to_string())
        .unwrap_or_else(|| format!("Key {code}"))
}

pub fn shortcut_text(code: u16, mods: u8) -> String {
    let mut s = String::new();
    if mods & MOD_CTRL != 0 {
        s.push('⌃');
    }
    if mods & MOD_ALT != 0 {
        s.push('⌥');
    }
    if mods & MOD_SHIFT != 0 {
        s.push('⇧');
    }
    if mods & MOD_CMD != 0 {
        s.push('⌘');
    }
    if !s.is_empty() {
        s.push(' ');
    }
    s + &key_name(code)
}

pub fn app_name(path: &str) -> String {
    std::path::Path::new(path)
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| path.to_string())
}

impl Action {
    /// Short human name. `Default` is described by the caller, who knows
    /// what the button does natively.
    pub fn label(&self) -> String {
        if let Some(p) = presets().iter().find(|p| &p.action == self) {
            return p.name.to_string();
        }
        match self {
            Action::Default => "Built in".into(),
            Action::Disabled => "Does nothing".into(),
            Action::Key { code, mods } => shortcut_text(*code, *mods),
            Action::Mouse { button } => format!("Mouse button {}", button + 1),
            Action::Media { key } => format!("Media key {key}"),
            Action::Dock { .. } => "Dock action".into(),
            Action::OpenApp { path } => format!("Open {}", app_name(path)),
            Action::Gestures { .. } => "Gestures".into(),
        }
    }

    pub fn is_gestures(&self) -> bool {
        matches!(self, Action::Gestures { .. })
    }
}

// ------------------------------------------------------------------ macOS

#[repr(C)]
#[derive(Clone, Copy)]
struct CGPoint {
    x: f64,
    y: f64,
}

unsafe impl objc2::Encode for CGPoint {
    const ENCODING: objc2::Encoding =
        objc2::Encoding::Struct("CGPoint", &[objc2::Encoding::Double, objc2::Encoding::Double]);
}

#[repr(C)]
struct CGEventOpaque {
    _private: [u8; 0],
}

unsafe impl objc2::RefEncode for CGEventOpaque {
    const ENCODING_REF: objc2::Encoding =
        objc2::Encoding::Pointer(&objc2::Encoding::Struct("__CGEvent", &[]));
}

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn CGEventSourceCreate(state: i32) -> *mut c_void;
    fn CGEventCreateKeyboardEvent(src: *mut c_void, keycode: u16, down: bool) -> *mut c_void;
    fn CGEventSetFlags(ev: *mut c_void, flags: u64);
    fn CGEventPost(tap: u32, ev: *mut c_void);
    fn CGEventCreate(src: *mut c_void) -> *mut c_void;
    fn CGEventGetLocation(ev: *mut c_void) -> CGPoint;
    fn CGEventCreateMouseEvent(src: *mut c_void, kind: u32, pos: CGPoint, button: u32) -> *mut c_void;
    fn CGEventSetIntegerValueField(ev: *mut c_void, field: u32, value: i64);
    fn CGPreflightPostEventAccess() -> bool;
    fn AXIsProcessTrusted() -> bool;
    fn CGRequestPostEventAccess() -> bool;
    fn CFRelease(p: *const c_void);
    fn CFStringCreateWithCString(alloc: *const c_void, s: *const std::ffi::c_char, enc: u32) -> *const c_void;
}

/// Whether macOS lets this app send keystrokes and clicks (Accessibility).
pub fn can_post_events() -> bool {
    // The CoreGraphics preflight answers from a cache made when the app
    // started, so a grant given while we run goes unnoticed. The other two
    // ask the system each time.
    unsafe { CGPreflightPostEventAccess() || AXIsProcessTrusted() || IOHIDCheckAccess(0) == 0 }
}

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    /// 0 asks about posting events; the answer is 0 when access is granted.
    fn IOHIDCheckAccess(request: u32) -> u32;
}

/// Ask macOS for permission; shows the system prompt the first time.
pub fn request_post_access() {
    unsafe {
        CGRequestPostEventAccess();
    }
    let _ = std::process::Command::new("open")
        .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility")
        .spawn()
        .and_then(|mut c| c.wait());
}

fn post_key(code: u16, mods: u8, down: bool) {
    let mut flags: u64 = 0;
    if mods & MOD_SHIFT != 0 {
        flags |= 0x0002_0000;
    }
    if mods & MOD_CTRL != 0 {
        flags |= 0x0004_0000;
    }
    if mods & MOD_ALT != 0 {
        flags |= 0x0008_0000;
    }
    if mods & MOD_CMD != 0 {
        flags |= 0x0010_0000;
    }
    // Real arrow keys carry the Fn and numeric pad flags; system shortcuts
    // such as switching desktops only match when they are present.
    if (123..=126).contains(&code) {
        flags |= 0x0080_0000 | 0x0020_0000;
    }
    unsafe {
        let src = CGEventSourceCreate(1);
        let ev = CGEventCreateKeyboardEvent(src, code, down);
        if !ev.is_null() {
            CGEventSetFlags(ev, flags);
            CGEventPost(0, ev);
            CFRelease(ev);
        }
        if !src.is_null() {
            CFRelease(src);
        }
    }
}

fn post_mouse(button: u8, down: bool) {
    let kind = match (button, down) {
        (0, true) => 1,
        (0, false) => 2,
        (1, true) => 3,
        (1, false) => 4,
        (_, true) => 25,
        (_, false) => 26,
    };
    unsafe {
        let probe = CGEventCreate(std::ptr::null_mut());
        let pos = if probe.is_null() { CGPoint { x: 0.0, y: 0.0 } } else { CGEventGetLocation(probe) };
        if !probe.is_null() {
            CFRelease(probe);
        }
        let src = CGEventSourceCreate(1);
        let ev = CGEventCreateMouseEvent(src, kind, pos, button as u32);
        if !ev.is_null() {
            CGEventSetIntegerValueField(ev, 1, 1); // click count
            CGEventPost(0, ev);
            CFRelease(ev);
        }
        if !src.is_null() {
            CFRelease(src);
        }
    }
}

/// Put the window away and leave the Dock, so only the menu bar icon is left.
pub fn tuck_app() {
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    unsafe {
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        // NSApplicationActivationPolicyAccessory. Leaving the Dock first:
        // changing the policy afterwards would bring the window back.
        let _: bool = msg_send![app, setActivationPolicy: 1isize];
        let _: () = msg_send![app, hide: std::ptr::null::<AnyObject>()];
    }
}

/// Bring the window back to the front, with the app in the Dock while it is open.
pub fn show_app() {
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    unsafe {
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        // NSApplicationActivationPolicyRegular
        let _: bool = msg_send![app, setActivationPolicy: 0isize];
        let _: () = msg_send![app, unhide: std::ptr::null::<AnyObject>()];
        let _: () = msg_send![app, activateIgnoringOtherApps: true];
        // The older call above is ignored by recent versions of macOS in some
        // cases. NSApplicationActivateAllWindows | ...IgnoringOtherApps
        let me: *mut AnyObject = msg_send![class!(NSRunningApplication), currentApplication];
        let _: bool = msg_send![me, activateWithOptions: 3usize];
    }
}

/// Whether the app is hidden right now (as after ⌘H).
pub fn app_hidden() -> bool {
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    unsafe {
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        msg_send![app, isHidden]
    }
}

/// Make the main window see-through or solid. A window that is about to
/// be put away at startup is kept see-through so it never flashes up.
pub fn set_window_opacity(opacity: f64) {
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    unsafe {
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        let windows: *mut AnyObject = msg_send![app, windows];
        let count: usize = msg_send![windows, count];
        for i in 0..count {
            let window: *mut AnyObject = msg_send![windows, objectAtIndex: i];
            let ours: bool = msg_send![window, canBecomeMainWindow];
            if ours {
                let _: () = msg_send![window, setAlphaValue: opacity];
            }
        }
    }
}

/// Quit the way ⌘Q does, which hands every button back to the mouse first.
pub fn quit_app() {
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    unsafe {
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        let _: () = msg_send![app, terminate: std::ptr::null::<AnyObject>()];
    }
}

/// Opt out of App Nap, so button presses are handled promptly while hidden.
pub fn stay_responsive_in_background() {
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    unsafe {
        let info: *mut AnyObject = msg_send![class!(NSProcessInfo), processInfo];
        let reason: *mut AnyObject = msg_send![class!(NSString), stringWithUTF8String: c"Handling mouse buttons".as_ptr()];
        // NSActivityUserInitiatedAllowingIdleSystemSleep
        let token: *mut AnyObject = msg_send![info, beginActivityWithOptions: 0x00EF_FFFFu64, reason: reason];
        let _: *mut AnyObject = msg_send![token, retain];
    }
}

/// Build (but do not send) one of each kind of event. Run in a debug build
/// this also checks the Objective-C message signatures.
pub fn selftest() {
    unsafe {
        let ev = CGEventCreateKeyboardEvent(std::ptr::null_mut(), 0, true);
        assert!(!ev.is_null());
        CFRelease(ev);
        assert!(!libc::dlsym(libc::RTLD_DEFAULT, c"CoreDockSendNotification".as_ptr()).is_null());
    }
    assert!(!media_event(16, true).is_null());
    stay_responsive_in_background();
    println!("actions ok, may post events: {}", can_post_events());
}

fn media_event(key: u8, down: bool) -> *mut CGEventOpaque {
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    unsafe {
        let state: isize = if down { 0xa } else { 0xb };
        let flags: usize = (state as usize) << 8;
        let data1: isize = ((key as isize) << 16) | (state << 8);
        let ev: *mut AnyObject = msg_send![
            class!(NSEvent),
            otherEventWithType: 14usize,
            location: CGPoint { x: 0.0, y: 0.0 },
            modifierFlags: flags,
            timestamp: 0.0f64,
            windowNumber: 0isize,
            context: std::ptr::null::<AnyObject>(),
            subtype: 8i16,
            data1: data1,
            data2: -1isize,
        ];
        if ev.is_null() {
            return std::ptr::null_mut();
        }
        msg_send![ev, CGEvent]
    }
}

fn post_media(key: u8, down: bool) {
    objc2::rc::autoreleasepool(|_| unsafe {
        let cg = media_event(key, down);
        if !cg.is_null() {
            CGEventPost(0, cg.cast());
        }
    });
}

fn dock(what: DockAction) {
    let name: &std::ffi::CStr = match what {
        DockAction::MissionControl => c"com.apple.expose.awake",
        DockAction::AppExpose => c"com.apple.expose.front.awake",
        DockAction::ShowDesktop => c"com.apple.showdesktop.awake",
        DockAction::Launchpad => c"com.apple.launchpad.toggle",
    };
    unsafe {
        let sym = libc::dlsym(libc::RTLD_DEFAULT, c"CoreDockSendNotification".as_ptr());
        if !sym.is_null() {
            let send: unsafe extern "C" fn(*const c_void, i32) = std::mem::transmute(sym);
            let s = CFStringCreateWithCString(std::ptr::null(), name.as_ptr(), 0x0800_0100);
            if !s.is_null() {
                send(s, 0);
                CFRelease(s);
                return;
            }
        }
    }
    // Fall back to the stock keyboard shortcuts.
    let (code, mods) = match what {
        DockAction::MissionControl => (126, MOD_CTRL),
        DockAction::AppExpose => (125, MOD_CTRL),
        DockAction::ShowDesktop => (103, 0),
        DockAction::Launchpad => (118, 0),
    };
    post_key(code, mods, true);
    post_key(code, mods, false);
}

fn open_app(path: &str) {
    let path = path.to_string();
    std::thread::spawn(move || {
        let _ = std::process::Command::new("open").arg(&path).status();
    });
}

/// The button went down.
pub fn press(a: &Action) {
    match a {
        Action::Key { code, mods } => post_key(*code, *mods, true),
        Action::Mouse { button } => post_mouse(*button, true),
        Action::Media { key } => post_media(*key, true),
        Action::Dock { what } => dock(*what),
        Action::OpenApp { path } => open_app(path),
        Action::Default | Action::Disabled | Action::Gestures { .. } => {}
    }
}

/// The button came back up.
pub fn release(a: &Action) {
    match a {
        Action::Key { code, mods } => post_key(*code, *mods, false),
        Action::Mouse { button } => post_mouse(*button, false),
        Action::Media { key } => post_media(*key, false),
        _ => {}
    }
}

pub fn tap(a: &Action) {
    press(a);
    release(a);
}
