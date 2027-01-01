//! Centralized cyberpunk HUD design tokens (palette, spacing, typography) and
//! deterministic `--pseudo-l10n` text expansion helper.
//!
//! All raw `Color32::from_rgb*` / `Color32::from_rgba*` literals in `egui_hud` MUST live
//! in this module (enforced by `chromaturm-cli check-ui-hygiene`).

use std::borrow::Cow;

use egui::{Color32, CornerRadius, Margin, Stroke};
use lib_ui_contract::UiTone;

// ---------------------------------------------------------------------------
// Palette Tokens
// ---------------------------------------------------------------------------

pub(crate) const BG_GLASS: Color32 = Color32::from_rgba_premultiplied(8, 12, 22, 228);
pub(crate) const BG_CARD: Color32 = Color32::from_rgba_premultiplied(15, 21, 36, 236);
pub(crate) const BG_ACCORDION: Color32 = Color32::from_rgba_premultiplied(11, 16, 28, 240);
pub(crate) const BG_BAR_TRACK: Color32 = Color32::from_rgb(24, 33, 52);
pub(crate) const BORDER_SUBTLE: Color32 = Color32::from_rgba_premultiplied(36, 120, 155, 165);
pub(crate) const BORDER_CARD_INACTIVE: Color32 = Color32::from_rgba_premultiplied(50, 74, 110, 140);

pub(crate) const WIDGET_INACTIVE_BG: Color32 = Color32::from_rgb(22, 32, 52);
pub(crate) const WIDGET_HOVERED_BG: Color32 = Color32::from_rgb(30, 52, 82);
pub(crate) const WIDGET_ACTIVE_BG: Color32 = Color32::from_rgb(42, 24, 64);

pub(crate) const NEON_CYAN: Color32 = Color32::from_rgb(24, 230, 255);
pub(crate) const NEON_MAGENTA: Color32 = Color32::from_rgb(255, 52, 168);
pub(crate) const NEON_AMBER: Color32 = Color32::from_rgb(255, 182, 42);
pub(crate) const NEON_GREEN: Color32 = Color32::from_rgb(56, 236, 154);
pub(crate) const NEON_DANGER: Color32 = Color32::from_rgb(255, 86, 104);

pub(crate) const TEXT_PRIMARY: Color32 = Color32::from_rgb(236, 243, 255);
pub(crate) const TEXT_MUTED: Color32 = Color32::from_rgb(148, 168, 198);

// ---------------------------------------------------------------------------
// Layout & Spacing Tokens
// ---------------------------------------------------------------------------

pub(crate) const LEFT_DOCK_WIDTH: f32 = 312.0;
pub(crate) const RIGHT_DOCK_WIDTH: f32 = 332.0;

pub(crate) const MARGIN_TOP_BAR: Margin = Margin::symmetric(14, 6);
pub(crate) const MARGIN_DOCK: Margin = Margin::symmetric(10, 8);
pub(crate) const MARGIN_BOTTOM_DOCK: Margin = Margin::symmetric(12, 6);
pub(crate) const MARGIN_CARD: Margin = Margin::symmetric(7, 4);
pub(crate) const MARGIN_STAT_ROW: Margin = Margin::symmetric(7, 3);
pub(crate) const MARGIN_ACCORDION: Margin = Margin::symmetric(6, 4);
pub(crate) const MARGIN_CHIP: Margin = Margin::symmetric(5, 1);
pub(crate) const MARGIN_PILL: Margin = Margin::symmetric(6, 1);
pub(crate) const MARGIN_DELTA: Margin = Margin::symmetric(4, 1);

pub(crate) const CORNER_BAR: CornerRadius = CornerRadius::same(2);
pub(crate) const CORNER_STAT_BAR: CornerRadius = CornerRadius::same(3);
pub(crate) const CORNER_SM: CornerRadius = CornerRadius::same(4);
pub(crate) const CORNER_MD: CornerRadius = CornerRadius::same(5);
pub(crate) const CORNER_PILL: CornerRadius = CornerRadius::same(8);

pub(crate) const SPACE_PANEL_GAP: f32 = 10.0;
pub(crate) const SPACE_SECTION: f32 = 4.0;
pub(crate) const SPACE_ITEM: f32 = 3.0;
pub(crate) const SPACE_TIGHT: f32 = 2.0;

