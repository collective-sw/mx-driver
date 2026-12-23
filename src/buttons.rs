//! The button logic, kept free of any hardware or system calls so it can be
//! tested: what to ask of the mouse for a given set of choices, what its
//! reports mean, and which actions follow from them.

use crate::actions::{self, Action};
use crate::config::Config;
use crate::hidpp::{Control, Report, Reporting};
use std::collections::HashMap;

/// How far the pointer has to travel, with a gesture button held, to count as a move.
pub const GESTURE_TRAVEL: i32 = 55;
/// Thumb wheel travel that makes one step of volume, zoom and the like.
pub const THUMB_STEP: i32 = 12;

/// Where actions end up. The app posts real events; tests keep a record.
pub trait Performer {
    fn press(&mut self, action: &Action);
    fn release(&mut self, action: &Action);
    fn tap(&mut self, action: &Action);
}

/// Carries actions out on this Mac.
pub struct System;

impl Performer for System {
    fn press(&mut self, action: &Action) {
        actions::press(action);
    }
    fn release(&mut self, action: &Action) {
        actions::release(action);
    }
    fn tap(&mut self, action: &Action) {
        actions::tap(action);
    }
}

/// What every control should be told for the user's current choices.
/// Buttons the mouse keeps for itself (left and right) are never diverted.
pub fn plan(controls: &[Control], config: &Config) -> Vec<(u16, Reporting)> {
    controls
        .iter()
        .filter(|c| !c.is_virtual() && (c.divertable() || c.analytics()))
        .map(|c| {
            let action = config.action(c.cid);
            let divert = c.divertable() && *action != Action::Default;
            (
                c.cid,
                Reporting {
                    divert,
                    raw_xy: divert && action.is_gestures() && c.raw_xy(),
                    watch: !divert && c.analytics(),
                },
            )
        })
        .collect()
}

/// The diverted buttons held down, from a "diverted buttons" report.
pub fn diverted_cids(r: &Report) -> Vec<u16> {
    (0..4).map(|i| u16::from_be_bytes([r[4 + i * 2], r[5 + i * 2]])).filter(|cid| *cid != 0).collect()
}

/// The controls named in a report about buttons the mouse still handles
/// itself. Each entry is a control id followed by one byte of detail.
pub fn watched_cids(r: &Report) -> Vec<u16> {
    (0..5).map(|i| u16::from_be_bytes([r[4 + i * 3], r[5 + i * 3]])).filter(|cid| *cid != 0).collect()
}

struct Gesture {
    cid: u16,
    x: i32,
    y: i32,
    fired: bool,
}

/// Follows the diverted buttons and turns what they do into actions.
#[derive(Default)]
pub struct Buttons {
    pressed: Vec<u16>,
    held: HashMap<u16, Action>,
    gesture: Option<Gesture>,
    wheel_acc: i32,
}

fn does_something(action: &Action) -> bool {
    !matches!(action, Action::Default | Action::Disabled)
}

impl Buttons {
    pub fn pressed(&self) -> &[u16] {
        &self.pressed
    }

    /// The mouse reported which diverted buttons are down now.
    pub fn report(&mut self, now: Vec<u16>, config: &Config, out: &mut dyn Performer) {
        let before = std::mem::take(&mut self.pressed);
        for cid in now.iter().filter(|c| !before.contains(c)) {
            self.press(*cid, config, out);
        }
        for cid in before.iter().filter(|c| !now.contains(c)) {
            self.release(*cid, out);
        }
        self.pressed = now;
    }

    fn press(&mut self, cid: u16, config: &Config, out: &mut dyn Performer) {
        let action = config.action(cid).clone();
        if action.is_gestures() {
            self.gesture = Some(Gesture { cid, x: 0, y: 0, fired: false });
        } else if does_something(&action) {
            out.press(&action);
        }
        self.held.insert(cid, action);
    }

    fn release(&mut self, cid: u16, out: &mut dyn Performer) {
        let Some(action) = self.held.remove(&cid) else { return };
        if let Action::Gestures { tap, .. } = &action {
            if let Some(g) = self.gesture.take_if(|g| g.cid == cid) {
                if !g.fired && does_something(tap) {
                    out.tap(tap);
                }
            }
        } else if does_something(&action) {
            out.release(&action);
        }
    }

