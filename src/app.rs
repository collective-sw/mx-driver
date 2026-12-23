//! The window: a floating, rotatable mouse with a callout per control, and an
//! inspector on the right for changing what each control does.

use crate::actions::{self, Action};
use crate::config::{Config, ThumbWheelMode};
use crate::device::{self, Link, Snapshot};
use crate::login;
use crate::model::{self, PARTS, Part};
use crate::scene::{self, Camera, FrameParams, SceneRenderer};
use crate::tray::Tray;
use crate::update::{self, Updater};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontFamily, FontId, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Ui, Vec2,
    pos2, vec2,
};
use eframe::egui_wgpu;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

const INK: Color32 = Color32::from_rgb(0x15, 0x18, 0x1c);
const INK_SOFT: Color32 = Color32::from_rgb(0x47, 0x4d, 0x56);
const MUTED: Color32 = Color32::from_rgb(0x74, 0x7c, 0x87);
const HAIR: Color32 = Color32::from_rgb(0xd3, 0xd7, 0xdd);
const PANEL: Color32 = Color32::from_rgb(0xf6, 0xf7, 0xf8);
const ROW_HOVER: Color32 = Color32::from_rgb(0xe9, 0xeb, 0xee);
const AMBER: Color32 = Color32::from_rgb(0xff, 0xc8, 0x1f);
const GOOD: Color32 = Color32::from_rgb(0x2c, 0x9a, 0x58);
const WARN: Color32 = Color32::from_rgb(0xc4, 0x4f, 0x1b);
const INSPECTOR_W: f32 = 336.0;

const MOUSE_COLOURS: &[(&str, [u8; 3])] = &[
    ("Graphite", [0x3c, 0x3d, 0x3f]),
    ("Pale grey", [0xc2, 0xc4, 0xc6]),
    ("Black", [0x1b, 0x1c, 0x1e]),
    ("Midnight", [0x27, 0x33, 0x4d]),
    ("Forest", [0x2f, 0x4a, 0x3d]),
    ("Clay", [0xa9, 0x5f, 0x47]),
];
const HIGHLIGHT_COLOURS: &[(&str, [u8; 3])] = &[
    ("Yellow", [0xff, 0xc8, 0x1f]),
    ("Coral", [0xff, 0x6b, 0x4a]),
    ("Mint", [0x3d, 0xd6, 0x98]),
    ("Sky", [0x4a, 0xa8, 0xff]),
    ("Violet", [0x9b, 0x7b, 0xff]),
    ("Ink", [0x15, 0x18, 0x1c]),
];

/// The highlight colour the user picked, shared by every widget.
static HIGHLIGHT: AtomicU32 = AtomicU32::new(0xffc81f);

fn pack(rgb: [u8; 3]) -> u32 {
    (rgb[0] as u32) << 16 | (rgb[1] as u32) << 8 | rgb[2] as u32
}

