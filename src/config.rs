//! Button assignments, saved as JSON in Application Support.

use crate::actions::Action;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "snake_case")]
pub enum ThumbWheelMode {
    /// Horizontal scrolling, handled by the mouse itself.
    #[default]
    Scroll,
    Volume,
    Zoom,
    Tabs,
    Brightness,
}

impl ThumbWheelMode {
    pub const ALL: [ThumbWheelMode; 5] = [
        ThumbWheelMode::Scroll,
        ThumbWheelMode::Volume,
        ThumbWheelMode::Zoom,
        ThumbWheelMode::Tabs,
        ThumbWheelMode::Brightness,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ThumbWheelMode::Scroll => "Scroll sideways",
            ThumbWheelMode::Volume => "Volume",
            ThumbWheelMode::Zoom => "Zoom",
            ThumbWheelMode::Tabs => "Switch tabs",
            ThumbWheelMode::Brightness => "Screen brightness",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            ThumbWheelMode::Scroll => "The mouse scrolls left and right on its own.",
            ThumbWheelMode::Volume => "Roll forward to turn the sound up, back to turn it down.",
            ThumbWheelMode::Zoom => "Roll to zoom in and out, the same as ⌘ plus and ⌘ minus.",
            ThumbWheelMode::Tabs => "Roll to move through tabs with ⌃ Tab.",
            ThumbWheelMode::Brightness => "Roll to brighten or dim the display.",
        }
    }

    /// Actions for one step forward and one step back.
    pub fn steps(self) -> Option<(Action, Action)> {
        use crate::actions::{MOD_CMD, MOD_CTRL, MOD_SHIFT};
        Some(match self {
            ThumbWheelMode::Scroll => return None,
            ThumbWheelMode::Volume => (Action::Media { key: 0 }, Action::Media { key: 1 }),
            ThumbWheelMode::Zoom => (Action::Key { code: 24, mods: MOD_CMD }, Action::Key { code: 27, mods: MOD_CMD }),
            ThumbWheelMode::Tabs => {
                (Action::Key { code: 48, mods: MOD_CTRL }, Action::Key { code: 48, mods: MOD_CTRL | MOD_SHIFT })
            }
            ThumbWheelMode::Brightness => (Action::Media { key: 2 }, Action::Media { key: 3 }),
        })
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "snake_case")]
pub enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}

/// How the mouse is drawn. Each colour is [red, green, blue].
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(default)]
pub struct Colours {
    /// The shell of the mouse.
    pub mouse: [u8; 3],
    /// Marks the control being edited or pressed.
    pub highlight: [u8; 3],
}

impl Default for Colours {
    fn default() -> Self {
        Self { mouse: [0x3c, 0x3d, 0x3f], highlight: [0xff, 0xc8, 0x1f] }
    }
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
pub struct Config {
    /// Keyed by HID++ control id in hex, e.g. "0x0053".
    #[serde(default)]
    pub buttons: BTreeMap<String, Action>,
    #[serde(default)]
    pub thumb_wheel: ThumbWheelMode,
    #[serde(default, rename = "colors")]
    pub colours: Colours,
    #[serde(default)]
    pub appearance: Appearance,
}

fn key(cid: u16) -> String {
    format!("0x{cid:04x}")
}

impl Config {
    pub fn path() -> PathBuf {
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
        home.join("Library/Application Support/MX Driver/config.json")
    }

    pub fn load() -> Self {
        std::fs::read_to_string(Self::path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> std::io::Result<()> {
        let path = Self::path();
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let json = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, json)?;
        std::fs::rename(tmp, path)
    }

    pub fn action(&self, cid: u16) -> &Action {
        static DEFAULT: Action = Action::Default;
        self.buttons.get(&key(cid)).unwrap_or(&DEFAULT)
    }

    pub fn set_action(&mut self, cid: u16, action: Action) {
        if action == Action::Default {
            self.buttons.remove(&key(cid));
        } else {
            self.buttons.insert(key(cid), action);
        }
    }

    pub fn is_customised(&self) -> bool {
        !self.buttons.is_empty() || self.thumb_wheel != ThumbWheelMode::Scroll
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions::{self, MOD_CMD};

    #[test]
    fn every_kind_of_mapping_survives_being_saved_and_loaded() {
        let mut config = Config { thumb_wheel: ThumbWheelMode::Zoom, ..Config::default() };
        config.colours.mouse = [1, 2, 3];
        let mut actions: Vec<Action> = actions::presets().iter().map(|p| p.action.clone()).collect();
        actions.push(Action::Disabled);
        actions.push(actions::default_gestures());
        actions.push(Action::Key { code: 40, mods: MOD_CMD });
        for (i, action) in actions.into_iter().enumerate() {
            config.set_action(0x1000 + i as u16, action);
        }
        let json = serde_json::to_string_pretty(&config).unwrap();
        assert_eq!(serde_json::from_str::<Config>(&json).unwrap(), config);
    }

    #[test]
    fn the_saved_file_keeps_its_shape() {
        let mut config = Config::default();
        config.set_action(0x0053, Action::Key { code: 8, mods: MOD_CMD });
        let json = serde_json::to_value(&config).unwrap();
        assert_eq!(json["buttons"]["0x0053"], serde_json::json!({ "type": "key", "code": 8, "mods": 1 }));
        assert_eq!(json["thumb_wheel"], "scroll");
        assert_eq!(json["colors"]["highlight"], serde_json::json!([255, 200, 31]));
        assert_eq!(json["appearance"], "system");
    }

    #[test]
    fn a_file_from_before_colors_existed_still_loads() {
        let old = r#"{ "buttons": { "0x00c3": { "type": "dock", "what": "mission_control" } }, "thumb_wheel": "volume" }"#;
        let config: Config = serde_json::from_str(old).unwrap();
        assert_eq!(config.action(0x00c3).label(), "Mission Control");
        assert_eq!(config.thumb_wheel, ThumbWheelMode::Volume);
        assert_eq!(config.colours, Colours::default());
        assert_eq!(config.appearance, Appearance::System);
        assert_eq!(serde_json::from_str::<Config>("{}").unwrap(), Config::default());
    }

    #[test]
    fn appearance_round_trips_without_customising_controls() {
        for appearance in [Appearance::System, Appearance::Light, Appearance::Dark] {
            let config = Config { appearance, ..Config::default() };
            let json = serde_json::to_string(&config).unwrap();
            assert_eq!(serde_json::from_str::<Config>(&json).unwrap(), config);
            assert!(!config.is_customised());
        }
    }

    #[test]
    fn an_unset_button_is_left_to_the_mouse() {
        let mut config = Config::default();
        assert_eq!(*config.action(0x0053), Action::Default);
        assert!(!config.is_customised());
        config.set_action(0x0053, Action::Disabled);
        assert!(config.is_customised());
        config.set_action(0x0053, Action::Default);
        assert!(config.buttons.is_empty());
    }

    #[test]
    fn preset_names_are_unique() {
        let mut names: Vec<&str> = actions::presets().iter().map(|p| p.name).collect();
        names.sort();
        let before = names.len();
        names.dedup();
        assert_eq!(names.len(), before);
        for p in actions::presets() {
            assert_eq!(p.action.label(), p.name, "a preset is shown by its own name");
        }
    }
}
