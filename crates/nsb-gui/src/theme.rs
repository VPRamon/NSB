// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Fonts, colours and widget style for the dark and light themes.
//!
//! Interface chrome is neutral grey; hue is reserved for data. The four
//! component colours were checked for all pairs under protan, deutan and
//! normal vision against each theme's surface.

use crate::model::Component;
use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Stroke,
    TextStyle, Theme, Visuals,
};
use std::sync::Arc;

pub const SMALL: f32 = 11.5;
pub const BODY: f32 = 13.5;
pub const LARGE: f32 = 26.0;

/// Height of buttons and fields.
pub const CONTROL_HEIGHT: f32 = 24.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    /// Background of panels and plots.
    pub surface: Color32,
    /// Background of fields and buttons.
    pub raised: Color32,
    /// Background of a control under the pointer.
    pub hover: Color32,
    /// Plot background outside astronomical night.
    pub shade: Color32,
    pub ink: Color32,
    pub ink_secondary: Color32,
    pub hairline: Color32,
    pub hatch: Color32,
    pub error: Color32,
    components: [Color32; Component::COUNT],
}

impl Palette {
    pub fn component(&self, component: Component) -> Color32 {
        self.components[component.index()]
    }
}

const DARK: Palette = Palette {
    surface: Color32::from_rgb(0x19, 0x19, 0x19),
    raised: Color32::from_rgb(0x28, 0x28, 0x28),
    hover: Color32::from_rgb(0x36, 0x36, 0x36),
    shade: Color32::from_rgb(0x24, 0x24, 0x24),
    ink: Color32::from_rgb(0xef, 0xef, 0xef),
    ink_secondary: Color32::from_rgb(0xa4, 0xa4, 0xa4),
    hairline: Color32::from_rgb(0x34, 0x34, 0x34),
    hatch: Color32::from_rgb(0x4a, 0x4a, 0x4a),
    error: Color32::from_rgb(0xf0, 0x6a, 0x6a),
    components: [
        Color32::from_rgb(0xe2, 0x4d, 0x8b),
        Color32::from_rgb(0x33, 0x8c, 0xed),
        Color32::from_rgb(0x13, 0x8a, 0x3a),
        Color32::from_rgb(0xd2, 0x8e, 0x05),
    ],
};

const LIGHT: Palette = Palette {
    surface: Color32::from_rgb(0xff, 0xff, 0xff),
    raised: Color32::from_rgb(0xf1, 0xf1, 0xf1),
    hover: Color32::from_rgb(0xe4, 0xe4, 0xe4),
    shade: Color32::from_rgb(0xf3, 0xf3, 0xf3),
    ink: Color32::from_rgb(0x19, 0x19, 0x19),
    ink_secondary: Color32::from_rgb(0x5f, 0x5f, 0x5f),
    hairline: Color32::from_rgb(0xe2, 0xe2, 0xe2),
    hatch: Color32::from_rgb(0xc4, 0xc4, 0xc4),
    error: Color32::from_rgb(0xc6, 0x28, 0x28),
    components: [
        Color32::from_rgb(0xee, 0x7f, 0xac),
        Color32::from_rgb(0x25, 0x7d, 0xe0),
        Color32::from_rgb(0x00, 0x8a, 0x17),
        Color32::from_rgb(0xf2, 0xa6, 0x00),
    ],
};

pub fn palette(ui: &egui::Ui) -> &'static Palette {
    if ui.visuals().dark_mode {
        &DARK
    } else {
        &LIGHT
    }
}

/// One-hue ramp with evenly increasing OKLab lightness, faint sky first.
///
/// Both themes use the same direction: a brighter sky is drawn brighter.
const SKY_RAMP: [[u8; 3]; 9] = [
    [22, 18, 41],
    [45, 33, 87],
    [71, 51, 132],
    [97, 74, 174],
    [123, 101, 209],
    [151, 132, 236],
    [179, 166, 255],
    [209, 201, 255],
    [241, 237, 255],
];

/// Colour for a position `0..=1` along the sky-brightness scale.
pub fn sky_color(position: f32) -> Color32 {
    let last = SKY_RAMP.len() - 1;
    let scaled = position.clamp(0.0, 1.0) * last as f32;
    let index = (scaled as usize).min(last - 1);
    let fraction = scaled - index as f32;
    let mix = |channel: usize| {
        let (low, high) = (
            f32::from(SKY_RAMP[index][channel]),
            f32::from(SKY_RAMP[index + 1][channel]),
        );
        (low + (high - low) * fraction).round() as u8
    };
    Color32::from_rgb(mix(0), mix(1), mix(2))
}