fn accent() -> Color32 {
    let v = HIGHLIGHT.load(Ordering::Relaxed);
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

fn accent_soft() -> Color32 {
    let a = accent();
    let lift = |c: u8| (c as f32 * 0.38 + 255.0 * 0.62) as u8;
    Color32::from_rgb(lift(a.r()), lift(a.g()), lift(a.b()))
}

/// Ink or white, whichever reads better on top of the highlight.
fn on_accent() -> Color32 {
    let v = HIGHLIGHT.load(Ordering::Relaxed);
    let c = scene::srgb(v);
    let lum = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    if lum > 0.2 { INK } else { Color32::WHITE }
}

fn on_accent_quiet() -> Color32 {
    on_accent().gamma_multiply(0.72)
}

fn set_highlight(ctx: &egui::Context, rgb: [u8; 3]) {
    HIGHLIGHT.store(pack(rgb), Ordering::Relaxed);
    ctx.all_styles_mut(|style| style.visuals.selection.bg_fill = accent_soft());
}

fn sans(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

fn din(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("din".into()))
}

fn install_fonts(ctx: &egui::Context) {
    let mut defs = egui::FontDefinitions::default();
    if let Ok(bytes) = std::fs::read("/System/Library/Fonts/SFNS.ttf") {
        defs.font_data.insert("sf".into(), Arc::new(egui::FontData::from_owned(bytes)));
        defs.families.entry(FontFamily::Proportional).or_default().insert(0, "sf".into());
    }
    let mut stack = Vec::new();
    if let Ok(bytes) = std::fs::read("/System/Library/Fonts/Supplemental/DIN Alternate Bold.ttf") {
        defs.font_data.insert("din".into(), Arc::new(egui::FontData::from_owned(bytes)));
        stack.push("din".to_string());
    }
    stack.extend(defs.families.get(&FontFamily::Proportional).cloned().unwrap_or_default());
    defs.families.insert(FontFamily::Name("din".into()), stack);
    ctx.set_fonts(defs);
}

#[derive(Clone, Copy, PartialEq)]
enum Side {
    Left,
    Right,
}

struct LabelState {
    side: Side,
    y: f32,
    x: f32,
    settled: bool,
}

struct Callout {
    part: Part,
    anchor: Pos2,
    visible: bool,
    main: String,
    sub: &'static str,
    locked: bool,
    custom: bool,
}

pub struct App {
    device: device::Handle,
    config: Config,
    snap: Snapshot,

    yaw: f32,
    pitch: f32,
    zoom: f32,
    spin: Vec2,
    focus: Option<(f32, f32)>,

    selected: Option<Part>,
    hovered: Option<Part>,
    labels: HashMap<Part, LabelState>,

    search: String,
    recording: bool,
    browsing_apps: bool,
    apps: Option<Vec<(String, String)>>,
    can_post: bool,
    last_permission_check: f64,
    colours_dirty: bool,
    start_hidden: bool,
    at_login: bool,

    /// Until when each part stays lit after it was last used.
    flash: HashMap<Part, f64>,
    lit: u32,
    seen: HashMap<u16, u32>,
    wheel_seen: u32,

    tray: Option<Tray>,
    updater: Updater,
    /// The update message on screen, and since when.
    update_shown: (update::Status, f64),
    quitting: bool,
    /// Running from the menu bar only since this time: no window, not in the Dock.
    tucked: Option<f64>,
    show_again: Option<f64>,

    shot: Option<String>,
    shot_sent: bool,
    frames: u32,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, start_hidden: bool) -> Self {
        login::refresh();
        install_fonts(&cc.egui_ctx);
        cc.egui_ctx.set_theme(egui::Theme::Light);
        cc.egui_ctx.all_styles_mut(|style| {
            style.visuals.panel_fill = PANEL;
            style.visuals.window_fill = PANEL;
            style.visuals.override_text_color = Some(INK);
            style.visuals.selection.stroke = Stroke::new(1.0, INK);
            style.spacing.item_spacing = vec2(8.0, 6.0);
        });

        if let Some(rs) = cc.wgpu_render_state.as_ref() {
            let renderer = SceneRenderer::new(&rs.device, rs.target_format);
            rs.renderer.write().callback_resources.insert(renderer);
        }

        let config = Config::load();
        set_highlight(&cc.egui_ctx, config.colours.highlight);
        let ctx = cc.egui_ctx.clone();
        let device = device::Handle::spawn(config.clone(), Box::new(move || ctx.request_repaint()));

        device.restore_at_exit();
        actions::stay_responsive_in_background();

        let selected = std::env::var("MX_SELECT")
            .ok()
            .and_then(|s| s.parse::<u8>().ok())
            .and_then(|n| PARTS.iter().find(|p| p.part as u8 == n).map(|p| p.part));

        // Screenshots for development do without the menu bar icon.
        let shot = std::env::var("MX_SHOT").ok();
        let ctx = cc.egui_ctx.clone();
        let updater = Updater::spawn(Box::new(move || ctx.request_repaint()));
        let tray = if shot.is_none() { Tray::new(cc.egui_ctx.clone(), updater.clone()) } else { None };
        // for development: as if "Check for Updates…" had been chosen
        if std::env::var_os("MX_UPDATE_CHECK").is_some() {
            updater.check_now();
        }

        Self {
            device,
            config,
            snap: Snapshot::default(),
            yaw: scene::DEFAULT_YAW,
            pitch: scene::DEFAULT_PITCH,
            zoom: scene::DEFAULT_ZOOM,
            spin: Vec2::ZERO,
            focus: selected.map(|p| view_of(p)),
            selected,
            hovered: None,
            labels: HashMap::new(),
            search: String::new(),
            recording: false,
            browsing_apps: false,
            apps: None,
            can_post: actions::can_post_events(),
            last_permission_check: 0.0,
            colours_dirty: false,
            start_hidden,
            at_login: login::enabled(),
            flash: HashMap::new(),
            lit: 0,
            seen: HashMap::new(),
            wheel_seen: 0,
            tray,
            updater,
            update_shown: (update::Status::Idle, 0.0),
            quitting: false,
            tucked: None,
            show_again: None,
            shot,
            shot_sent: false,
            frames: 0,
        }
    }

    fn commit(&mut self) {
        if let Err(e) = self.config.save() {
            eprintln!("could not save settings: {e}");
        }
        self.device.set_config(&self.config);
    }

    fn select(&mut self, part: Option<Part>) {
        if self.selected != part {
            self.selected = part;
            self.search.clear();
            self.recording = false;
            self.browsing_apps = false;
            if let Some(p) = part {
                self.focus = Some(view_of(p));
                self.spin = Vec2::ZERO;
            }
        }
    }

    /// Whether this mouse actually has the part (always true before we know).
    fn present(&self, part: Part) -> bool {
        let info = model::info(part);
        if self.snap.link != Link::Connected || self.snap.controls.is_empty() {
            return true;
        }
        match info.cid {
            Some(cid) => self.snap.controls.iter().any(|c| c.cid == cid),
            None => self.snap.has_thumb_wheel,
        }
    }

    fn locked(&self, part: Part) -> bool {
        match model::info(part).cid {
            Some(cid) => match self.snap.controls.iter().find(|c| c.cid == cid) {
                Some(c) => !c.divertable(),
                None => matches!(part, Part::Left | Part::Right),
            },
            None => false,
        }
    }

    /// (text shown at the end of the callout, whether the user changed it)
    fn mapping_text(&self, part: Part) -> (String, bool) {
        let info = model::info(part);
        match info.cid {
            None => (self.config.thumb_wheel.label().to_string(), self.config.thumb_wheel != ThumbWheelMode::Scroll),
            Some(cid) => match self.config.action(cid) {
                Action::Default => (info.native.to_string(), false),
                a => (a.label(), true),
            },
        }
    }

    fn pressed_mask(&self) -> u32 {
        self.lit
    }

    /// Work out which parts to light up: everything in use right now, plus
    /// whatever was used a moment ago, so that a quick click is still seen.
    fn note_presses(&mut self, ctx: &egui::Context, now: f64) {
        let mut used: Vec<Part> = self.snap.pressed.iter().filter_map(|cid| model::part_for_cid(*cid)).collect();

        // buttons the mouse handles itself, reported on the side
        if self.seen != self.snap.seen {
            for (cid, count) in &self.snap.seen {
                if self.seen.get(cid) != Some(count) {
                    used.extend(model::part_for_cid(*cid));
                }
            }
            self.seen = self.snap.seen.clone();
        }
        if self.wheel_seen != self.snap.wheel_turns {
            self.wheel_seen = self.snap.wheel_turns;
            used.push(Part::ThumbWheel);
        }

        // clicks and sideways scrolling that reach this window
        let quiet = self.snap.pressed.is_empty();
        let stock = |part: Part| model::info(part).cid.is_none_or(|cid| *self.config.action(cid) == Action::Default);
        ctx.input(|i| {
            use egui::PointerButton as B;
            for (button, part) in [(B::Primary, Part::Left), (B::Secondary, Part::Right)] {
                if i.pointer.button_down(button) {
                    used.push(part);
                }
            }
            // A remapped button can itself send a middle or side click, so
            // these only count while no remapped button is held.
            for (button, part) in [(B::Middle, Part::Middle), (B::Extra1, Part::Back), (B::Extra2, Part::Forward)] {
                if quiet && stock(part) && i.pointer.button_down(button) {
                    used.push(part);
                }
            }
            let sideways = i.smooth_scroll_delta.x.abs() > i.smooth_scroll_delta.y.abs().max(0.5);
            if sideways && !i.modifiers.shift && self.config.thumb_wheel == ThumbWheelMode::Scroll {
                used.push(Part::ThumbWheel);
            }
        });

        for part in used {
            self.flash.insert(part, now + FLASH_SECS);
        }
        self.flash.retain(|_, until| *until > now);
        self.lit = self.flash.keys().fold(0, |mask, part| mask | 1 << (*part as u8));
        if self.lit != 0 {
            ctx.request_repaint();
        }
    }

    /// Keep track of the updater: restart when a new version is in place,
    /// and let short messages fade on their own.
    fn follow_update(&mut self, ctx: &egui::Context, now: f64) {
        let (status, _) = self.updater.status();
        if status != self.update_shown.0 {
            self.update_shown = (status.clone(), now);
        }
        match status {
            update::Status::Restarting(_) if !self.quitting => {
                self.quitting = true;
                actions::quit_app();
            }
            // for development: install without waiting for a click
            update::Status::Available(_) if std::env::var_os("MX_UPDATE_NOW").is_some() => self.updater.install(),
            update::Status::UpToDate => {
                let left = 6.0 - (now - self.update_shown.1);
                if left <= 0.0 {
                    self.updater.dismiss();
                } else {
                    ctx.request_repaint_after_secs(left as f32);
                }
            }
            _ => {}
        }
    }

    /// The small update notice in the bottom left corner of the stage.
    fn update_notice(&mut self, ui: &mut Ui, rect: Rect) {
        use update::Status;
        let (status, asked) = self.updater.status();
        let (text, clickable) = match &status {
            Status::Available(v) => (format!("Update to {v}"), true),
            Status::Downloading(v) => (format!("Downloading {v}"), false),
            Status::Installing(v) => (format!("Installing {v}"), false),
            Status::Restarting(_) => ("Restarting".to_string(), false),
            Status::Checking if asked => ("Checking for updates".to_string(), false),
            Status::UpToDate if asked => (format!("MX Driver {} is up to date", update::Version::current()), false),
            Status::Failed(why) if asked => (format!("{why}. Open the download page"), true),
            _ => return,
        };
        let painter = ui.painter().with_clip_rect(rect);
        let galley = painter.layout_no_wrap(text, sans(12.5), INK);
        let size = vec2(galley.size().x + 44.0, 30.0);
        let chip = Rect::from_min_size(pos2(rect.left() + 22.0, rect.bottom() - 74.0), size);
        let sense = if clickable { Sense::click() } else { Sense::hover() };
        let resp = ui.interact(chip, ui.scope_id().with("update notice"), sense);
        let hot = clickable && resp.hovered();
        let fill = if hot { Color32::WHITE } else { Color32::from_rgba_unmultiplied(255, 255, 255, 215) };
        painter.rect_filled(chip, CornerRadius::same(15), fill);
        painter.rect_stroke(chip, CornerRadius::same(15), Stroke::new(1.0, HAIR), StrokeKind::Inside);

        // a round badge with an arrow pointing down into a tray
        let centre = pos2(chip.left() + 16.0, chip.center().y);
        let busy = matches!(status, Status::Checking | Status::Downloading(_) | Status::Installing(_) | Status::Restarting(_));
        let done = matches!(status, Status::UpToDate);
        let badge = if done { GOOD } else if matches!(status, Status::Failed(_)) { WARN } else { accent() };
        painter.circle_filled(centre, 9.0, badge);
        let ink = if done || matches!(status, Status::Failed(_)) { Color32::WHITE } else { on_accent() };
        let pen = Stroke::new(1.6, ink);
        if done {
            painter.line_segment([centre + vec2(-3.6, 0.2), centre + vec2(-1.0, 2.8)], pen);
            painter.line_segment([centre + vec2(-1.0, 2.8), centre + vec2(3.8, -2.6)], pen);
        } else {
            // while working, the arrow keeps dropping
            let drop = if busy { ((ui.input(|i| i.time) * 1.6).fract() as f32 - 0.5) * 3.0 } else { 0.0 };
            let tip = centre + vec2(0.0, 2.6 + drop);
            painter.line_segment([centre + vec2(0.0, -4.4 + drop), tip], pen);
            painter.line_segment([tip + vec2(-3.0, -3.0), tip], pen);
            painter.line_segment([tip + vec2(3.0, -3.0), tip], pen);
            painter.line_segment([centre + vec2(-3.8, 5.0), centre + vec2(3.8, 5.0)], pen);
            if busy {
                ui.ctx().request_repaint();
            }
        }
        painter.galley(pos2(chip.left() + 32.0, chip.center().y - galley.size().y * 0.5), galley, INK);

        if clickable {
            let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
            if resp.clicked() {
                match status {
                    Status::Available(_) => self.updater.install(),
                    _ => {
                        ui.ctx().open_url(egui::OpenUrl::new_tab(format!("{}/latest", update::RELEASES)));
                        self.updater.dismiss();
                    }
                }
            }
        }
    }

    /// Close the window but keep working from the menu bar.
    fn tuck(&mut self, now: f64) {
        actions::tuck_app();
        self.tucked = Some(now);
    }

    /// One line for the menu bar menu.
    fn menu_status(&self) -> String {
        let name = if self.snap.name.is_empty() { "Mouse" } else { &self.snap.name };
        match (self.snap.link, self.snap.battery) {
            (Link::Searching, _) => "Looking for your mouse".to_string(),
            (Link::Asleep, _) => format!("{name} is asleep or switched off"),
            (Link::Connected, Some(b)) if b.charging => format!("{name}, charging at {}%", b.percent),
            (Link::Connected, Some(b)) => format!("{name}, battery at {}%", b.percent),
            (Link::Connected, None) => format!("{name} connected"),
        }
    }
}

