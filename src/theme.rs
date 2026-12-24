//! Color roles shared by the inspector, native egui widgets and 3D stage.

use crate::{config::Appearance, scene};
use eframe::egui::{self, Color32, Stroke, Ui, vec2};
use std::sync::atomic::{AtomicU32, Ordering};

pub struct Palette {
    pub ink: Color32,
    pub soft: Color32,
    pub muted: Color32,
    pub border: Color32,
    pub panel: Color32,
    pub raised: Color32,
    pub hover: Color32,
    pub good: Color32,
    pub warn: Color32,
    pub backdrop: [u32; 2],
    tint_base: Color32,
}

const LIGHT: Palette = Palette {
    ink: rgb(0x15181c),
    soft: rgb(0x474d56),
    muted: rgb(0x535c68),
    border: rgb(0xd3d7dd),
    panel: rgb(0xf6f7f8),
    raised: Color32::WHITE,
    hover: rgb(0xe9ebee),
    good: rgb(0x2c9a58),
    warn: rgb(0xc44f1b),
    backdrop: scene::LIGHT_BACKDROP,
    tint_base: Color32::WHITE,
};

const DARK: Palette = Palette {
    ink: rgb(0xeef1f5),
    soft: rgb(0xc6ced9),
    muted: rgb(0xa6b1c0),
    border: rgb(0x424954),
    panel: rgb(0x20242a),
    raised: rgb(0x2b3139),
    hover: rgb(0x30363f),
    good: rgb(0x66d696),
    warn: rgb(0xffa071),
    backdrop: [0x373d46, 0x191d23],
    tint_base: rgb(0x353c46),
};

impl Palette {
    pub fn of(ui: &Ui) -> &'static Self {
        if ui.visuals().dark_mode { &DARK } else { &LIGHT }
    }

    pub fn accent_soft(&self) -> Color32 {
        let a = accent();
        let mix = |base: u8, highlight: u8| (base as f32 * 0.76 + highlight as f32 * 0.24) as u8;
        Color32::from_rgb(mix(self.tint_base.r(), a.r()), mix(self.tint_base.g(), a.g()), mix(self.tint_base.b(), a.b()))
    }
}

pub fn install(ctx: &egui::Context, appearance: Appearance, highlight: [u8; 3]) {
    ctx.options_mut(|options| options.fallback_theme = egui::Theme::Light);
    for (theme, palette) in [(egui::Theme::Light, &LIGHT), (egui::Theme::Dark, &DARK)] {
        ctx.style_mut_of(theme, |style| {
            style.visuals.panel_fill = palette.panel;
            style.visuals.window_fill = palette.raised;
            style.visuals.override_text_color = Some(palette.ink);
            style.visuals.selection.stroke = Stroke::new(1.0, palette.ink);
            style.spacing.item_spacing = vec2(8.0, 6.0);
        });
    }
    set_highlight(ctx, highlight);
    set_appearance(ctx, appearance);
}

pub fn set_appearance(ctx: &egui::Context, appearance: Appearance) {
    ctx.set_theme(match appearance {
        Appearance::System => egui::ThemePreference::System,
        Appearance::Light => egui::ThemePreference::Light,
        Appearance::Dark => egui::ThemePreference::Dark,
    });
    ctx.request_repaint();
}

/// The highlight color the user picked, shared by every widget.
static HIGHLIGHT: AtomicU32 = AtomicU32::new(0xffc81f);

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

pub fn pack(rgb: [u8; 3]) -> u32 {
    (rgb[0] as u32) << 16 | (rgb[1] as u32) << 8 | (rgb[2] as u32)
}

pub fn accent() -> Color32 {
    rgb(HIGHLIGHT.load(Ordering::Relaxed))
}

/// Black or white, whichever has better contrast with the fill.
pub fn on_fill(fill: Color32) -> Color32 {
    let [r, g, b, _] = scene::srgb(pack([fill.r(), fill.g(), fill.b()]));
    let luminance = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    if luminance > 0.179 { Color32::BLACK } else { Color32::WHITE }
}

pub fn set_highlight(ctx: &egui::Context, colour: [u8; 3]) {
    HIGHLIGHT.store(pack(colour), Ordering::Relaxed);
    ctx.style_mut_of(egui::Theme::Light, |style| style.visuals.selection.bg_fill = LIGHT.accent_soft());
    ctx.style_mut_of(egui::Theme::Dark, |style| style.visuals.selection.bg_fill = DARK.accent_soft());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_appearance_tracks_input_and_overrides_ignore_it() {
        let ctx = egui::Context::default();
        install(&ctx, Appearance::System, [0xff, 0xc8, 0x1f]);
        let check = |system_theme, expected| {
            let input = egui::RawInput { system_theme: Some(system_theme), ..Default::default() };
            let mut output = ctx.run_ui(input, |ui| {
                assert_eq!(ui.ctx().theme(), expected);
                let palette = if expected == egui::Theme::Dark { &DARK } else { &LIGHT };
                assert_eq!(ui.visuals().panel_fill, palette.panel);
                assert_eq!(ui.visuals().selection.bg_fill, palette.accent_soft());
                assert_eq!(Palette::of(ui).backdrop, palette.backdrop);
            });
            output.textures_delta.clear();
        };
        check(egui::Theme::Light, egui::Theme::Light);
        check(egui::Theme::Dark, egui::Theme::Dark);
        set_appearance(&ctx, Appearance::Light);
        check(egui::Theme::Dark, egui::Theme::Light);
        set_appearance(&ctx, Appearance::Dark);
        check(egui::Theme::Light, egui::Theme::Dark);
        set_highlight(&ctx, [0x15, 0x18, 0x1c]);
        check(egui::Theme::Light, egui::Theme::Dark);
        set_appearance(&ctx, Appearance::System);
        check(egui::Theme::Light, egui::Theme::Light);
    }

    #[test]
    fn highlight_foreground_does_not_depend_on_appearance() {
        assert_eq!(on_fill(rgb(0x15181c)), Color32::WHITE);
        assert_eq!(on_fill(rgb(0xffc81f)), Color32::BLACK);
    }
}