    /// The pointer moved while a gesture button was held.
    pub fn moved(&mut self, dx: i32, dy: i32, config: &Config, out: &mut dyn Performer) {
        let Some(g) = self.gesture.as_mut() else { return };
        if g.fired {
            return;
        }
        g.x += dx;
        g.y += dy;
        if g.x.abs().max(g.y.abs()) < GESTURE_TRAVEL {
            return;
        }
        g.fired = true;
        if let Action::Gestures { up, down, left, right, .. } = config.action(g.cid) {
            let chosen = if g.x.abs() > g.y.abs() {
                if g.x > 0 { right } else { left }
            } else if g.y > 0 {
                down
            } else {
                up
            };
            if does_something(chosen) {
                out.tap(chosen);
            }
        }
    }

    /// The diverted thumb wheel turned.
    pub fn rolled(&mut self, rotation: i32, config: &Config, out: &mut dyn Performer) {
        let Some((forward, backward)) = config.thumb_wheel.steps() else { return };
        // A change of direction should register straight away.
        if (rotation > 0) != (self.wheel_acc > 0) {
            self.wheel_acc = 0;
        }
        self.wheel_acc += rotation;
        while self.wheel_acc.abs() >= THUMB_STEP {
            if self.wheel_acc > 0 {
                out.tap(&forward);
                self.wheel_acc -= THUMB_STEP;
            } else {
                out.tap(&backward);
                self.wheel_acc += THUMB_STEP;
            }
        }
    }

    pub fn reset_wheel(&mut self) {
        self.wheel_acc = 0;
    }