/// How long a part stays lit after a click.
const FLASH_SECS: f64 = 0.22;

fn view_of(part: Part) -> (f32, f32) {
    let v = model::info(part).view;
    (v.0.to_radians(), v.1.to_radians())
}

/// Shortest signed distance from angle `a` to angle `b`.
fn angle_delta(a: f32, b: f32) -> f32 {
    let d = (b - a) % std::f32::consts::TAU;
    if d > std::f32::consts::PI {
        d - std::f32::consts::TAU
    } else if d < -std::f32::consts::PI {
        d + std::f32::consts::TAU
    } else {
        d
    }
}

struct SceneCallback {
    params: FrameParams,
}

impl egui_wgpu::CallbackTrait for SceneCallback {
    fn prepare(
        &self,
        _device: &eframe::wgpu::Device,
        queue: &eframe::wgpu::Queue,
        _screen: &egui_wgpu::ScreenDescriptor,
        _encoder: &mut eframe::wgpu::CommandEncoder,
        resources: &mut egui_wgpu::CallbackResources,
    ) -> Vec<eframe::wgpu::CommandBuffer> {
        if let Some(r) = resources.get::<SceneRenderer>() {
            r.upload(queue, &self.params);
        }
        Vec::new()
    }

    fn paint(
        &self,
        _info: egui::PaintCallbackInfo,
        pass: &mut eframe::wgpu::RenderPass<'static>,
        resources: &egui_wgpu::CallbackResources,
    ) {
        if let Some(r) = resources.get::<SceneRenderer>() {
            r.draw(pass);
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.snap = self.device.snapshot();
        let ctx = ui.ctx().clone();
        // Closing the window only hides the app, so the buttons keep working.
        // Quit (⌘Q) is what stops it.
        let now = ctx.input(|i| i.time);
        // Closing the window puts the app away in the menu bar.
        if ctx.input(|i| i.viewport().close_requested()) && self.shot.is_none() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.tuck(now);
        }
        self.frames += 1;
        if self.start_hidden && self.shot.is_none() {
            // The window is first put on screen right after its first frame,
            // so it is kept see-through for that frame and put away on the next.
            match self.frames {
                1 => actions::set_window_opacity(0.0),
                _ => {
                    self.start_hidden = false;
                    self.tuck(now);
                    actions::set_window_opacity(1.0);
                }
            }
        } else if self.frames == 1 && self.shot.is_none() {
            // The app starts out of the Dock; join it while the window is open.
            actions::show_app();
            self.show_again = Some(now + 0.25);
        }
        // Opened again, from the menu bar or by launching the app a second time.
        if self.tucked.is_some_and(|since| now - since > 0.4) && !actions::app_hidden() {
            self.tucked = None;
            actions::show_app();
            self.show_again = Some(now + 0.25);
        }
        // macOS sometimes leaves the menu bar behind when an app joins the
        // Dock, until the app is activated once more.
        if self.show_again.is_some_and(|at| now >= at) {
            self.show_again = None;
            if self.tucked.is_none() {
                actions::show_app();
            }
        }
        if now - self.last_permission_check > 1.5 {
            self.last_permission_check = now;
            self.can_post = actions::can_post_events();
            self.at_login = login::enabled();
        }
        if let Some(tray) = &self.tray {
            tray.set_login(self.at_login);
            tray.set_status(&self.menu_status());
            let waiting = match self.updater.status().0 {
                update::Status::Available(v) => Some(v.to_string()),
                _ => None,
            };
            tray.set_update(waiting.as_deref());
        }
        self.note_presses(&ctx, now);
        self.follow_update(&ctx, now);
        // Colours are saved once the pointer lets go, not on every drag step.
        if self.colours_dirty && !ctx.input(|i| i.pointer.any_down()) {
            self.colours_dirty = false;
            if let Err(e) = self.config.save() {
                eprintln!("could not save settings: {e}");
            }
        }
        if let Some(p) = self.selected {
            if !self.present(p) {
                self.selected = None;
            }
        }

        egui::Panel::right("inspector")
            .exact_size(INSPECTOR_W)
            .resizable(false)
            .show_separator_line(false)
            .frame(egui::Frame::new().fill(PANEL))
            .show(ui, |ui| {
                let r = ui.max_rect();
                ui.painter().line_segment([r.left_top(), r.left_bottom()], Stroke::new(1.0, HAIR));
                self.inspector(ui);
            });

        egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| {
            let rect = ui.max_rect();
            self.stage(ui, rect);
        });