// ---------------------------------------------------------------------------
// Typography Tokens
// ---------------------------------------------------------------------------

pub(crate) const FONT_PANEL_TITLE: f32 = 14.0;
pub(crate) const FONT_TOP_BAR: f32 = 13.0;
pub(crate) const FONT_CHEVRON: f32 = 12.0;
pub(crate) const FONT_BODY: f32 = 11.5;
pub(crate) const FONT_BADGE: f32 = 10.5;
pub(crate) const FONT_SMALL: f32 = 10.0;
pub(crate) const FONT_MICRO: f32 = 9.5;
pub(crate) const FONT_LABEL_TAG: f32 = 9.0;

// ---------------------------------------------------------------------------
// Color Helpers & Theme Application
// ---------------------------------------------------------------------------

/// Derives an unmultiplied translucent variant of a theme color token.
pub(crate) fn with_alpha(color: Color32, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha)
}

/// Maps a semantic [`UiTone`] to its cyberpunk neon palette token.
pub(crate) const fn tone_color(tone: UiTone) -> Color32 {
    match tone {
        UiTone::Neutral => TEXT_MUTED,
        UiTone::Cyan => NEON_CYAN,
        UiTone::Magenta => NEON_MAGENTA,
        UiTone::Amber => NEON_AMBER,
        UiTone::Green => NEON_GREEN,
        UiTone::Danger => NEON_DANGER,
    }
}

/// Applies Chromaturm's dark cyberpunk glass visuals and default wrap mode to an [`egui::Context`].
pub fn apply_cyberpunk_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.window_fill = BG_GLASS;
    visuals.panel_fill = BG_GLASS;
    visuals.faint_bg_color = BG_CARD;
    visuals.extreme_bg_color = BG_BAR_TRACK;
    visuals.window_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.widgets.noninteractive.bg_fill = BG_CARD;
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.inactive.bg_fill = WIDGET_INACTIVE_BG;
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.hovered.bg_fill = WIDGET_HOVERED_BG;
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.2_f32, NEON_CYAN);
    visuals.widgets.active.bg_fill = WIDGET_ACTIVE_BG;
    visuals.widgets.active.fg_stroke = Stroke::new(1.2_f32, NEON_MAGENTA);
    ctx.set_visuals(visuals);
}

// ---------------------------------------------------------------------------
// Pseudo-Localization (`--pseudo-l10n`)
// ---------------------------------------------------------------------------

/// Rendering options for the stateless `egui` HUD overlay.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HudRenderOptions {
    /// When `true`, deterministically expands HUD strings by ~40% with accented Latin
    /// characters and `[... ~~~]` brackets to expose layout clipping early.
    pub pseudo_l10n: bool,
}

impl HudRenderOptions {
    /// Returns either the original string or its deterministically expanded pseudo-l10n form.
    pub fn display_text<'a>(self, text: &'a str) -> Cow<'a, str> {
        if self.pseudo_l10n {
            Cow::Owned(pseudo_localize(text))
        } else {
            Cow::Borrowed(text)
        }
    }
}

/// Deterministically transforms `text` into a ~40% longer pseudo-localized string
/// (`[Áccéntéd ~~]`) using Latin-1 Supplement glyphs supported by `egui`'s default font.
pub fn pseudo_localize(text: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    let char_count = text.chars().count();
    let pad_len = (char_count.saturating_mul(40) / 100).max(2);

    let mut out = String::with_capacity(text.len() + pad_len + 4);
    out.push('[');
    for ch in text.chars() {
        let mapped = match ch {
            'a' => 'á',
            'e' => 'é',
            'i' => 'î',
            'o' => 'ó',
            'u' => 'ú',
            'A' => 'Á',
            'E' => 'É',
            'I' => 'Î',
            'O' => 'Ó',
            'U' => 'Ú',
            other => other,
        };
        out.push(mapped);
    }
    out.push(' ');
    for _ in 0..pad_len {
        out.push('~');
    }
    out.push(']');
    out
}

pub(crate) fn signal_color(rgb: [u8; 3], alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(rgb[0], rgb[1], rgb[2], alpha)
}
