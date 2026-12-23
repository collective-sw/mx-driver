//! Looking for a newer release on GitHub, and installing it.
//!
//! A check asks GitHub where "the latest release" points and reads the
//! version off the address. Installing downloads that release's disk image,
//! makes sure the app inside was signed by the same developer as the one
//! that is running and was notarized by Apple, then swaps it in and restarts.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const RELEASES: &str = "https://github.com/collective-sw/mx-driver/releases";
const BUNDLE_ID: &str = "app.mxdriver.MXDriver";
const DISK_IMAGE: &str = "MX-Driver.dmg";
/// How often a running app looks again. It can stay open for weeks.
const CHECK_EVERY: Duration = Duration::from_secs(6 * 60 * 60);

/// A release number such as 0.1.2.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct Version(pub [u32; 3]);

impl Version {
    /// Reads "0.1.2" or "v0.1.2".
    pub fn parse(text: &str) -> Option<Self> {
        let mut parts = text.trim().trim_start_matches('v').split('.');
        let mut out = [0u32; 3];
        for slot in &mut out {
            *slot = parts.next()?.parse().ok()?;
        }
        parts.next().is_none().then_some(Self(out))
    }

    /// The version of the app that is running.
    pub fn current() -> Self {
        Self::parse(env!("CARGO_PKG_VERSION")).expect("the version in Cargo.toml is three numbers")
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.0[0], self.0[1], self.0[2])
    }
}

/// The version named at the end of a release page address, e.g.
/// `https://github.com/owner/repo/releases/tag/v0.1.2`.
pub fn version_in_address(address: &str) -> Option<Version> {
    let (_, tag) = address.trim().trim_end_matches('/').rsplit_once("/releases/tag/")?;
    Version::parse(tag)
}

fn disk_image_address(version: Version) -> String {
    format!("{RELEASES}/download/v{version}/{DISK_IMAGE}")
}

/// What macOS must find in the new app's signature: our app, signed with a
/// Developer ID certificate that belongs to the given team.
fn requirement(team: &str) -> String {
    format!(
        "anchor apple generic and identifier \"{BUNDLE_ID}\" \
         and certificate 1[field.1.2.840.113635.100.6.2.6] exists \
         and certificate leaf[field.1.2.840.113635.100.6.1.13] exists \
         and certificate leaf[subject.OU] = \"{team}\""
    )
}

#[derive(Clone, PartialEq, Debug, Default)]
pub enum Status {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available(Version),
    Downloading(Version),
    Installing(Version),
    /// The new version is in place; the app should quit so it can start.
    Restarting(Version),
    /// Could not check or install. Holds a short reason.
    Failed(String),
}

enum Cmd {
    Check { asked: bool },
    Install,
}

#[derive(Default)]
struct Shared {
    status: Status,
    /// Whether the user asked for the last check, so its answer is worth showing.
    asked: bool,
}

#[derive(Clone)]
pub struct Updater {
    shared: Arc<Mutex<Shared>>,
    tx: Sender<Cmd>,
}

impl Updater {
    pub fn spawn(notify: Box<dyn Fn() + Send>) -> Self {
        let (tx, rx) = channel();
        let shared = Arc::new(Mutex::new(Shared::default()));
        let worker = Worker { shared: shared.clone(), rx, notify };
        std::thread::Builder::new().name("mx-update".into()).spawn(move || worker.run()).expect("spawn update thread");
        Self { shared, tx }
    }

    /// (what is going on, whether the user asked)
    pub fn status(&self) -> (Status, bool) {
        let s = self.shared.lock().unwrap();
        (s.status.clone(), s.asked)
    }

    /// Look now, because the user asked.
    pub fn check_now(&self) {
        let _ = self.tx.send(Cmd::Check { asked: true });
    }

    pub fn install(&self) {
        let _ = self.tx.send(Cmd::Install);
    }

    /// Put away a message the user has seen.
    pub fn dismiss(&self) {
        let mut s = self.shared.lock().unwrap();
        if matches!(s.status, Status::UpToDate | Status::Failed(_)) {
            s.status = Status::Idle;
        }
    }
}

struct Worker {
    shared: Arc<Mutex<Shared>>,
    rx: Receiver<Cmd>,
    notify: Box<dyn Fn() + Send>,
}

impl Worker {
    fn set(&self, status: Status) {
        self.shared.lock().unwrap().status = status;
        (self.notify)();
    }