        // Keep the mouse gently afloat while the window is in front.
        if ctx.input(|i| i.focused) {
            ctx.request_repaint();
        } else {
            ctx.request_repaint_after_secs(0.5);
        }

        if let Some(path) = self.shot.clone() {
            let at = std::env::var("MX_SHOT_AT").ok().and_then(|s| s.parse().ok()).unwrap_or(2.2);
            if !self.shot_sent && now > at {
                self.shot_sent = true;
                eprintln!("{} frames in {:.2}s", self.frames, now);
                let ctx2 = ctx.clone();
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |img| {
                    save_png(&path, &img);
                    ctx2.send_viewport_cmd(egui::ViewportCommand::Close);
                    ctx2.request_repaint();
                })));
            }
        }
    }

    fn on_exit(&mut self) {
        self.device.shutdown();
    }
}

fn save_png(path: &str, img: &egui::ColorImage) {
    let Ok(file) = std::fs::File::create(path) else { return };
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), img.resolution()[0] as u32, img.resolution()[1] as u32);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    if let Ok(mut w) = enc.write_header() {
        let _ = w.write_image_data(img.as_raw());
    }
}

// ---------------------------------------------------------------- stage

impl App {
    fn stage(&mut self, ui: &mut Ui, rect: Rect) {
        let ctx = ui.ctx().clone();
        let ppp = ctx.pixels_per_point();
        let (time, dt, scroll, pinch, focused) =
            ctx.input(|i| (i.time as f32, i.stable_dt.min(0.05), i.smooth_scroll_delta.y, i.zoom_delta(), i.focused));
        let resp = ui.interact(rect, ui.scope_id().with("stage"), Sense::click_and_drag());

        // --- orbit
        if resp.dragged() {
            let d = resp.drag_delta();
            self.yaw -= d.x * 0.0085;
            self.pitch += d.y * 0.0085;
            self.spin = vec2(-d.x, d.y) * 0.0085 / dt.max(1e-3);
            self.focus = None;
        } else if let Some((ty, tp)) = self.focus {
            let k = 1.0 - (-dt * 5.5).exp();
            self.yaw += angle_delta(self.yaw, ty) * k;
            self.pitch += (tp - self.pitch) * k;
            if angle_delta(self.yaw, ty).abs() < 0.002 && (tp - self.pitch).abs() < 0.002 {
                self.focus = None;
            }
        } else {
            self.yaw += self.spin.x * dt;
            self.pitch += self.spin.y * dt;
            self.spin *= (-dt * 4.0).exp();
        }
        self.pitch = self.pitch.clamp(-1.45, 1.45);
        if resp.hovered() {
            self.zoom = (self.zoom * (scroll * 0.0016).exp() * pinch).clamp(0.55, 1.7);
        }
        if resp.double_clicked() {
            self.focus = Some((scene::DEFAULT_YAW, scene::DEFAULT_PITCH));
            self.zoom = scene::DEFAULT_ZOOM;
            self.spin = Vec2::ZERO;
        }

        // --- camera, sized so the mouse leaves room for the callouts
        let half = rect.size() * 0.5;
        let column = (half.x - 196.0).max(150.0);
        let room = (column - 26.0).min(half.y - 70.0).max(80.0);
        let base = Camera::default();
        let dist = base.focal * 6.1 * half.y / room / self.zoom;
        let float = if focused { (time * 0.9).sin() * 0.16 } else { 0.0 };
        let sway = if focused { (time * 0.43).sin() * 0.03 } else { 0.0 };
        let camera = Camera {
            yaw: self.yaw + sway,
            pitch: self.pitch,
            dist,
            target: scene::PIVOT - glam::vec3(0.0, float, 0.0),
            focal: base.focal,
        };
        let aspect = rect.width() / rect.height().max(1.0);
        let eye = camera.basis().eye;
        let to_screen = |p: glam::Vec3| {
            let ndc = camera.project(p, aspect);
            pos2(rect.center().x + ndc[0] * half.x, rect.center().y - ndc[1] * half.y)
        };

        // --- callouts
        let mut callouts: Vec<Callout> = Vec::new();
        for info in PARTS {
            if !self.present(info.part) {
                continue;
            }
            let (main, custom) = self.mapping_text(info.part);
            let facing = info.normal.normalize().dot((eye - info.anchor).normalize());
            callouts.push(Callout {
                part: info.part,
                anchor: to_screen(info.anchor),
                visible: facing > 0.06,
                main,
                sub: info.name,
                locked: self.locked(info.part),
                custom,
            });
        }

        // Which part of the model is under the pointer?
        let pointer = resp.hover_pos();
        let mut model_hover = None;
        if let Some(p) = pointer {
            let mut best = 30.0;
            for c in callouts.iter().filter(|c| c.visible) {
                let d = c.anchor.distance(p);
                if d < best {
                    best = d;
                    model_hover = Some(c.part);
                }
            }
        }
        if resp.clicked() {
            self.select(model_hover);
        }

        // --- lay the labels out in two columns, nearest to their anchors
        let cx = rect.center().x;
        for c in &callouts {
            let want = if c.anchor.x < cx { Side::Left } else { Side::Right };
            let st = self.labels.entry(c.part).or_insert(LabelState { side: want, y: c.anchor.y, x: cx, settled: false });
            // A little hysteresis keeps labels from flickering between sides.
            if st.side != want && (c.anchor.x - cx).abs() > 26.0 {
                st.side = want;
            }
        }
        let spacing = 58.0_f32.min((rect.height() - 110.0) / 6.0).max(44.0);
        let mut targets: HashMap<Part, f32> = HashMap::new();
        for side in [Side::Left, Side::Right] {
            let mut column_items: Vec<&Callout> = callouts.iter().filter(|c| self.labels[&c.part].side == side).collect();
            column_items.sort_by(|a, b| a.anchor.y.total_cmp(&b.anchor.y));
            let n = column_items.len();
            if n == 0 {
                continue;
            }
            let top = rect.top() + 74.0;
            let bottom = rect.bottom() - 54.0;
            let mut ys: Vec<f32> = column_items.iter().map(|c| c.anchor.y).collect();
            // spread around the anchors, then push apart
            let mid = ys.iter().sum::<f32>() / n as f32;
            for (i, y) in ys.iter_mut().enumerate() {
                let even = mid + (i as f32 - (n as f32 - 1.0) / 2.0) * spacing;
                *y = *y * 0.35 + even * 0.65;
            }
            for i in 1..n {
                ys[i] = ys[i].max(ys[i - 1] + spacing);
            }
            let overflow = (ys[n - 1] - bottom).max(0.0);
            for y in ys.iter_mut() {
                *y -= overflow;
            }
            let underflow = (top - ys[0]).max(0.0);
            for y in ys.iter_mut() {
                *y += underflow;
            }
            for (c, y) in column_items.iter().zip(ys) {
                targets.insert(c.part, y);
            }
        }
        let ease = 1.0 - (-dt * 11.0).exp();
        for c in &callouts {
            let st = self.labels.get_mut(&c.part).unwrap();
            let tx = if st.side == Side::Left { cx - column } else { cx + column };
            let ty = targets[&c.part];
            if st.settled {
                st.x += (tx - st.x) * ease;
                st.y += (ty - st.y) * ease;
            } else {
                st.x = tx;
                st.y = ty;
                st.settled = true;
            }
        }

        // --- paint: scene first, then lines, then text
        let mut hovered_now = model_hover;
        let hovered_for_scene = self.hovered.or(model_hover);
        let params = FrameParams {
            camera,
            size_px: [rect.width() * ppp, rect.height() * ppp],
            time,
            hovered: hovered_for_scene.map(|p| p as u8).unwrap_or(0),
            selected: self.selected.map(|p| p as u8).unwrap_or(0),
            pressed_mask: self.pressed_mask(),
            body: pack(self.config.colours.mouse),
            accent: pack(self.config.colours.highlight),
            debug_anchors: Vec::new(),
        };
        ui.painter().add(egui_wgpu::Callback::new_paint_callback(rect, SceneCallback { params }));

        let painter = ui.painter().with_clip_rect(rect);
        let pressed = self.pressed_mask();
        let mut clicked_label = None;
        for c in &callouts {
            let st = &self.labels[&c.part];
            let is_sel = self.selected == Some(c.part);
            let is_hot = hovered_for_scene == Some(c.part);
            let is_down = pressed & (1 << (c.part as u8)) != 0;

            let main_color = if is_sel || is_down {
                on_accent()
            } else if c.locked {
                MUTED
            } else if c.custom {
                INK
            } else {
                INK_SOFT
            };
            let main = painter.layout_no_wrap(c.main.clone(), din(17.0), main_color);
            let sub = painter.layout_no_wrap(c.sub.to_string(), sans(11.5), MUTED);
            let w = main.size().x.max(sub.size().x);
            let h = main.size().y + sub.size().y + 1.0;
            let left = if st.side == Side::Left { st.x - w } else { st.x };
            let text_rect = Rect::from_min_size(pos2(left, st.y - main.size().y * 0.5), vec2(w, h));
            let chip = text_rect.expand2(vec2(9.0, 6.0));

            let label_resp = ui.interact(chip, ui.scope_id().with(("callout", c.part as u8)), Sense::click());
            if label_resp.hovered() {
                hovered_now = Some(c.part);
                ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if label_resp.clicked() {
                clicked_label = Some(c.part);
            }
            let is_hot = is_hot || label_resp.hovered();

            // leader line
            let edge_x = if st.side == Side::Left { chip.right() } else { chip.left() };
            let dir = if st.side == Side::Left { 1.0 } else { -1.0 };
            let elbow = pos2(edge_x + dir * 22.0, st.y);
            let strength: f32 = if is_sel || is_hot { 1.0 } else if c.visible { 0.62 } else { 0.22 };
            let line = Stroke::new(if is_sel { 1.6 } else { 1.0 }, INK.gamma_multiply(strength));
            painter.line_segment([pos2(edge_x + dir * 2.0, st.y), elbow], line);
            if c.visible || is_sel || is_hot {
                painter.line_segment([elbow, c.anchor], line);
            } else {
                painter.add(egui::Shape::dashed_line(&[elbow, c.anchor], line, 4.0, 4.0));
            }
            if c.visible {
                painter.circle_filled(c.anchor, 4.6, Color32::WHITE);
                painter.circle_filled(c.anchor, 2.9, if is_sel || is_hot || is_down { accent() } else { INK });
                if is_sel || is_down {
                    painter.circle_stroke(c.anchor, 7.5, Stroke::new(1.2, accent()));
                }
            } else {
                painter.circle_stroke(c.anchor, 3.2, Stroke::new(1.0, INK.gamma_multiply(strength)));
            }

            // text
            let fill = if is_sel || is_down {
                accent()
            } else if is_hot && !c.locked {
                accent_soft()
            } else {
                PANEL.gamma_multiply(0.82)
            };
            painter.rect_filled(chip, CornerRadius::same(7), fill);
            let align = |g: &Arc<egui::Galley>| if st.side == Side::Left { text_rect.right() - g.size().x } else { text_rect.left() };
            painter.galley(pos2(align(&main), text_rect.top()), main.clone(), main_color);
            let sub_color = if is_sel || is_down { on_accent_quiet() } else { MUTED };
            let sub = if is_sel || is_down { painter.layout_no_wrap(c.sub.to_string(), sans(11.5), sub_color) } else { sub };
            painter.galley(pos2(align(&sub), text_rect.top() + main.size().y + 1.0), sub, sub_color);
        }
        if let Some(p) = clicked_label {
            self.select(Some(p));
        }
        self.hovered = hovered_now;
        if model_hover.is_some() && !resp.dragged() {
            ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
        } else if resp.dragged() {
            ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
        }

        // quiet reminder of how to move the model
        painter.text(
            pos2(rect.left() + 26.0, rect.bottom() - 22.0),
            Align2::LEFT_CENTER,
            "Drag to turn the mouse. Scroll to zoom. Double click to reset.",
            sans(11.5),
            MUTED,
        );
        self.update_notice(ui, rect);
    }
}

// ---------------------------------------------------------------- inspector

fn heading(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).font(din(24.0)).color(INK));
}

