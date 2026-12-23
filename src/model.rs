//! The physical controls of the MX Master 4 and where they sit on the 3D model.
//! Positions are in centimetres: +X is the thumb side, +Y up, +Z the front.

use glam::{Vec3, vec3};

/// Part numbers are shared with the shader (see the `P_*` constants there).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[repr(u8)]
pub enum Part {
    Left = 1,
    Right = 2,
    Middle = 3,
    ModeShift = 4,
    ThumbWheel = 5,
    Back = 6,
    Forward = 7,
    Gesture = 8,
    Haptic = 9,
}

pub struct PartInfo {
    pub part: Part,
    /// HID++ control id, when the part is a button the mouse reports.
    pub cid: Option<u16>,
    pub name: &'static str,
    /// What the mouse does with it when we leave it alone.
    pub native: &'static str,
    pub about: &'static str,
    /// Where the callout line attaches, and which way the surface faces there.
    pub anchor: Vec3,
    pub normal: Vec3,
    /// Camera yaw and pitch (degrees) that show this part well.
    pub view: (f32, f32),
}

pub const PARTS: &[PartInfo] = &[
    PartInfo {
        part: Part::Left,
        cid: Some(0x0050),
        name: "Left button",
        native: "Left click",
        about: "The mouse keeps the primary button for itself, so it can't be reprogrammed.",
        anchor: vec3(1.9, 2.72, 4.6),
        normal: vec3(0.05, 0.9, 0.4),
        view: (20.0, 42.0),
    },
    PartInfo {
        part: Part::Right,
        cid: Some(0x0051),
        name: "Right button",
        native: "Right click",
        about: "The mouse keeps the secondary button for itself, so it can't be reprogrammed.",
        anchor: vec3(-1.3, 2.25, 4.4),
        normal: vec3(-0.28, 0.9, 0.38),
        view: (-30.0, 42.0),
    },
    PartInfo {
        part: Part::Middle,
        cid: Some(0x0052),
        name: "Wheel button",
        native: "Middle click",
        about: "Press down on the scroll wheel.",
        anchor: vec3(0.37, 3.28, 4.2),
        normal: vec3(0.0, 0.9, 0.42),
        view: (12.0, 40.0),
    },
    PartInfo {
        part: Part::ModeShift,
        cid: Some(0x00c4),
        name: "Mode shift button",
        native: "Switch wheel mode",
        about: "The small button behind the wheel. Out of the box it flips the wheel between ratchet and free spin.",
        anchor: vec3(0.37, 3.96, 1.2),
        normal: vec3(-0.25, 0.9, 0.35),
        view: (20.0, 55.0),
    },
    PartInfo {
        part: Part::ThumbWheel,
        cid: None,
        name: "Thumb wheel",
        native: "Scroll sideways",
        about: "The horizontal wheel under your thumb.",
        anchor: vec3(3.15, 4.24, 0.15),
        normal: vec3(0.75, 0.66, 0.0),
        view: (68.0, 30.0),
    },
    PartInfo {
        part: Part::Back,
        cid: Some(0x0053),
        name: "Back button",
        native: "Back",
        about: "The rear button in the row above your thumb.",
        anchor: vec3(3.22, 3.29, -1.16),
        normal: vec3(1.0, 0.1, 0.0),
        view: (98.0, 16.0),
    },
    PartInfo {
        part: Part::Forward,
        cid: Some(0x0056),
        name: "Forward button",
        native: "Forward",
        about: "The middle button in the row above your thumb.",
        anchor: vec3(3.22, 2.86, -0.02),
        normal: vec3(1.0, 0.1, 0.0),
        view: (86.0, 16.0),
    },
    PartInfo {
        part: Part::Gesture,
        cid: Some(0x00c3),
        name: "Gesture button",
        native: "Built in gesture",
        about: "The front button in the row above your thumb. Good for hold and move gestures.",
        anchor: vec3(3.2, 2.36, 1.31),
        normal: vec3(1.0, 0.1, 0.1),
        view: (72.0, 16.0),
    },
    PartInfo {
        part: Part::Haptic,
        cid: Some(0x01a0),
        name: "Haptic panel",
        native: "Built in press",
        about: "The touch sensitive pad your thumb rests on. Press it to trigger an action.",
        anchor: vec3(4.3, 1.4, -1.2),
        normal: vec3(0.45, 0.9, 0.0),
        view: (82.0, 36.0),
    },
];

pub fn info(part: Part) -> &'static PartInfo {
    PARTS.iter().find(|p| p.part == part).expect("every part is listed")
}

pub fn part_for_cid(cid: u16) -> Option<Part> {
    PARTS.iter().find(|p| p.cid == Some(cid)).map(|p| p.part)
}
