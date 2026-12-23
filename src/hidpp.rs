//! Minimal HID++ 2.0 transport and the handful of features this app needs.
//!
//! Works through a Logi Bolt / Unifying receiver (device index 1..=6) or with
//! the mouse connected directly over Bluetooth LE (device index 0xFF).

use hidapi::{HidApi, HidDevice};
use std::collections::VecDeque;
use std::ffi::CString;
use std::time::{Duration, Instant};

pub const LOGI_VID: u16 = 0x046d;
/// Software id placed in the low nibble of the function byte. Notifications
/// from the device always carry 0, so any non-zero value lets us tell our
/// replies apart from events.
const SW_ID: u8 = 0x0b;

pub const FEAT_ROOT: u16 = 0x0000;
pub const FEAT_FEATURE_SET: u16 = 0x0001;
pub const FEAT_DEVICE_NAME: u16 = 0x0005;
pub const FEAT_BATTERY_STATUS: u16 = 0x1000;
pub const FEAT_UNIFIED_BATTERY: u16 = 0x1004;
pub const FEAT_REPROG_CONTROLS_V4: u16 = 0x1b04;
pub const FEAT_WIRELESS_STATUS: u16 = 0x1d4b;
pub const FEAT_THUMB_WHEEL: u16 = 0x2150;

#[derive(Debug, Clone)]
pub enum Error {
    Io(String),
    Timeout,
    /// HID++ 1.0 style error (usually from the receiver: device unreachable).
    Hidpp1(u8),
    /// HID++ 2.0 feature error.
    Hidpp2(u8),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Io(e) => write!(f, "HID I/O error: {e}"),
            Error::Timeout => write!(f, "device did not answer"),
            Error::Hidpp1(c) => write!(f, "receiver error 0x{c:02x}"),
            Error::Hidpp2(c) => write!(f, "device error 0x{c:02x}"),
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// A raw HID++ report, always normalised to 20 bytes (short reports are padded).
pub type Report = [u8; 20];

#[derive(Debug, Clone)]
pub struct Candidate {
    pub path: CString,
    pub product: String,
    pub pid: u16,
    pub is_receiver: bool,
}

/// Every Logitech HID++ endpoint currently attached.
pub fn candidates(api: &HidApi) -> Vec<Candidate> {
    let mut out: Vec<Candidate> = Vec::new();
    for d in api.device_list() {
        if d.vendor_id() != LOGI_VID {
            continue;
        }
        let page = d.usage_page();
        if page != 0xff00 && page != 0xff43 {
            continue;
        }
        if out.iter().any(|c| c.path.as_c_str() == d.path()) {
            continue;
        }
        let pid = d.product_id();
        out.push(Candidate {
            path: d.path().to_owned(),
            product: d.product_string().unwrap_or("").to_string(),
            pid,
            is_receiver: (0xc500..=0xc5ff).contains(&pid),
        });
    }
    // Prefer direct connections: they are unambiguous.
    out.sort_by_key(|c| c.is_receiver);
    out
}

pub struct Transport {
    dev: HidDevice,
    pub is_receiver: bool,
    /// Reports that arrived while we were waiting for a reply to something else.
    pub pending: VecDeque<Report>,
}

impl Transport {
    pub fn open(api: &HidApi, c: &Candidate) -> Result<Self> {
        let dev = api.open_path(&c.path).map_err(|e| Error::Io(e.to_string()))?;
        Ok(Self { dev, is_receiver: c.is_receiver, pending: VecDeque::new() })
    }

    fn read_raw(&mut self, timeout: Duration) -> Result<Option<Report>> {
        let mut buf = [0u8; 64];
        let ms = timeout.as_millis().min(i32::MAX as u128) as i32;
        let n = self.dev.read_timeout(&mut buf, ms).map_err(|e| Error::Io(e.to_string()))?;
        if n < 7 || (buf[0] != 0x10 && buf[0] != 0x11) {
            return Ok(None);
        }
        let mut r = [0u8; 20];
        let n = n.min(20);
        r[..n].copy_from_slice(&buf[..n]);
        Ok(Some(r))
    }

    /// Next unsolicited report (notification), waiting at most `timeout`.
    pub fn next_event(&mut self, timeout: Duration) -> Result<Option<Report>> {
        if let Some(r) = self.pending.pop_front() {
            return Ok(Some(r));
        }
        self.read_raw(timeout)
    }