fn body(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).font(sans(12.5)).color(INK_SOFT));
}

fn section(ui: &mut Ui, text: &str) {
    ui.add_space(10.0);
    ui.label(RichText::new(text).font(sans(11.5)).color(MUTED));
    ui.add_space(1.0);
}

/// A full width, clickable list row.
fn row(ui: &mut Ui, title: &str, detail: Option<&str>, selected: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
    let fill = if selected {
        accent()
    } else if resp.hovered() {
        ROW_HOVER
    } else {
        Color32::TRANSPARENT
    };
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(6), fill);
    p.text(rect.left_center() + vec2(10.0, 0.0), Align2::LEFT_CENTER, title, sans(13.0), if selected { on_accent() } else { INK });
    if let Some(d) = detail {
        p.text(
            rect.right_center() - vec2(10.0, 0.0),
            Align2::RIGHT_CENTER,
            d,
            sans(12.0),
            if selected { on_accent_quiet() } else { MUTED },
        );
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn pill_button(ui: &mut Ui, text: &str, strong: bool) -> egui::Response {
    let galley = ui.painter().layout_no_wrap(text.to_string(), sans(12.5), INK);
    let (rect, resp) = ui.allocate_exact_size(galley.size() + vec2(22.0, 12.0), Sense::click());
    let fill = match (strong, resp.hovered()) {
        (true, false) => accent(),
        (true, true) => accent_soft(),
        (false, false) => Color32::TRANSPARENT,
        (false, true) => ROW_HOVER,
    };
    ui.painter().rect_filled(rect, CornerRadius::same(7), fill);
    if !strong {
        ui.painter().rect_stroke(rect, CornerRadius::same(7), Stroke::new(1.0, HAIR), StrokeKind::Inside);
    }
    let ink = if strong && !resp.hovered() { on_accent() } else { INK };
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, text, sans(12.5), ink);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A row of colour dots to choose from, with a picker for anything else.
fn swatches(ui: &mut Ui, label: &str, presets: &[(&str, [u8; 3])], value: &mut [u8; 3]) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let (r, _) = ui.allocate_exact_size(vec2(72.0, 28.0), Sense::hover());
        ui.painter().text(r.left_center() + vec2(10.0, 0.0), Align2::LEFT_CENTER, label, sans(13.0), INK);
        for (name, rgb) in presets {
            let (r, resp) = ui.allocate_exact_size(vec2(24.0, 28.0), Sense::click());
            let on = value == rgb;
            let radius = if on { 7.0 } else { 9.0 };
            let p = ui.painter();
            if on {
                p.circle_stroke(r.center(), 10.5, Stroke::new(1.6, INK));
            }
            p.circle_filled(r.center(), radius, Color32::from_rgb(rgb[0], rgb[1], rgb[2]));
            p.circle_stroke(r.center(), radius, Stroke::new(1.0, Color32::from_black_alpha(46)));
            if resp.on_hover_text(*name).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                *value = *rgb;
            }
        }
        ui.add_space(4.0);
        ui.color_edit_button_srgb(value).on_hover_text("Pick any color");
    });
}