/// `Stroke::new` with a concrete width type, so float literals stay unambiguous.
pub fn stroke(width: f32, color: Color32) -> Stroke {
    Stroke::new(width, color)
}

pub fn small() -> FontId {
    FontId::proportional(SMALL)
}

pub fn small_mono() -> FontId {
    FontId::monospace(SMALL)
}

pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semibold".into()))
}

pub fn install(ctx: &egui::Context) {
    ctx.set_fonts(fonts());
    for (theme, palette) in [(Theme::Dark, &DARK), (Theme::Light, &LIGHT)] {
        ctx.style_mut_of(theme, |style| apply(style, palette, theme));
    }
}

fn fonts() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    let fallbacks = fonts.families[&FontFamily::Monospace].clone();
    for (name, bytes) in [
        (
            "plex-sans",
            &include_bytes!("../assets/fonts/IBMPlexSans-Regular.ttf")[..],
        ),
        (
            "plex-sans-semibold",
            &include_bytes!("../assets/fonts/IBMPlexSans-SemiBold.ttf")[..],
        ),
        (
            "plex-mono",
            &include_bytes!("../assets/fonts/IBMPlexMono-Regular.ttf")[..],
        ),
    ] {
        fonts
            .font_data
            .insert(name.into(), Arc::new(FontData::from_static(bytes)));
    }
    for (family, primary) in [
        (FontFamily::Proportional, "plex-sans"),
        (FontFamily::Name("semibold".into()), "plex-sans-semibold"),
        (FontFamily::Monospace, "plex-mono"),
    ] {
        // Plex has no superscript minus; Hack, in the default list, does.
        let names = std::iter::once(primary.to_owned())
            .chain(fallbacks.iter().cloned())
            .collect();
        fonts.families.insert(family, names);
    }
    fonts
}

fn apply(style: &mut egui::Style, palette: &Palette, theme: Theme) {
    style.text_styles = [
        (TextStyle::Small, small()),
        (TextStyle::Body, FontId::proportional(BODY)),
        (TextStyle::Button, FontId::proportional(BODY)),
        (TextStyle::Monospace, FontId::monospace(BODY)),
        (TextStyle::Heading, semibold(BODY)),
    ]
    .into();
    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.button_padding = egui::vec2(8.0, 3.0);
    style.spacing.interact_size = egui::vec2(28.0, CONTROL_HEIGHT);
    style.spacing.menu_margin = Margin::same(8);
    style.spacing.slider_rail_height = 4.0;
    style.interaction.tooltip_delay = 0.35;
    style.interaction.selectable_labels = false;

    let mut visuals = match theme {
        Theme::Dark => Visuals::dark(),
        Theme::Light => Visuals::light(),
    };
    visuals.panel_fill = palette.surface;
    visuals.window_fill = palette.surface;
    visuals.window_stroke = stroke(1.0, palette.hairline);
    visuals.extreme_bg_color = palette.raised;
    visuals.text_edit_bg_color = Some(palette.raised);
    visuals.weak_text_color = Some(palette.ink_secondary);
    visuals.error_fg_color = palette.error;
    visuals.selection.bg_fill = palette.ink;
    visuals.selection.stroke = stroke(1.0, palette.surface);
    visuals.slider_trailing_fill = false;
    let radius = CornerRadius::same(4);
    let widgets = &mut visuals.widgets;
    for (widget, fill, border) in [
        (
            &mut widgets.noninteractive,
            palette.surface,
            palette.hairline,
        ),
        (&mut widgets.inactive, palette.raised, Color32::TRANSPARENT),
        (&mut widgets.hovered, palette.hover, Color32::TRANSPARENT),
        (&mut widgets.active, palette.hover, palette.ink_secondary),
        (&mut widgets.open, palette.hover, Color32::TRANSPARENT),
    ] {
        widget.bg_fill = fill;
        widget.weak_bg_fill = fill;
        widget.bg_stroke = stroke(1.0, border);
        widget.fg_stroke = stroke(1.0, palette.ink);
        widget.corner_radius = radius;
        widget.expansion = 0.0;
    }
    style.visuals = visuals;
}