    fn run(self) {
        // Let the app settle before the first look.
        let mut wait = Duration::from_secs(1);
        loop {
            let cmd = match self.rx.recv_timeout(wait) {
                Ok(cmd) => cmd,
                Err(RecvTimeoutError::Timeout) => Cmd::Check { asked: false },
                Err(RecvTimeoutError::Disconnected) => return,
            };
            wait = CHECK_EVERY;
            match cmd {
                Cmd::Check { asked } => self.check(asked),
                Cmd::Install => self.install(),
            }
        }
    }

    fn check(&self, asked: bool) {
        let before = {
            let mut s = self.shared.lock().unwrap();
            if matches!(s.status, Status::Downloading(_) | Status::Installing(_) | Status::Restarting(_)) {
                return;
            }
            s.asked = asked;
            s.status.clone()
        };
        if asked {
            self.set(Status::Checking);
        }
        let status = match latest_release() {
            Ok(Some(v)) if v > Version::current() => Status::Available(v),
            Ok(_) => Status::UpToDate,
            Err(why) => Status::Failed(why),
        };
        // A check nobody asked for only speaks up when there is an update.
        match (&status, asked) {
            (Status::Available(_), _) | (_, true) => self.set(status),
            // keep showing an update that was found earlier, e.g. while offline now
            _ if matches!(before, Status::Available(_)) => {}
            _ => self.set(Status::Idle),
        }
    }

    fn install(&self) {
        let version = match self.shared.lock().unwrap().status {
            Status::Available(v) => v,
            _ => return,
        };
        self.shared.lock().unwrap().asked = true;
        self.set(Status::Downloading(version));
        let result = running_bundle().and_then(|bundle| {
            let team = team_of(&bundle)?;
            install_release(&bundle, &team, version, Version::current(), |status| self.set(status))?;
            restart_from(&bundle)
        });
        match result {
            Ok(()) => self.set(Status::Restarting(version)),
            Err(why) => self.set(Status::Failed(why)),
        }
    }
}