fn matches(query: &str, text: &str) -> bool {
    query.is_empty() || text.to_lowercase().contains(&query.to_lowercase())
}

impl App {
    fn inspector(&mut self, ui: &mut Ui) {
        let full = ui.max_rect();
        let inner = Rect::from_min_max(full.min + vec2(22.0, 44.0), full.max - vec2(18.0, 16.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| match self.selected {
            None => self.overview(ui),
            Some(part) => self.editor(ui, part),
        });
    }

    fn status_line(&self, ui: &mut Ui) {
        let (dot, text) = match self.snap.link {
            Link::Connected => (GOOD, format!("Connected through the {}", self.snap.via)),
            Link::Asleep => (AMBER, "Paired, but not answering. Wake it or switch it on.".to_string()),
            Link::Searching => (MUTED, "Looking for a mouse".to_string()),
        };
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(8.0, 16.0), Sense::hover());
            ui.painter().circle_filled(r.center(), 4.0, dot);
            ui.label(RichText::new(text).font(sans(12.5)).color(INK_SOFT));
        });
        if let (Link::Connected, Some(b)) = (self.snap.link, self.snap.battery) {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(26.0, 16.0), Sense::hover());
                let shell = Rect::from_center_size(r.center() - vec2(1.0, 0.0), vec2(22.0, 10.0));
                let p = ui.painter();
                p.rect_stroke(shell, CornerRadius::same(3), Stroke::new(1.0, INK_SOFT), StrokeKind::Inside);
                p.rect_filled(
                    Rect::from_min_size(shell.right_center() + vec2(1.0, -2.0), vec2(1.5, 4.0)),
                    CornerRadius::same(1),
                    INK_SOFT,
                );
                let level = shell.shrink(2.0);
                let w = level.width() * (b.percent as f32 / 100.0).clamp(0.05, 1.0);
                let colour = if b.percent <= 15 && !b.charging { WARN } else { INK_SOFT };
                p.rect_filled(Rect::from_min_size(level.min, vec2(w, level.height())), CornerRadius::same(1), colour);
                let text = if b.charging { format!("{}% and charging", b.percent) } else { format!("{}% battery", b.percent) };
                ui.label(RichText::new(text).font(sans(12.5)).color(INK_SOFT));
            });
        }
    }

    fn notices(&mut self, ui: &mut Ui) {
        if let Some(problem) = self.snap.problem.clone() {
            notice(ui, WARN, &problem, None);
        }
        if !self.can_post && self.config.is_customised() {
            let clicked = notice(
                ui,
                WARN,
                "macOS is blocking MX Driver from sending keystrokes, so your buttons won't do anything yet. Allow it under Accessibility.",
                Some("Open Accessibility settings"),
            );
            if clicked {
                actions::request_post_access();
            }
        }
    }

    fn overview(&mut self, ui: &mut Ui) {
        let name = if self.snap.name.is_empty() { "MX Master 4".to_string() } else { self.snap.name.clone() };
        heading(ui, &name);
        self.status_line(ui);
        self.notices(ui);

        let mut pick = None;
        let mut reset = false;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            section(ui, "What each control does");
            for info in PARTS {
                if !self.present(info.part) {
                    continue;
                }
                let (text, _) = self.mapping_text(info.part);
                let r = row(ui, info.name, Some(&text), false);
                if r.hovered() {
                    self.hovered = Some(info.part);
                }
                if r.clicked() {
                    pick = Some(info.part);
                }
            }

            section(ui, "Colors");
            let mut colours = self.config.colours;
            swatches(ui, "Mouse", MOUSE_COLOURS, &mut colours.mouse);
            swatches(ui, "Highlight", HIGHLIGHT_COLOURS, &mut colours.highlight);
            if colours != self.config.colours {
                self.config.colours = colours;
                set_highlight(ui.ctx(), colours.highlight);
                self.colours_dirty = true;
            }

            if login::available() {
                section(ui, "Always on");
                let detail = if self.at_login { "on" } else { "off" };
                if row(ui, "Start at login", Some(detail), self.at_login).clicked() {
                    match login::set(!self.at_login) {
                        Ok(()) => self.at_login = !self.at_login,
                        Err(e) => eprintln!("could not change the login setting: {e}"),
                    }
                }
            }

            ui.add_space(12.0);
            if self.config.is_customised() {
                reset = pill_button(ui, "Reset every control", false).clicked();
                ui.add_space(6.0);
            }
            body(ui, "Close this window and MX Driver keeps working from the menu bar. The mouse can't store your choices itself, so turn on Start at login to have them all the time. Quit with ⌘Q to hand the mouse back.");
            ui.add_space(12.0);
        });
        if let Some(p) = pick {
            self.select(Some(p));
        }
        if reset {
            // the controls go back to stock; the colours are a separate choice
            self.config = Config { colours: self.config.colours, ..Config::default() };
            self.commit();
        }
    }

    fn editor(&mut self, ui: &mut Ui, part: Part) {
        let info = model::info(part);
        if ui
            .add(egui::Label::new(RichText::new("‹  All controls").font(sans(12.5)).color(INK_SOFT)).sense(Sense::click()))
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
        {
            self.select(None);
            return;
        }
        ui.add_space(6.0);
        heading(ui, info.name);
        body(ui, info.about);

        if self.locked(part) {
            section(ui, "Does");
            row(ui, info.native, None, true);
            return;
        }
        self.notices(ui);

        let Some(cid) = info.cid else {
            self.thumb_wheel_editor(ui);
            return;
        };

        let current = self.config.action(cid).clone();
        let mut chosen: Option<Action> = None;

        ui.add_space(8.0);
        ui.add(
            egui::TextEdit::singleline(&mut self.search)
                .hint_text("Search actions and apps")
                .font(sans(13.0))
                .desired_width(f32::INFINITY)
                .margin(vec2(10.0, 7.0)),
        );
        let query = self.search.trim().to_string();

        if self.recording {
            let captured = ui.ctx().input(|i| {
                i.events.iter().find_map(|e| match e {
                    egui::Event::Key { key, pressed: true, modifiers, repeat: false, .. } => Some((*key, *modifiers)),
                    _ => None,
                })
            });
            if let Some((key, mods)) = captured {
                self.recording = false;
                if key != egui::Key::Escape {
                    if let Some(code) = mac_keycode(key) {
                        let mut m = 0;
                        if mods.mac_cmd || mods.command {
                            m |= actions::MOD_CMD;
                        }
                        if mods.shift {
                            m |= actions::MOD_SHIFT;
                        }
                        if mods.alt {
                            m |= actions::MOD_ALT;
                        }
                        if mods.ctrl {
                            m |= actions::MOD_CTRL;
                        }
                        chosen = Some(Action::Key { code, mods: m });
                    }
                }
            }
        }

        let supports_gestures = self.snap.controls.iter().find(|c| c.cid == cid).map(|c| c.raw_xy()).unwrap_or(true);
        let current_is_preset = actions::presets().iter().any(|p| p.action == current);

        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            if query.is_empty() {
                section(ui, "This control");
                if row(ui, info.native, Some("built in"), current == Action::Default).clicked() {
                    chosen = Some(Action::Default);
                }
                if row(ui, "Does nothing", None, current == Action::Disabled).clicked() {
                    chosen = Some(Action::Disabled);
                }
                if supports_gestures
                    && row(ui, "Gestures", Some("hold and move"), current.is_gestures()).clicked()
                    && !current.is_gestures()
                {
                    chosen = Some(actions::default_gestures());
                }
                if let Action::Gestures { .. } = &current {
                    if let Some(edited) = gesture_editor(ui, &current) {
                        chosen = Some(edited);
                    }
                }

                section(ui, "Your own");
                let custom_key = match &current {
                    Action::Key { code, mods } if !current_is_preset => Some(actions::shortcut_text(*code, *mods)),
                    _ => None,
                };
                let title = if self.recording { "Press the shortcut now" } else { "Keyboard shortcut" };
                let detail = if self.recording { Some("Esc cancels") } else { custom_key.as_deref().or(Some("record")) };
                if row(ui, title, detail, custom_key.is_some() || self.recording).clicked() {
                    self.recording = !self.recording;
                }
                let app_detail = match &current {
                    Action::OpenApp { path } => Some(actions::app_name(path)),
                    _ => None,
                };
                if row(ui, "Open an app", app_detail.as_deref().or(Some("choose")), app_detail.is_some()).clicked() {
                    self.browsing_apps = !self.browsing_apps;
                }
            }

            if self.browsing_apps || !query.is_empty() {
                let apps = self.apps.get_or_insert_with(installed_apps);
                let hits: Vec<&(String, String)> = apps.iter().filter(|(n, _)| matches(&query, n)).collect();
                if !hits.is_empty() {
                    section(ui, "Apps");
                    for (name, path) in hits.into_iter().take(if query.is_empty() { 400 } else { 12 }) {
                        let on = matches!(&current, Action::OpenApp { path: p } if p == path);
                        if row(ui, name, None, on).clicked() {
                            chosen = Some(Action::OpenApp { path: path.clone() });
                        }
                    }
                }
            }

            let mut group = "";
            for p in actions::presets() {
                if !matches(&query, p.name) && !matches(&query, p.group) {
                    continue;
                }
                if p.group != group {
                    group = p.group;
                    section(ui, group);
                }
                let detail = match &p.action {
                    Action::Key { code, mods } => Some(actions::shortcut_text(*code, *mods)),
                    _ => None,
                };
                if row(ui, p.name, detail.as_deref(), p.action == current).clicked() {
                    chosen = Some(p.action.clone());
                }
            }
            ui.add_space(12.0);
        });

        if let Some(a) = chosen {
            if matches!(a, Action::OpenApp { .. }) {
                self.browsing_apps = false;
                self.search.clear();
            }
            self.config.set_action(cid, a);
            self.commit();
        }
    }

    fn thumb_wheel_editor(&mut self, ui: &mut Ui) {
        section(ui, "Rolling it controls");
        let mut chosen = None;
        for mode in ThumbWheelMode::ALL {
            let detail = if mode == ThumbWheelMode::Scroll { Some("built in") } else { None };
            if row(ui, mode.label(), detail, self.config.thumb_wheel == mode).clicked() {
                chosen = Some(mode);
            }
        }
        ui.add_space(8.0);
        body(ui, self.config.thumb_wheel.hint());
        if let Some(m) = chosen {
            self.config.thumb_wheel = m;
            self.commit();
        }
    }
}