    /// Call `function` of the feature at `feat_idx` and wait for its reply.
    pub fn request(&mut self, dev_idx: u8, feat_idx: u8, function: u8, params: &[u8]) -> Result<[u8; 16]> {
        self.request_timeout(dev_idx, feat_idx, function, params, Duration::from_millis(2500))
    }

    pub fn request_timeout(
        &mut self,
        dev_idx: u8,
        feat_idx: u8,
        function: u8,
        params: &[u8],
        timeout: Duration,
    ) -> Result<[u8; 16]> {
        let fsw = (function << 4) | SW_ID;
        let mut msg = [0u8; 20];
        msg[0] = 0x11;
        msg[1] = dev_idx;
        msg[2] = feat_idx;
        msg[3] = fsw;
        msg[4..4 + params.len()].copy_from_slice(params);
        self.dev.write(&msg).map_err(|e| Error::Io(e.to_string()))?;

        let deadline = Instant::now() + timeout;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(Error::Timeout);
            }
            let Some(r) = self.read_raw(left)? else { continue };
            if r[1] == dev_idx {
                if r[2] == feat_idx && r[3] == fsw {
                    let mut out = [0u8; 16];
                    out.copy_from_slice(&r[4..20]);
                    return Ok(out);
                }
                if r[2] == 0xff && r[3] == feat_idx && r[4] == fsw {
                    return Err(Error::Hidpp2(r[5]));
                }
                if r[2] == 0x8f && r[3] == feat_idx && r[4] == fsw {
                    return Err(Error::Hidpp1(r[5]));
                }
            }
            self.pending.push_back(r);
        }
    }

    /// HID++ 1.0 "set register" on the receiver itself.
    pub fn receiver_set_register(&mut self, reg: u8, value: [u8; 3]) -> Result<()> {
        let msg = [0x10, 0xff, 0x80, reg, value[0], value[1], value[2]];
        self.dev.write(&msg).map_err(|e| Error::Io(e.to_string()))?;
        let deadline = Instant::now() + Duration::from_millis(500);
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(Error::Timeout);
            }
            let Some(r) = self.read_raw(left)? else { continue };
            if r[1] == 0xff && r[2] == 0x80 && r[3] == reg {
                return Ok(());
            }
            if r[1] == 0xff && r[2] == 0x8f && r[3] == 0x80 && r[4] == reg {
                return Err(Error::Hidpp1(r[5]));
            }
            self.pending.push_back(r);
        }
    }

    /// Ask the receiver to tell us when devices connect and disconnect.
    pub fn enable_receiver_notifications(&mut self) {
        // wireless notifications | software present
        let _ = self.receiver_set_register(0x00, [0x00, 0x09, 0x00]);
    }

    // ---- Root -------------------------------------------------------------

    /// HID++ protocol version, or an error when nothing answers at this index.
    ///
    /// An idle mouse can take a second or two to answer its first request, so
    /// the timeout is generous. Empty receiver slots are refused immediately.
    pub fn ping(&mut self, dev_idx: u8) -> Result<(u8, u8)> {
        let r = self.request_timeout(dev_idx, 0x00, 1, &[0, 0, 0x5a], Duration::from_millis(2200))?;
        Ok((r[0], r[1]))
    }

    /// Index of a feature in the device's feature table, if it has it.
    pub fn feature_index(&mut self, dev_idx: u8, feature: u16) -> Result<Option<u8>> {
        if feature == FEAT_ROOT {
            return Ok(Some(0));
        }
        let r = self.request(dev_idx, 0x00, 0, &feature.to_be_bytes())?;
        Ok(if r[0] == 0 { None } else { Some(r[0]) })
    }

    pub fn list_features(&mut self, dev_idx: u8) -> Result<Vec<(u8, u16, u8)>> {
        let Some(fs) = self.feature_index(dev_idx, FEAT_FEATURE_SET)? else { return Ok(vec![]) };
        let count = self.request(dev_idx, fs, 0, &[])?[0];
        let mut out = Vec::new();
        for i in 0..=count {
            let r = self.request(dev_idx, fs, 1, &[i])?;
            out.push((i, u16::from_be_bytes([r[0], r[1]]), r[3]));
        }
        Ok(out)
    }

    // ---- Device name ------------------------------------------------------

    pub fn device_name(&mut self, dev_idx: u8) -> Result<String> {
        let Some(f) = self.feature_index(dev_idx, FEAT_DEVICE_NAME)? else { return Ok(String::new()) };
        let len = self.request(dev_idx, f, 0, &[])?[0] as usize;
        let mut name = Vec::with_capacity(len);
        while name.len() < len {
            let r = self.request(dev_idx, f, 1, &[name.len() as u8])?;
            let take = (len - name.len()).min(16);
            name.extend_from_slice(&r[..take]);
        }
        Ok(String::from_utf8_lossy(&name).trim_end_matches('\0').to_string())
    }

    /// 0 keyboard, 3 mouse, 4 trackpad, 5 trackball ...
    pub fn device_kind(&mut self, dev_idx: u8) -> Result<u8> {
        let Some(f) = self.feature_index(dev_idx, FEAT_DEVICE_NAME)? else { return Ok(0xff) };
        Ok(self.request(dev_idx, f, 2, &[])?[0])
    }

    // ---- Battery ----------------------------------------------------------

    pub fn battery(&mut self, dev_idx: u8) -> Result<Option<Battery>> {
        if let Some(f) = self.feature_index(dev_idx, FEAT_UNIFIED_BATTERY)? {
            let r = self.request(dev_idx, f, 1, &[])?;
            return Ok(Some(decode_unified_battery(&r)));
        }
        if let Some(f) = self.feature_index(dev_idx, FEAT_BATTERY_STATUS)? {
            let r = self.request(dev_idx, f, 0, &[])?;
            return Ok(Some(Battery { percent: r[0], charging: matches!(r[2], 1 | 2 | 3 | 4) }));
        }
        Ok(None)
    }

    // ---- Reprogrammable controls (0x1b04) ---------------------------------

    pub fn controls(&mut self, dev_idx: u8, feat_idx: u8) -> Result<Vec<Control>> {
        let count = self.request(dev_idx, feat_idx, 0, &[])?[0];
        let mut out = Vec::with_capacity(count as usize);
        for i in 0..count {
            let r = self.request(dev_idx, feat_idx, 1, &[i])?;
            out.push(Control {
                cid: u16::from_be_bytes([r[0], r[1]]),
                tid: u16::from_be_bytes([r[2], r[3]]),
                flags: r[4],
                pos: r[5],
                group: r[6],
                gmask: r[7],
                extra: r[8],
            });
        }
        Ok(out)
    }

    /// What the mouse is currently doing with a control.
    pub fn get_reporting(&mut self, dev_idx: u8, feat_idx: u8, cid: u16) -> Result<Reporting> {
        let r = self.request(dev_idx, feat_idx, 2, &cid.to_be_bytes())?;
        Ok(decode_reporting(&r))
    }

    /// Divert a control to software (and optionally its raw pointer motion),
    /// or hand it back to the device.
    pub fn set_reporting(&mut self, dev_idx: u8, feat_idx: u8, control: &Control, want: Reporting) -> Result<()> {
        self.request(dev_idx, feat_idx, 3, &reporting_request(control, want))?;
        Ok(())
    }
}