    /// Let go of everything, for when the mouse drops off or we stop.
    pub fn release_all(&mut self, out: &mut dyn Performer) {
        for (_, action) in self.held.drain() {
            if does_something(&action) && !action.is_gestures() {
                out.release(&action);
            }
        }
        self.pressed.clear();
        self.gesture = None;
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::actions::{DockAction, MOD_CMD, MOD_CTRL, MOD_SHIFT};
    use crate::config::ThumbWheelMode;
    use crate::model::PARTS;

    /// The control table of an MX Master 4, copied from what `--probe` prints.
    pub fn mx_master_4() -> Vec<Control> {
        let c = |cid, tid, flags, group, gmask, extra| Control { cid, tid, flags, pos: 0, group, gmask, extra };
        vec![
            c(0x0050, 0x0038, 0x01, 1, 0x00, 0x04), // left
            c(0x0051, 0x0039, 0x01, 1, 0x00, 0x04), // right
            c(0x0052, 0x003a, 0x31, 2, 0x03, 0x05), // wheel button
            c(0x0053, 0x003c, 0x31, 2, 0x03, 0x05), // back
            c(0x0056, 0x003e, 0x31, 2, 0x03, 0x05), // forward
            c(0x00c3, 0x009c, 0x31, 2, 0x03, 0x05), // gesture
            c(0x00c4, 0x009d, 0x31, 2, 0x03, 0x05), // mode shift
            c(0x01a0, 0x0109, 0x31, 2, 0x03, 0x05), // haptic panel
            c(0x00d7, 0x00b4, 0xa0, 3, 0x00, 0x03), // virtual gesture control
        ]
    }

    /// Every button the user can give a new job.
    pub const REMAPPABLE: [u16; 6] = [0x0052, 0x0053, 0x0056, 0x00c3, 0x00c4, 0x01a0];
    const KEPT_BY_THE_MOUSE: [u16; 2] = [0x0050, 0x0051];

    #[derive(Default)]
    struct Log(Vec<String>);

    impl Performer for Log {
        fn press(&mut self, a: &Action) {
            self.0.push(format!("press {}", a.label()));
        }
        fn release(&mut self, a: &Action) {
            self.0.push(format!("release {}", a.label()));
        }
        fn tap(&mut self, a: &Action) {
            self.0.push(format!("tap {}", a.label()));
        }
    }

    fn report_of(cids: &[u16]) -> Report {
        let mut r = [0u8; 20];
        for (i, cid) in cids.iter().enumerate() {
            r[4 + i * 2..6 + i * 2].copy_from_slice(&cid.to_be_bytes());
        }
        r
    }

    fn config_with(cid: u16, action: Action) -> Config {
        let mut config = Config::default();
        config.set_action(cid, action);
        config
    }

    fn reporting(plan: &[(u16, Reporting)], cid: u16) -> Option<Reporting> {
        plan.iter().find(|(c, _)| *c == cid).map(|(_, r)| *r)
    }

    /// Press the button and let go, the way the mouse reports it.
    fn click(cid: u16, config: &Config) -> Vec<String> {
        let mut buttons = Buttons::default();
        let mut log = Log::default();
        buttons.report(diverted_cids(&report_of(&[cid])), config, &mut log);
        assert_eq!(buttons.pressed(), &[cid]);
        buttons.report(diverted_cids(&report_of(&[])), config, &mut log);
        assert!(buttons.pressed().is_empty());
        log.0
    }

    fn pressed_then_released(action: &Action) -> Vec<String> {
        vec![format!("press {}", action.label()), format!("release {}", action.label())]
    }

    fn gestures() -> Action {
        Action::Gestures {
            tap: Box::new(Action::Key { code: 0, mods: MOD_CMD }),
            up: Box::new(Action::Key { code: 126, mods: MOD_CTRL }),
            down: Box::new(Action::Key { code: 125, mods: MOD_CTRL }),
            left: Box::new(Action::Key { code: 123, mods: MOD_CTRL }),
            right: Box::new(Action::Key { code: 124, mods: MOD_CTRL }),
        }
    }

    #[test]
    fn the_model_shows_every_control_the_mouse_reports() {
        for c in mx_master_4().iter().filter(|c| !c.is_virtual()) {
            assert!(PARTS.iter().any(|p| p.cid == Some(c.cid)), "no part on the model for {:#06x}", c.cid);
        }
        for p in PARTS.iter().filter_map(|p| p.cid) {
            assert!(mx_master_4().iter().any(|c| c.cid == p), "the model has {p:#06x}, the mouse does not");
        }
    }

    #[test]
    fn nothing_is_diverted_until_the_user_changes_something() {
        let plan = plan(&mx_master_4(), &Config::default());
        assert!(plan.iter().all(|(_, r)| !r.divert && !r.raw_xy));
    }

    #[test]
    fn untouched_buttons_are_watched_so_the_window_can_show_presses() {
        let plan = plan(&mx_master_4(), &Config::default());
        for cid in REMAPPABLE.iter().chain(&KEPT_BY_THE_MOUSE) {
            assert!(reporting(&plan, *cid).unwrap().watch, "{cid:#06x} should be watched");
        }
    }

    #[test]
    fn left_and_right_are_never_taken_from_the_mouse() {
        let mut config = Config::default();
        for cid in [0x0050, 0x0051, 0x00d7] {
            config.set_action(cid, Action::Disabled);
        }
        let plan = plan(&mx_master_4(), &config);
        for cid in KEPT_BY_THE_MOUSE {
            assert_eq!(reporting(&plan, cid), Some(Reporting { divert: false, raw_xy: false, watch: true }));
        }
        assert_eq!(reporting(&plan, 0x00d7), None, "the virtual control is left alone");
    }

    #[test]
    fn every_remappable_button_can_take_every_preset() {
        assert!(actions::presets().len() > 30);
        for cid in REMAPPABLE {
            for preset in actions::presets() {
                let config = config_with(cid, preset.action.clone());

                // the mouse is told to hand over this button and no other
                let plan = plan(&mx_master_4(), &config);
                for other in REMAPPABLE {
                    let r = reporting(&plan, other).unwrap();
                    assert_eq!(r.divert, other == cid, "{} on {cid:#06x}, checking {other:#06x}", preset.name);
                    assert_eq!(r.watch, other != cid);
                }

                // pressing and letting go runs the chosen action, once
                assert_eq!(click(cid, &config), pressed_then_released(&preset.action), "{} on {cid:#06x}", preset.name);
            }
        }
    }

    #[test]
    fn every_remappable_button_can_take_a_custom_shortcut_or_an_app() {
        let own = [
            Action::Key { code: 40, mods: MOD_CMD | MOD_SHIFT },
            Action::Key { code: 96, mods: 0 },
            Action::OpenApp { path: "/System/Applications/Calculator.app".into() },
        ];
        for cid in REMAPPABLE {
            for action in &own {
                let config = config_with(cid, action.clone());
                assert!(reporting(&plan(&mx_master_4(), &config), cid).unwrap().divert);
                assert_eq!(click(cid, &config), pressed_then_released(action));
            }
        }
    }

    #[test]
    fn a_button_set_to_do_nothing_is_taken_over_and_stays_silent() {
        for cid in REMAPPABLE {
            let config = config_with(cid, Action::Disabled);
            assert!(reporting(&plan(&mx_master_4(), &config), cid).unwrap().divert);
            assert!(click(cid, &config).is_empty());
        }
    }

    #[test]
    fn setting_a_button_back_to_built_in_hands_it_back() {
        for cid in REMAPPABLE {
            let mut config = config_with(cid, Action::Dock { what: DockAction::MissionControl });
            config.set_action(cid, Action::Default);
            let r = reporting(&plan(&mx_master_4(), &config), cid).unwrap();
            assert_eq!(r, Reporting { divert: false, raw_xy: false, watch: true });
            assert!(!config.is_customised());
        }
    }

    #[test]
    fn all_buttons_can_be_remapped_at_once() {
        let presets = actions::presets();
        let mut config = Config::default();
        for (i, cid) in REMAPPABLE.iter().enumerate() {
            config.set_action(*cid, presets[i * 5].action.clone());
        }
        let plan = plan(&mx_master_4(), &config);
        assert!(REMAPPABLE.iter().all(|cid| reporting(&plan, *cid).unwrap().divert));
        for (i, cid) in REMAPPABLE.iter().enumerate() {
            assert_eq!(click(*cid, &config), pressed_then_released(&presets[i * 5].action));
        }
    }

    #[test]
    fn two_buttons_held_together_are_tracked_separately() {
        let (copy, paste) = (Action::Key { code: 8, mods: MOD_CMD }, Action::Key { code: 9, mods: MOD_CMD });
        let mut config = config_with(0x0053, copy.clone());
        config.set_action(0x0056, paste.clone());
        let mut buttons = Buttons::default();
        let mut log = Log::default();
        buttons.report(vec![0x0053], &config, &mut log);
        buttons.report(vec![0x0053, 0x0056], &config, &mut log);
        buttons.report(vec![0x0056], &config, &mut log);
        buttons.report(vec![], &config, &mut log);
        assert_eq!(log.0, ["press Copy", "press Paste", "release Copy", "release Paste"]);
    }

    #[test]
    fn a_repeated_report_does_not_press_twice() {
        let config = config_with(0x0053, Action::Key { code: 8, mods: MOD_CMD });
        let mut buttons = Buttons::default();
        let mut log = Log::default();
        buttons.report(vec![0x0053], &config, &mut log);
        buttons.report(vec![0x0053], &config, &mut log);
        assert_eq!(log.0, ["press Copy"]);
    }

    #[test]
    fn a_button_released_after_its_mapping_changed_releases_what_it_pressed() {
        let config = config_with(0x0053, Action::Key { code: 8, mods: MOD_CMD });
        let changed = config_with(0x0053, Action::Key { code: 9, mods: MOD_CMD });
        let mut buttons = Buttons::default();
        let mut log = Log::default();
        buttons.report(vec![0x0053], &config, &mut log);
        buttons.report(vec![], &changed, &mut log);
        assert_eq!(log.0, ["press Copy", "release Copy"]);
    }

    #[test]
    fn dropping_the_connection_releases_what_was_held() {
        let config = config_with(0x0053, Action::Key { code: 8, mods: MOD_CMD });
        let mut buttons = Buttons::default();
        let mut log = Log::default();
        buttons.report(vec![0x0053], &config, &mut log);
        buttons.release_all(&mut log);
        assert_eq!(log.0, ["press Copy", "release Copy"]);
        assert!(buttons.pressed().is_empty());
    }

    #[test]
    fn gestures_ask_for_pointer_movement_on_every_remappable_button() {
        for cid in REMAPPABLE {
            let config = config_with(cid, gestures());
            let r = reporting(&plan(&mx_master_4(), &config), cid).unwrap();
            assert_eq!(r, Reporting { divert: true, raw_xy: true, watch: false });
        }
    }

    #[test]
    fn a_gesture_click_without_movement_runs_the_tap_action() {
        for cid in REMAPPABLE {
            let config = config_with(cid, gestures());
            let mut buttons = Buttons::default();
            let mut log = Log::default();
            buttons.report(vec![cid], &config, &mut log);
            buttons.moved(5, -4, &config, &mut log);
            buttons.report(vec![], &config, &mut log);
            assert_eq!(log.0, ["tap Select all"]);
        }
    }

    #[test]
    fn a_gesture_fires_once_in_the_direction_moved() {
        let Action::Gestures { up, down, left, right, .. } = gestures() else { unreachable!() };
        let cases = [((0, -80), up), ((0, 80), down), ((-80, 0), left), ((80, 0), right)];
        for ((dx, dy), expected) in cases {
            let config = config_with(0x00c3, gestures());
            let mut buttons = Buttons::default();
            let mut log = Log::default();
            buttons.report(vec![0x00c3], &config, &mut log);
            // arrives in small steps, and keeps coming after the gesture has fired
            for _ in 0..8 {
                buttons.moved(dx / 4, dy / 4, &config, &mut log);
            }
            buttons.report(vec![], &config, &mut log);
            assert_eq!(log.0, [format!("tap {}", expected.label())], "moving by ({dx}, {dy})");
        }
    }

    #[test]
    fn movement_without_a_gesture_button_held_does_nothing() {
        let config = config_with(0x00c3, gestures());
        let mut buttons = Buttons::default();
        let mut log = Log::default();
        buttons.moved(500, 0, &config, &mut log);
        assert!(log.0.is_empty());
    }

    #[test]
    fn the_thumb_wheel_steps_in_both_directions_in_every_mode() {
        for mode in ThumbWheelMode::ALL {
            let config = Config { thumb_wheel: mode, ..Config::default() };
            let mut buttons = Buttons::default();
            let mut log = Log::default();
            buttons.rolled(THUMB_STEP * 2, &config, &mut log);
            buttons.rolled(-THUMB_STEP, &config, &mut log);
            match mode.steps() {
                None => assert!(log.0.is_empty(), "plain scrolling is left to the mouse"),
                Some((fwd, back)) => {
                    let (f, b) = (format!("tap {}", fwd.label()), format!("tap {}", back.label()));
                    assert_eq!(log.0, [f.clone(), f, b], "{mode:?}");
                }
            }
        }
    }

    #[test]
    fn small_thumb_wheel_movements_add_up_to_a_step() {
        let config = Config { thumb_wheel: ThumbWheelMode::Volume, ..Config::default() };
        let mut buttons = Buttons::default();
        let mut log = Log::default();
        for _ in 0..THUMB_STEP - 1 {
            buttons.rolled(1, &config, &mut log);
        }
        assert!(log.0.is_empty());
        buttons.rolled(1, &config, &mut log);
        assert_eq!(log.0, ["tap Volume up"]);
    }

    #[test]
    fn reports_from_the_mouse_are_decoded() {
        assert_eq!(diverted_cids(&report_of(&[0x0053, 0x01a0])), [0x0053, 0x01a0]);
        assert!(diverted_cids(&report_of(&[])).is_empty());

        let mut r = [0u8; 20];
        r[4..7].copy_from_slice(&[0x00, 0xc4, 0x01]);
        r[7..10].copy_from_slice(&[0x00, 0x50, 0x00]);
        assert_eq!(watched_cids(&r), [0x00c4, 0x0050]);
    }

    #[test]
    fn requests_only_touch_what_a_control_supports() {
        use crate::hidpp::{decode_reporting, reporting_request};
        let table = mx_master_4();
        let control = |cid| *table.iter().find(|c| c.cid == cid).unwrap();
        let on = Reporting { divert: true, raw_xy: true, watch: false };
        let off = Reporting { divert: false, raw_xy: false, watch: true };

        // back button: divert and pointer movement on, watching off
        assert_eq!(reporting_request(&control(0x0053), on), [0x00, 0x53, 0x33, 0, 0, 0x02]);
        // and handed back, watched instead
        assert_eq!(reporting_request(&control(0x0053), off), [0x00, 0x53, 0x22, 0, 0, 0x03]);
        // left button: the divert bits are never sent
        assert_eq!(reporting_request(&control(0x0050), off), [0x00, 0x50, 0x00, 0, 0, 0x03]);
        assert_eq!(reporting_request(&control(0x0050), on), [0x00, 0x50, 0x00, 0, 0, 0x02]);

        let answer = [0x00, 0x53, 0x11, 0, 0, 0x01, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        assert_eq!(decode_reporting(&answer), Reporting { divert: true, raw_xy: true, watch: true });
        assert_eq!(decode_reporting(&[0u8; 16]), Reporting::default());
    }

    #[test]
    fn shortcut_names_read_the_way_macos_writes_them() {
        assert_eq!(Action::Key { code: 40, mods: MOD_CMD | MOD_SHIFT }.label(), "⇧⌘ K");
        assert_eq!(Action::Key { code: 96, mods: 0 }.label(), "F5");
        assert_eq!(Action::Disabled.label(), "Does nothing");
        assert_eq!(Action::OpenApp { path: "/System/Applications/Calculator.app".into() }.label(), "Open Calculator");
    }
}