/// Returns true when the notice's button was clicked.
fn notice(ui: &mut Ui, colour: Color32, text: &str, button: Option<&str>) -> bool {
    let mut clicked = false;
    ui.add_space(8.0);
    egui::Frame::new()
        .fill(Color32::WHITE)
        .stroke(Stroke::new(1.0, HAIR))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(egui::Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(8.0, 16.0), Sense::hover());
                ui.painter().circle_filled(r.center(), 4.0, colour);
                ui.vertical(|ui| {
                    ui.label(RichText::new(text).font(sans(12.5)).color(INK));
                    if let Some(b) = button {
                        ui.add_space(4.0);
                        clicked = pill_button(ui, b, true).clicked();
                    }
                });
            });
        });
    clicked
}

fn gesture_editor(ui: &mut Ui, current: &Action) -> Option<Action> {
    let Action::Gestures { tap, up, down, left, right } = current else { return None };
    let mut slots = [
        ("Click", (**tap).clone()),
        ("Move up", (**up).clone()),
        ("Move down", (**down).clone()),
        ("Move left", (**left).clone()),
        ("Move right", (**right).clone()),
    ];
    let mut changed = false;
    egui::Frame::new().inner_margin(egui::Margin { left: 10, right: 4, top: 4, bottom: 6 }).show(ui, |ui| {
        for (name, action) in slots.iter_mut() {
            ui.horizontal(|ui| {
                ui.add_sized(vec2(78.0, 22.0), egui::Label::new(RichText::new(*name).font(sans(12.5)).color(INK_SOFT)));
                egui::ComboBox::from_id_salt(("gesture", *name))
                    .width(ui.available_width() - 8.0)
                    .selected_text(RichText::new(action.label()).font(sans(12.5)))
                    .show_ui(ui, |ui| {
                        if ui.selectable_label(*action == Action::Disabled, "Does nothing").clicked() {
                            *action = Action::Disabled;
                            changed = true;
                        }
                        for p in actions::presets() {
                            if ui.selectable_label(p.action == *action, p.name).clicked() {
                                *action = p.action.clone();
                                changed = true;
                            }
                        }
                    });
            });
        }
    });
    if !changed {
        return None;
    }
    let [t, u, d, l, r] = slots.map(|(_, a)| Box::new(a));
    Some(Action::Gestures { tap: t, up: u, down: d, left: l, right: r })
}