/// What one control is asked to do.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Reporting {
    /// Send presses to us instead of acting on them.
    pub divert: bool,
    /// Also send pointer movement while the button is held (for gestures).
    pub raw_xy: bool,
    /// Keep acting as normal, but tell us about presses so the window can show them.
    pub watch: bool,
}

/// The parameters of a "set control reporting" request. Each setting has a
/// value bit and a "this bit counts" bit beside it, and only the settings
/// the control supports are touched.
pub fn reporting_request(control: &Control, want: Reporting) -> [u8; 6] {
    let mut flags = 0;
    if control.divertable() {
        flags |= 0x02 | want.divert as u8;
        if control.raw_xy() {
            flags |= 0x20 | ((want.divert && want.raw_xy) as u8) << 4;
        }
    }
    let more = if control.analytics() { 0x02 | want.watch as u8 } else { 0 };
    let cid = control.cid.to_be_bytes();
    [cid[0], cid[1], flags, 0, 0, more]
}

/// Read the answer to "get control reporting".
pub fn decode_reporting(r: &[u8]) -> Reporting {
    Reporting { divert: r[2] & 0x01 != 0, raw_xy: r[2] & 0x10 != 0, watch: r[5] & 0x01 != 0 }
}

pub fn decode_unified_battery(r: &[u8]) -> Battery {
    Battery { percent: r[0], charging: matches!(r[2], 1 | 2 | 3) }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Battery {
    pub percent: u8,
    pub charging: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct Control {
    pub cid: u16,
    pub tid: u16,
    pub flags: u8,
    pub pos: u8,
    pub group: u8,
    pub gmask: u8,
    pub extra: u8,
}

impl Control {
    pub fn divertable(&self) -> bool {
        self.flags & 0x20 != 0
    }
    pub fn is_virtual(&self) -> bool {
        self.flags & 0x80 != 0
    }
    pub fn raw_xy(&self) -> bool {
        self.extra & 0x01 != 0
    }
    /// Can report its presses on the side while the mouse still handles them.
    pub fn analytics(&self) -> bool {
        self.extra & 0x04 != 0
    }
}

/// Dump everything we can learn about attached devices. Used by `--probe`.
pub fn probe() {
    #[allow(unused_mut)]
    let mut api = match HidApi::new() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("hidapi init failed: {e}");
            return;
        }
    };
    #[cfg(target_os = "macos")]
    api.set_open_exclusive(false);
    let cands = candidates(&api);
    if cands.is_empty() {
        println!("No Logitech HID++ endpoint found.");
    }
    for c in &cands {
        println!("== {} pid={:04x} receiver={} path={:?}", c.product, c.pid, c.is_receiver, c.path);
        let mut t = match Transport::open(&api, c) {
            Ok(t) => t,
            Err(e) => {
                println!("   open failed: {e}");
                continue;
            }
        };
        let indices: Vec<u8> = if c.is_receiver { (1..=6).collect() } else { vec![0xff] };
        if c.is_receiver {
            for n in 1..=6u8 {
                for sub in [0x50u8, 0x60] {
                    let msg = [0x10, 0xff, 0x83, 0xb5, sub | n, 0x01, 0x00];
                    let _ = t.dev.write(&msg);
                    if let Ok(Some(r)) = t.read_raw(Duration::from_millis(300)) {
                        println!("   pairing[{n}] {:02x?}  {:?}", &r, String::from_utf8_lossy(&r[7..20]));
                    }
                }
            }
        }
        for idx in indices {
            let mut pong = Err(Error::Timeout);
            for _ in 0..3 {
                pong = t.request_timeout(idx, 0x00, 1, &[0, 0, 0x5a], Duration::from_millis(2000)).map(|r| (r[0], r[1]));
                if !matches!(pong, Err(Error::Timeout)) { break; }
            }
            match pong {
                Ok((maj, min)) => println!("-- device {idx}: HID++ {maj}.{min}"),
                Err(e) => {
                    println!("-- device {idx}: {e}");
                    continue;
                }
            }
            println!("   name: {:?} kind: {:?}", t.device_name(idx), t.device_kind(idx));
            println!("   battery: {:?}", t.battery(idx));
            match t.list_features(idx) {
                Ok(fs) => {
                    let s: Vec<String> = fs.iter().map(|(i, id, v)| format!("{i}:{id:04x}v{v}")).collect();
                    println!("   features: {}", s.join(" "));
                }
                Err(e) => println!("   features: {e}"),
            }
            if let Ok(Some(f)) = t.feature_index(idx, FEAT_REPROG_CONTROLS_V4) {
                match t.controls(idx, f) {
                    Ok(cs) => {
                        for c in cs {
                            let rep = t.get_reporting(idx, f, c.cid);
                            println!(
                                "   cid {:04x} tid {:04x} flags {:02x} pos {} group {} gmask {:02x} extra {:02x} reporting {:?}",
                                c.cid, c.tid, c.flags, c.pos, c.group, c.gmask, c.extra, rep
                            );
                        }
                    }
                    Err(e) => println!("   controls: {e}"),
                }
            }
            if let Ok(Some(f)) = t.feature_index(idx, FEAT_THUMB_WHEEL) {
                println!("   thumbwheel info: {:02x?}", t.request(idx, f, 0, &[]));
                println!("   thumbwheel status: {:02x?}", t.request(idx, f, 1, &[]));
            }
        }
    }
}