fn run(cmd: &mut Command) -> Result<String, String> {
    let name = cmd.get_program().to_string_lossy().to_string();
    let out = cmd.output().map_err(|e| format!("could not run {name}: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).to_string())
    } else {
        let said = String::from_utf8_lossy(&out.stderr);
        Err(said.lines().last().unwrap_or("it failed").trim().to_string())
    }
}

/// The newest release on GitHub, or `None` when there are no releases yet.
pub fn latest_release() -> Result<Option<Version>, String> {
    // GitHub answers ".../releases/latest" by sending the browser on to the
    // page of the newest release. curl follows and tells us where it ended up.
    let mut cmd = Command::new("/usr/bin/curl");
    cmd.args(["-fsSL", "--max-time", "20", "-o", "/dev/null", "-w", "%{url_effective}"]);
    cmd.arg(format!("{RELEASES}/latest"));
    let address = run(&mut cmd).map_err(|_| "Could not reach GitHub".to_string())?;
    Ok(version_in_address(&address))
}

/// The .app this program is running from, if it is somewhere we can replace.
fn running_bundle() -> Result<PathBuf, String> {
    let manual = || "This copy can't update itself".to_string();
    let exe = std::env::current_exe().map_err(|_| manual())?;
    let bundle = exe.ancestors().nth(3).ok_or_else(manual)?;
    let in_bundle = exe.strip_prefix(bundle).is_ok_and(|rest| rest.starts_with("Contents/MacOS"));
    let is_app = bundle.extension().is_some_and(|e| e == "app");
    // An app opened straight from a download runs from a read only copy.
    let translocated = bundle.to_string_lossy().contains("/AppTranslocation/");
    if !in_bundle || !is_app || translocated {
        return Err(manual());
    }
    Ok(bundle.to_path_buf())
}

/// The developer team that signed an app, read from its signature.
pub fn team_of(bundle: &Path) -> Result<String, String> {
    let out = Command::new("/usr/bin/codesign")
        .args(["--display", "--verbose=2"])
        .arg(bundle)
        .output()
        .map_err(|e| format!("could not run codesign: {e}"))?;
    let text = String::from_utf8_lossy(&out.stderr);
    text.lines()
        .find_map(|l| l.strip_prefix("TeamIdentifier="))
        .map(str::trim)
        .filter(|team| team.len() == 10 && team.chars().all(|c| c.is_ascii_alphanumeric()))
        .map(str::to_string)
        .ok_or_else(|| "This copy can't update itself".to_string())
}

/// Download a release, check it, and put it where `bundle` is.
/// The app that was there is moved aside as `.<name>.old.app` next to it.
pub fn install_release(
    bundle: &Path,
    team: &str,
    version: Version,
    current: Version,
    progress: impl Fn(Status),
) -> Result<(), String> {
    let parent = bundle.parent().ok_or("This copy can't update itself")?;
    let name = bundle.file_name().ok_or("This copy can't update itself")?.to_string_lossy().to_string();
    let work = std::env::temp_dir().join(format!("mx-driver-update-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).map_err(|e| e.to_string())?;
    let image = work.join(DISK_IMAGE);
    let mount = work.join("mount");

    let mut download = Command::new("/usr/bin/curl");
    download.args(["-fsSL", "--max-time", "600", "-o"]).arg(&image).arg(disk_image_address(version));
    run(&mut download).map_err(|_| "Could not download the update".to_string())?;

    progress(Status::Installing(version));
    let mut attach = Command::new("/usr/bin/hdiutil");
    attach.args(["attach", "-nobrowse", "-readonly", "-noautoopen", "-mountpoint"]).arg(&mount).arg(&image);
    run(&mut attach).map_err(|_| "Could not open the update".to_string())?;

    let staged = parent.join(format!(".{name}.new.app"));
    let old = parent.join(format!(".{name}.old.app"));
    let checked = (|| {
        let fresh = mount.join("MX Driver.app");
        verify(&fresh, team, current)?;
        let _ = std::fs::remove_dir_all(&staged);
        let mut copy = Command::new("/usr/bin/ditto");
        copy.arg(&fresh).arg(&staged);
        run(&mut copy).map_err(|_| "No permission to replace the app".to_string())
    })();
    let _ = Command::new("/usr/bin/hdiutil").args(["detach", "-quiet"]).arg(&mount).output();
    let _ = std::fs::remove_dir_all(&work);
    if let Err(why) = checked {
        let _ = std::fs::remove_dir_all(&staged);
        return Err(why);
    }

    // The copy on disk is checked once more: it is what will be run.
    if let Err(why) = verify(&staged, team, current) {
        let _ = std::fs::remove_dir_all(&staged);
        return Err(why);
    }
    let _ = std::fs::remove_dir_all(&old);
    std::fs::rename(bundle, &old).map_err(|_| "Could not replace the app".to_string())?;
    if std::fs::rename(&staged, bundle).is_err() {
        let _ = std::fs::rename(&old, bundle);
        let _ = std::fs::remove_dir_all(&staged);
        return Err("Could not replace the app".to_string());
    }
    Ok(())
}

/// The app must be ours, signed by the same team, notarized, and newer.
fn verify(app: &Path, team: &str, current: Version) -> Result<(), String> {
    let not_ours = |_| "The update did not pass its checks".to_string();
    let mut signature = Command::new("/usr/bin/codesign");
    signature.args(["--verify", "--deep", "--strict"]).arg(format!("-R={}", requirement(team))).arg(app);
    run(&mut signature).map_err(not_ours)?;
    let mut gatekeeper = Command::new("/usr/sbin/spctl");
    gatekeeper.args(["--assess", "--type", "execute"]).arg(app);
    run(&mut gatekeeper).map_err(not_ours)?;
    let mut plist = Command::new("/usr/libexec/PlistBuddy");
    plist.args(["-c", "Print :CFBundleShortVersionString"]).arg(app.join("Contents/Info.plist"));
    let inside = Version::parse(&run(&mut plist).map_err(not_ours)?).ok_or_else(|| not_ours(String::new()))?;
    if inside <= current {
        return Err("The update is not newer than this version".to_string());
    }
    Ok(())
}

/// Start the app at `bundle` once this process has gone, and clear away the
/// one that was moved aside.
fn restart_from(bundle: &Path) -> Result<(), String> {
    let parent = bundle.parent().ok_or("Could not restart")?;
    let name = bundle.file_name().ok_or("Could not restart")?.to_string_lossy().to_string();
    let old = parent.join(format!(".{name}.old.app"));
    let script = r#"while kill -0 "$1" 2>/dev/null; do sleep 0.2; done; rm -rf "$2"; open "$3""#;
    Command::new("/bin/sh")
        .args(["-c", script, "sh"])
        .arg(std::process::id().to_string())
        .arg(&old)
        .arg(bundle)
        .spawn()
        .map(|_| ())
        .map_err(|_| "Could not restart".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_read_and_compared_by_number() {
        assert_eq!(Version::parse("0.1.2"), Some(Version([0, 1, 2])));
        assert_eq!(Version::parse("v1.20.3\n"), Some(Version([1, 20, 3])));
        assert_eq!(Version::parse("1.2"), None);
        assert_eq!(Version::parse("1.2.3.4"), None);
        assert_eq!(Version::parse("1.2.x"), None);
        assert_eq!(Version::parse(""), None);
        assert!(Version([0, 10, 0]) > Version([0, 9, 9]), "ten comes after nine");
        assert!(Version([1, 0, 0]) > Version([0, 99, 99]));
        assert!(Version([0, 1, 1]) > Version([0, 1, 0]));
        assert_eq!(Version([0, 1, 2]).to_string(), "0.1.2");
    }

    #[test]
    fn the_running_version_is_readable() {
        assert_eq!(Version::current().to_string(), env!("CARGO_PKG_VERSION"));
    }

    #[test]
    fn the_version_is_read_off_the_release_address() {
        let page = "https://github.com/collective-sw/mx-driver/releases/tag/v0.1.2";
        assert_eq!(version_in_address(page), Some(Version([0, 1, 2])));
        assert_eq!(version_in_address(&format!("{page}/\n")), Some(Version([0, 1, 2])));
        // a repository with no releases sends the browser to the plain list
        assert_eq!(version_in_address("https://github.com/collective-sw/mx-driver/releases"), None);
        assert_eq!(version_in_address("https://github.com/collective-sw/mx-driver/releases/tag/nightly"), None);
    }

    #[test]
    fn the_download_is_the_disk_image_of_that_release() {
        assert_eq!(
            disk_image_address(Version([0, 1, 2])),
            "https://github.com/collective-sw/mx-driver/releases/download/v0.1.2/MX-Driver.dmg"
        );
    }

    #[test]
    fn only_our_app_from_the_same_team_is_accepted() {
        let rule = requirement("ABCDE12345");
        assert!(rule.contains("identifier \"app.mxdriver.MXDriver\""));
        assert!(rule.contains("certificate leaf[subject.OU] = \"ABCDE12345\""));
        assert!(rule.starts_with("anchor apple generic"));
    }

    /// Downloads the newest release from GitHub and installs it over a copy
    /// of the locally built app, pretending that copy is an older version.
    /// Needs `./scripts/bundle.sh` to have been run with a real certificate.
    #[test]
    #[ignore = "needs the network, a published release and a signed dist/MX Driver.app"]
    fn the_newest_release_installs_over_an_older_copy() {
        let built = Path::new(env!("CARGO_MANIFEST_DIR")).join("dist/MX Driver.app");
        let team = team_of(&built).expect("dist/MX Driver.app is signed with a certificate");
        let latest = latest_release().expect("GitHub answers").expect("there is a release");

        let dir = std::env::temp_dir().join(format!("mx-driver-update-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let copy = dir.join("MX Driver.app");
        run(Command::new("/usr/bin/ditto").arg(&built).arg(&copy)).unwrap();

        // something that is not newer is refused, and nothing is touched
        let refused = install_release(&copy, &team, latest, latest, |_| {});
        assert_eq!(refused, Err("The update is not newer than this version".to_string()));
        assert!(copy.join("Contents/MacOS/MX Driver").exists());
        assert!(!dir.join(".MX Driver.app.old.app").exists());

        // an app from another team is refused
        let stranger = install_release(&copy, "ZZZZZ99999", latest, Version([0, 0, 1]), |_| {});
        assert_eq!(stranger, Err("The update did not pass its checks".to_string()));

        // the real thing goes in, and the old copy is kept aside until restart
        install_release(&copy, &team, latest, Version([0, 0, 1]), |_| {}).unwrap();
        let mut plist = Command::new("/usr/libexec/PlistBuddy");
        plist.args(["-c", "Print :CFBundleShortVersionString"]).arg(copy.join("Contents/Info.plist"));
        assert_eq!(Version::parse(&run(&mut plist).unwrap()), Some(latest));
        run(Command::new("/usr/bin/xcrun").args(["stapler", "validate"]).arg(&copy)).expect("the release is notarized");
        assert!(dir.join(".MX Driver.app.old.app").exists());
        assert!(!dir.join(".MX Driver.app.new.app").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