fn installed_apps() -> Vec<(String, String)> {
    let home = std::env::var("HOME").unwrap_or_default();
    let roots = [
        "/Applications".to_string(),
        "/Applications/Utilities".to_string(),
        "/System/Applications".to_string(),
        "/System/Applications/Utilities".to_string(),
        format!("{home}/Applications"),
    ];
    let mut out: Vec<(String, String)> = Vec::new();
    for root in roots {
        let Ok(entries) = std::fs::read_dir(&root) else { continue };
        for e in entries.flatten() {
            let path = e.path();
            if path.extension().and_then(|x| x.to_str()) == Some("app") {
                let p = path.to_string_lossy().to_string();
                out.push((actions::app_name(&p), p));
            }
        }
    }
    out.sort_by_key(|(n, _)| n.to_lowercase());
    out.dedup_by(|a, b| a.0 == b.0);
    out
}

fn mac_keycode(key: egui::Key) -> Option<u16> {
    use egui::Key::*;
    Some(match key {
        A => 0, S => 1, D => 2, F => 3, H => 4, G => 5, Z => 6, X => 7, C => 8, V => 9, B => 11, Q => 12,
        W => 13, E => 14, R => 15, Y => 16, T => 17, Num1 => 18, Num2 => 19, Num3 => 20, Num4 => 21,
        Num6 => 22, Num5 => 23, Equals | Plus => 24, Num9 => 25, Num7 => 26, Minus => 27, Num8 => 28,
        Num0 => 29, CloseBracket => 30, O => 31, U => 32, OpenBracket => 33, I => 34, P => 35, Enter => 36,
        L => 37, J => 38, Quote => 39, K => 40, Semicolon | Colon => 41, Backslash | Pipe => 42, Comma => 43,
        Slash | Questionmark => 44, N => 45, M => 46, Period => 47, Tab => 48, Space => 49, Backtick => 50,
        Backspace => 51, Escape => 53, F5 => 96, F6 => 97, F7 => 98, F3 => 99, F8 => 100, F9 => 101,
        F11 => 103, F10 => 109, F12 => 111, Home => 115, PageUp => 116, Delete => 117, F4 => 118, End => 119,
        F2 => 120, PageDown => 121, F1 => 122, ArrowLeft => 123, ArrowRight => 124, ArrowDown => 125,
        ArrowUp => 126,
        _ => return None,
    })
}
