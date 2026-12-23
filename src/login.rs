//! Start at login, through a LaunchAgent in the user's Library.
//!
//! The mouse forgets its diverted buttons whenever it reconnects, and the
//! actions themselves (keystrokes, Mission Control, opening apps) can only be
//! carried out by software on the Mac. So "always on" means this app running
//! quietly in the background from the moment the user logs in.

use std::path::PathBuf;

const LABEL: &str = "app.mxdriver.MXDriver";

fn plist_path() -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    home.join("Library/LaunchAgents").join(format!("{LABEL}.plist"))
}

/// The executable inside the .app we were launched from. A bare binary from
/// `cargo run` is not something to register for login.
fn bundled_exe() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    let exe = exe.to_str()?.to_string();
    exe.contains(".app/Contents/MacOS/").then_some(exe)
}

pub fn available() -> bool {
    bundled_exe().is_some()
}

pub fn enabled() -> bool {
    plist_path().exists()
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn plist(exe: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>{LABEL}</string>
  <key>ProgramArguments</key>
  <array>
    <string>{}</string>
    <string>--hidden</string>
  </array>
  <key>RunAtLoad</key><true/>
  <key>LimitLoadToSessionType</key><string>Aqua</string>
  <key>ProcessType</key><string>Interactive</string>
  <key>AssociatedBundleIdentifiers</key><string>{LABEL}</string>
</dict>
</plist>
"#,
        escape(exe)
    )
}

pub fn set(on: bool) -> std::io::Result<()> {
    let path = plist_path();
    if !on {
        return match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    let exe = bundled_exe().ok_or_else(|| std::io::Error::other("not running from an app bundle"))?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, plist(&exe))
}

/// Keep the login entry pointing at this copy of the app if it was moved.
pub fn refresh() {
    let Some(exe) = bundled_exe() else { return };
    if !enabled() {
        return;
    }
    let wanted = plist(&exe);
    if std::fs::read_to_string(plist_path()).ok().as_deref() != Some(&wanted) {
        let _ = std::fs::write(plist_path(), wanted);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_login_entry_starts_the_app_hidden() {
        let text = plist("/Applications/Tom & Jerry/MX Driver.app/Contents/MacOS/MX Driver");
        assert!(text.contains("<string>/Applications/Tom &amp; Jerry/MX Driver.app/Contents/MacOS/MX Driver</string>"));
        assert!(text.contains("<string>--hidden</string>"));
        assert!(text.contains("<key>RunAtLoad</key><true/>"));
        assert!(text.contains(&format!("<key>Label</key><string>{LABEL}</string>")));
    }

    #[test]
    fn a_bare_binary_is_not_offered_for_login() {
        // cargo runs the tests from target/, never from inside an app bundle
        assert!(!available());
    }
}
