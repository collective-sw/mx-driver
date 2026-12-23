//! Background thread that owns the mouse: finds it, tells it which buttons to
//! hand over to us, and turns their presses into actions.

use crate::buttons::{self, Buttons, System};
use crate::config::Config;
use crate::hidpp::{self, Battery, Control, Error, Report, Reporting, Transport};
use hidapi::HidApi;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub enum Cmd {
    Config(Config),
    Shutdown,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Link {
    /// No mouse found yet.
    #[default]
    Searching,
    Connected,
    /// Paired, but not answering (asleep, switched off, or on another computer).
    Asleep,
}

#[derive(Clone, Default)]
pub struct Snapshot {
    pub link: Link,
    pub name: String,
    pub via: &'static str,
    pub battery: Option<Battery>,
    pub controls: Vec<Control>,
    pub has_thumb_wheel: bool,
    /// Control ids of diverted buttons that are held down right now.
    pub pressed: Vec<u16>,
    /// How many times each button the mouse still handles itself has reported in.
    pub seen: HashMap<u16, u32>,
    /// Goes up whenever the diverted thumb wheel turns.
    pub wheel_turns: u32,
    pub problem: Option<String>,
}

pub struct Handle {
    tx: Sender<Cmd>,
    state: Arc<Mutex<Snapshot>>,
    done: Arc<AtomicBool>,
}

impl Handle {
    pub fn spawn(config: Config, notify: Box<dyn Fn() + Send>) -> Self {
        let (tx, rx) = channel();
        let state = Arc::new(Mutex::new(Snapshot::default()));
        let done = Arc::new(AtomicBool::new(false));
        let engine = Engine { rx, state: state.clone(), notify, config };
        let done2 = done.clone();
        std::thread::Builder::new()
            .name("mx-device".into())
            .spawn(move || {
                engine.run();
                done2.store(true, Ordering::SeqCst);
            })
            .expect("spawn device thread");
        Self { tx, state, done }
    }

    pub fn snapshot(&self) -> Snapshot {
        self.state.lock().unwrap().clone()
    }

    pub fn set_config(&self, config: &Config) {
        let _ = self.tx.send(Cmd::Config(config.clone()));
    }

    /// Give every button back to the mouse and stop. Blocks briefly.
    pub fn shutdown(&self) {
        let _ = self.tx.send(Cmd::Shutdown);
        let deadline = Instant::now() + Duration::from_secs(6);
        while !self.done.load(Ordering::SeqCst) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    pub fn shutdown_sender(&self) -> (Sender<Cmd>, Arc<AtomicBool>) {
        (self.tx.clone(), self.done.clone())
    }

    /// Make sure the buttons are handed back however the process ends:
    /// Quit from the menu, a signal, or a plain `exit`.
    pub fn restore_at_exit(&self) {
        let _ = EXIT_HOOK.set(Mutex::new(Some(self.shutdown_sender())));
        unsafe {
            libc::atexit(run_exit_hook);
        }
        let _ = ctrlc::set_handler(|| {
            run_exit_hook();
            std::process::exit(0);
        });
    }
}

static EXIT_HOOK: std::sync::OnceLock<Mutex<Option<(Sender<Cmd>, Arc<AtomicBool>)>>> = std::sync::OnceLock::new();

extern "C" fn run_exit_hook() {
    let Some(slot) = EXIT_HOOK.get() else { return };
    let Some((tx, done)) = slot.lock().ok().and_then(|mut g| g.take()) else { return };
    let _ = tx.send(Cmd::Shutdown);
    let deadline = Instant::now() + Duration::from_secs(6);
    while !done.load(Ordering::SeqCst) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
}

struct Session {
    t: Transport,
    idx: u8,
    reprog: u8,
    thumb: Option<u8>,
    battery_feat: Option<u8>,
    wireless: Option<u8>,
    controls: Vec<Control>,
    /// What we last told the mouse for each control.
    applied: HashMap<u16, Reporting>,
    thumb_diverted: bool,
    online: bool,
    buttons: Buttons,
    last_battery: Instant,
    last_check: Instant,
}

struct Engine {
    rx: Receiver<Cmd>,
    state: Arc<Mutex<Snapshot>>,
    notify: Box<dyn Fn() + Send>,
    config: Config,
}

impl Engine {
    fn publish(&self, f: impl FnOnce(&mut Snapshot)) {
        f(&mut self.state.lock().unwrap());
        (self.notify)();
    }

    fn run(mut self) {
        let mut api = match HidApi::new() {
            Ok(a) => a,
            Err(e) => {
                self.publish(|s| s.problem = Some(format!("Could not start HID access: {e}")));
                return;
            }
        };
        #[cfg(target_os = "macos")]
        api.set_open_exclusive(false);

        let mut session: Option<Session> = None;
        let mut next_scan = Instant::now();
        loop {
            // Commands from the window.
            loop {
                match self.rx.try_recv() {
                    Ok(Cmd::Config(c)) => {
                        self.config = c;
                        if let Some(s) = session.as_mut() {
                            if s.online {
                                let r = s.apply(&self.config, false);
                                self.after_request(s, r);
                            }
                        }
                    }
                    Ok(Cmd::Shutdown) | Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        if let Some(s) = session.as_mut() {
                            s.restore();
                        }
                        return;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                }
            }

            let Some(s) = session.as_mut() else {
                if Instant::now() >= next_scan {
                    next_scan = Instant::now() + Duration::from_secs(2);
                    session = self.connect(&mut api);
                } else {
                    std::thread::sleep(Duration::from_millis(60));
                }
                continue;
            };

            match s.t.next_event(Duration::from_millis(60)) {
                Ok(Some(r)) => self.handle(s, r),
                Ok(None) => {}
                Err(_) => {
                    // The HID endpoint went away (receiver unplugged, Bluetooth dropped).
                    s.release_all();
                    session = None;
                    self.publish(|st| {
                        st.link = Link::Searching;
                        st.pressed.clear();
                    });
                    next_scan = Instant::now() + Duration::from_millis(500);
                    continue;
                }
            }
            self.housekeeping(s);
        }
    }

    fn connect(&mut self, api: &mut HidApi) -> Option<Session> {
        let _ = api.refresh_devices();
        let cands = hidpp::candidates(api);
        let mut paired_but_silent = false;
        let mut open_error: Option<String> = None;
        for c in &cands {
            let mut t = match Transport::open(api, c) {
                Ok(t) => t,
                Err(e) => {
                    open_error = Some(e.to_string());
                    continue;
                }
            };
            if c.is_receiver {
                t.enable_receiver_notifications();
            }
            let indices: Vec<u8> = if c.is_receiver { (1..=6).collect() } else { vec![0xff] };
            for idx in indices {
                let mut alive = false;
                for _ in 0..2 {
                    match t.ping(idx) {
                        Ok(_) => {
                            alive = true;
                            break;
                        }
                        Err(Error::Timeout) => paired_but_silent = true,
                        Err(_) => break,
                    }
                }
                if !alive {
                    continue;
                }
                let Ok(Some(reprog)) = t.feature_index(idx, hidpp::FEAT_REPROG_CONTROLS_V4) else { continue };
                if !matches!(t.device_kind(idx), Ok(3) | Ok(5)) {
                    continue;
                }
                let controls = t.controls(idx, reprog).unwrap_or_default();
                let name = t.device_name(idx).unwrap_or_default();
                let thumb = t.feature_index(idx, hidpp::FEAT_THUMB_WHEEL).ok().flatten();
                let wireless = t.feature_index(idx, hidpp::FEAT_WIRELESS_STATUS).ok().flatten();
                let battery_feat = t.feature_index(idx, hidpp::FEAT_UNIFIED_BATTERY).ok().flatten();
                let battery = t.battery(idx).ok().flatten();
                let mut s = Session {
                    t,
                    idx,
                    reprog,
                    thumb,
                    battery_feat,
                    wireless,
                    controls: controls.clone(),
                    applied: HashMap::new(),
                    thumb_diverted: false,
                    online: true,
                    buttons: Buttons::default(),
                    last_battery: Instant::now(),
                    last_check: Instant::now(),
                };
                let applied = s.apply(&self.config, true);
                let via = if c.is_receiver { "Bolt receiver" } else { "Bluetooth" };
                self.publish(|st| {
                    st.link = Link::Connected;
                    st.name = if name.is_empty() { "Logitech mouse".into() } else { name };
                    st.via = via;
                    st.battery = battery;
                    st.controls = controls;
                    st.has_thumb_wheel = thumb.is_some();
                    st.pressed.clear();
                    st.problem = applied.err().map(|e| format!("Could not program the buttons: {e}"));
                });
                return Some(s);
            }
        }
        self.publish(|st| {
            st.link = if paired_but_silent { Link::Asleep } else { Link::Searching };
            st.problem = if cands.is_empty() { None } else { open_error.clone() };
        });
        None
    }

    fn after_request(&self, s: &mut Session, r: hidpp::Result<()>) {
        match r {
            Ok(()) => self.publish(|st| st.problem = None),
            Err(Error::Timeout) | Err(Error::Hidpp1(_)) => self.went_quiet(s),
            Err(e) => self.publish(|st| st.problem = Some(format!("Could not program the buttons: {e}"))),
        }
    }

    fn went_quiet(&self, s: &mut Session) {
        if s.online {
            s.online = false;
            s.release_all();
            self.publish(|st| {
                st.link = Link::Asleep;
                st.pressed.clear();
            });
        }
    }

    fn came_back(&self, s: &mut Session) {
        s.online = true;
        let r = s.apply(&self.config, true);
        let battery = s.t.battery(s.idx).ok().flatten();
        s.last_battery = Instant::now();
        s.last_check = Instant::now();
        self.publish(|st| {
            st.link = Link::Connected;
            if battery.is_some() {
                st.battery = battery;
            }
        });
        self.after_request(s, r);
    }

    fn housekeeping(&self, s: &mut Session) {
        if !s.online {
            if s.last_check.elapsed() > Duration::from_secs(3) {
                s.last_check = Instant::now();
                if s.t.ping(s.idx).is_ok() {
                    self.came_back(s);
                }
            }
            return;
        }
        if s.last_check.elapsed() > Duration::from_secs(20) {
            s.last_check = Instant::now();
            // Make sure the mouse still remembers what we asked for. It forgets
            // when it is power cycled, and not every reconnect announces itself.
            let asked = |v: &Reporting| v.divert || v.watch;
            let probe = s.applied.iter().filter(|(_, v)| asked(v)).max_by_key(|(_, v)| v.divert).map(|(c, v)| (*c, *v));
            let result = match probe {
                Some((cid, want)) => s
                    .t
                    .get_reporting(s.idx, s.reprog, cid)
                    .map(|now| now.divert == want.divert && now.watch == want.watch),
                None => s.t.ping(s.idx).map(|_| true),
            };
            match result {
                Ok(true) => {}
                Ok(false) => {
                    let r = s.apply(&self.config, true);
                    self.after_request(s, r);
                }
                Err(_) => self.went_quiet(s),
            }
        }
        if s.online && s.last_battery.elapsed() > Duration::from_secs(120) {
            s.last_battery = Instant::now();
            if let Ok(Some(b)) = s.t.battery(s.idx) {
                self.publish(|st| st.battery = Some(b));
            }
        }
    }

    fn handle(&self, s: &mut Session, r: Report) {
        if r[1] != s.idx {
            return;
        }
        // Receiver telling us the mouse linked up or dropped off.
        if s.t.is_receiver && r[0] == 0x10 && r[2] == 0x41 {
            if r[4] & 0x40 == 0 {
                std::thread::sleep(Duration::from_millis(120));
                self.came_back(s);
            } else {
                self.went_quiet(s);
            }
            return;
        }
        if r[3] & 0x0f != 0 {
            return; // a late reply to one of our own requests
        }
        if !s.online {
            self.came_back(s);
        }
        let feat = r[2];
        let event = r[3] >> 4;
        if feat == s.reprog {
            match event {
                0 => {
                    s.buttons.report(buttons::diverted_cids(&r), &self.config, &mut System);
                    let now = s.buttons.pressed().to_vec();
                    self.publish(|st| st.pressed = now);
                }
                1 => {
                    let dx = i16::from_be_bytes([r[4], r[5]]) as i32;
                    let dy = i16::from_be_bytes([r[6], r[7]]) as i32;
                    s.buttons.moved(dx, dy, &self.config, &mut System);
                }
                // A button the mouse still handles itself was used.
                2 => {
                    let cids = buttons::watched_cids(&r);
                    self.publish(|st| {
                        for cid in cids {
                            let n = st.seen.entry(cid).or_default();
                            *n = n.wrapping_add(1);
                        }
                    });
                }
                _ => {}
            }
        } else if Some(feat) == s.thumb && event == 0 {
            let rotation = i16::from_be_bytes([r[4], r[5]]) as i32;
            s.buttons.rolled(rotation, &self.config, &mut System);
            self.publish(|st| st.wheel_turns = st.wheel_turns.wrapping_add(1));
        } else if Some(feat) == s.battery_feat && event == 0 {
            let b = hidpp::decode_unified_battery(&r[4..]);
            self.publish(|st| st.battery = Some(b));
        } else if Some(feat) == s.wireless && event == 0 {
            // The mouse reset its settings (power switch, reconnection).
            let res = s.apply(&self.config, true);
            self.after_request(s, res);
        }
    }
}

impl Drop for Session {
    /// Whatever ends the session (quit, error, panic), never leave the mouse
    /// with buttons that report to nobody.
    fn drop(&mut self) {
        self.restore();
    }
}

impl Session {
    /// Tell the mouse which controls we want. With `force`, resend everything.
    fn apply(&mut self, config: &Config, force: bool) -> hidpp::Result<()> {
        for (cid, want) in buttons::plan(&self.controls, config) {
            if !force && self.applied.get(&cid) == Some(&want) {
                continue;
            }
            let Some(control) = self.controls.iter().find(|c| c.cid == cid).copied() else { continue };
            match self.t.set_reporting(self.idx, self.reprog, &control, want) {
                Ok(()) => {
                    self.applied.insert(cid, want);
                }
                // Watching is only there to light the button up in the window.
                // A mouse that refuses it must not stop the remapping.
                Err(Error::Hidpp2(_)) if !want.divert => {
                    self.applied.insert(cid, Reporting::default());
                }
                Err(e) => return Err(e),
            }
        }
        if let Some(f) = self.thumb {
            let want = config.thumb_wheel.steps().is_some();
            if force || want != self.thumb_diverted {
                self.t.request(self.idx, f, 2, &[want as u8, 0])?;
                self.thumb_diverted = want;
                self.buttons.reset_wheel();
            }
        }
        Ok(())
    }

    /// Hand everything back so the mouse behaves normally without us.
    fn restore(&mut self) {
        self.release_all();
        if !self.online {
            return;
        }
        let asked: Vec<u16> = self.applied.iter().filter(|(_, v)| v.divert || v.watch).map(|(c, _)| *c).collect();
        for cid in asked {
            if let Some(control) = self.controls.iter().find(|c| c.cid == cid).copied() {
                let _ = self.t.set_reporting(self.idx, self.reprog, &control, Reporting::default());
            }
        }
        if let (Some(f), true) = (self.thumb, self.thumb_diverted) {
            let _ = self.t.request(self.idx, f, 2, &[0, 0]);
        }
        self.applied.clear();
        self.thumb_diverted = false;
    }

    fn release_all(&mut self) {
        self.buttons.release_all(&mut System);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::buttons::tests::REMAPPABLE;

    fn find_mouse(api: &HidApi) -> Option<(Transport, u8, u8, Vec<Control>)> {
        for c in hidpp::candidates(api) {
            let Ok(mut t) = Transport::open(api, &c) else { continue };
            let indices: Vec<u8> = if c.is_receiver { (1..=6).collect() } else { vec![0xff] };
            for idx in indices {
                if t.ping(idx).is_err() {
                    continue;
                }
                let Ok(Some(reprog)) = t.feature_index(idx, hidpp::FEAT_REPROG_CONTROLS_V4) else { continue };
                let Ok(controls) = t.controls(idx, reprog) else { continue };
                return Some((t, idx, reprog, controls));
            }
        }
        None
    }

    /// Talks to the real mouse: asks it to hand over each button in turn and
    /// reads back that it agreed. Run with `cargo test -- --ignored`.
    #[test]
    #[ignore = "needs the mouse connected and MX Driver not running"]
    fn the_mouse_itself_accepts_every_remap() {
        #[allow(unused_mut)]
        let mut api = HidApi::new().unwrap();
        #[cfg(target_os = "macos")]
        api.set_open_exclusive(false);
        let (mut t, idx, reprog, controls) = find_mouse(&api).expect("no Logitech mouse answered");
        let control = |cid: u16| {
            controls.iter().find(|c| c.cid == cid).copied().unwrap_or_else(|| panic!("the mouse has no control {cid:#06x}"))
        };

        let remapped = Reporting { divert: true, raw_xy: false, watch: false };
        let gestures = Reporting { divert: true, raw_xy: true, watch: false };
        let watched = Reporting { divert: false, raw_xy: false, watch: true };
        for cid in REMAPPABLE {
            for want in [remapped, gestures, watched, Reporting::default()] {
                t.set_reporting(idx, reprog, &control(cid), want).unwrap();
                assert_eq!(t.get_reporting(idx, reprog, cid).unwrap(), want, "control {cid:#06x}");
            }
        }
        // left and right stay with the mouse, but can be watched
        for cid in [0x0050, 0x0051] {
            for want in [watched, Reporting::default()] {
                t.set_reporting(idx, reprog, &control(cid), want).unwrap();
                assert_eq!(t.get_reporting(idx, reprog, cid).unwrap(), want, "control {cid:#06x}");
            }
            // asking for more than it supports changes nothing
            t.set_reporting(idx, reprog, &control(cid), remapped).unwrap();
            assert_eq!(t.get_reporting(idx, reprog, cid).unwrap(), Reporting::default());
        }

        let wheel = t.feature_index(idx, hidpp::FEAT_THUMB_WHEEL).unwrap().expect("no thumb wheel");
        for diverted in [1u8, 0] {
            t.request(idx, wheel, 2, &[diverted, 0]).unwrap();
            assert_eq!(t.request(idx, wheel, 1, &[]).unwrap()[0], diverted, "thumb wheel reporting");
        }
    }
}
