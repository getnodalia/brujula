// SPDX-License-Identifier: GPL-3.0-or-later
//! The look of Brújula on Nodalia UI: the Nodalia Design Language with Brújula's own neutrals,
//! the person's accent and Nodalia Arco, so it reads as one surface with the rest of the window.

use std::sync::Arc;

use brujula_core::palette::{neutrals, Neutrals};
use brujula_core::settings::parse_hex_color;
use egui::epaint::text::{FontData, FontDefinitions};
use egui::{Color32, Context, FontFamily, FontId};
use nodalia_theme::for_egui::{self, Appearance};
use nodalia_theme::{Accent, Density, Mode};

/// The medium face, for the chosen row and for buttons.
pub const MEDIUM: &str = "medium";
/// The semibold face, for headings and initials.
pub const STRONG: &str = "strong";

/// The colours the views draw with.
#[derive(Debug, Clone, PartialEq)]
pub struct Look {
    pub dark: bool,
    /// The desktop asks for less movement.
    pub still: bool,
    pub accent: Color32,
    pub accent_soft: Color32,
    /// Menus, dialogs and cards.
    pub raised: Color32,
    /// Fields and wells.
    pub sunken: Color32,
    pub hover: Color32,
    pub line: Color32,
    pub ink: Color32,
    pub quiet: Color32,
    pub faint: Color32,
}

fn hex(value: &str, or: Color32) -> Color32 {
    parse_hex_color(value)
        .and_then(|h| Color32::from_hex(&h).ok())
        .unwrap_or(or)
}

/// The person's accent, for what only has a painter: the text cursor wears it (see [`Look::apply`]).
pub(crate) fn accent(ctx: &Context) -> Color32 {
    ctx.global_style().visuals.text_cursor.stroke.color
}

impl Look {
    /// `accent` is the colour the person chose, `#rrggbb`.
    pub fn new(dark: bool, accent: &str, still: bool) -> Self {
        let n: &Neutrals = neutrals(dark);
        let accent = hex(accent, Color32::from_rgb(12, 154, 88));
        let raised = hex(n.raised, Color32::GRAY);
        Self {
            dark,
            still,
            accent,
            accent_soft: raised.lerp_to_gamma(accent, if dark { 0.24 } else { 0.14 }),
            raised,
            sunken: hex(n.sunken, Color32::GRAY),
            hover: hex(n.hover, Color32::GRAY),
            line: hex(n.line, Color32::GRAY),
            ink: hex(n.ink, Color32::GRAY),
            quiet: hex(n.ink2, Color32::GRAY),
            faint: hex(n.ink3, Color32::GRAY),
        }
    }

    /// Sets the style of `ctx`. Call again when the look changes.
    pub fn apply(&self, ctx: &Context) {
        for_egui::apply(
            ctx,
            &Appearance {
                mode: if self.dark { Mode::Dark } else { Mode::Light },
                accent: Accent::Brujula,
                density: Density::REGULAR,
                reduced_motion: self.still,
            },
        );
        ctx.all_styles_mut(|style| {
            let visuals = &mut style.visuals;
            visuals.selection.bg_fill = self.accent.gamma_multiply(0.35);
            visuals.selection.stroke.color = self.ink;
            visuals.text_cursor.stroke.color = self.accent;
            style.interaction.selectable_labels = false;
        });
    }

    pub fn regular(&self, size: f32) -> FontId {
        FontId::proportional(size)
    }

    pub fn medium(&self, size: f32) -> FontId {
        FontId::new(size, FontFamily::Name(MEDIUM.into()))
    }

    pub fn strong(&self, size: f32) -> FontId {
        FontId::new(size, FontFamily::Name(STRONG.into()))
    }
}

/// Nodalia Arco in the three weights the views use, with egui's own fonts behind it for symbols.
/// The host adds the system's fonts for the scripts and emoji neither has.
pub fn fonts() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    let fallback = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let [regular, medium, semibold, _] = nodalia_arco::UI;
    for (name, face, family) in [
        ("arco", regular, FontFamily::Proportional),
        (MEDIUM, medium, FontFamily::Name(MEDIUM.into())),
        (STRONG, semibold, FontFamily::Name(STRONG.into())),
    ] {
        let data = FontData::from_static(face);
        fonts.font_data.insert(name.to_owned(), Arc::new(data));
        let mut list = fallback.clone();
        list.insert(0, name.to_owned());
        fonts.families.insert(family, list);
    }
    // Korean, Arabic and Armenian in Arco's own drawing, right behind it.
    nodalia_arco::scripts!(egui, fonts);
    nodalia_arco::install_emoji(&mut fonts);
    fonts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_views_are_drawn_in_nodalia_arco() {
        let fonts = fonts();
        for (family, face) in [
            (FontFamily::Proportional, nodalia_arco::UI[0]),
            (FontFamily::Name(MEDIUM.into()), nodalia_arco::UI[1]),
            (FontFamily::Name(STRONG.into()), nodalia_arco::UI[2]),
        ] {
            let first = &fonts.families[&family][0];
            let bytes: &[u8] = fonts.font_data[first].font.as_ref().as_ref();
            assert!(bytes == face, "{family}");
        }
    }

    #[test]
    fn the_accent_of_the_person_is_used_and_nonsense_falls_back_to_green() {
        assert_eq!(
            Look::new(false, "#336699", false).accent,
            Color32::from_rgb(0x33, 0x66, 0x99)
        );
        assert_eq!(
            Look::new(true, "red; }", false).accent,
            Color32::from_rgb(12, 154, 88)
        );
    }

    #[test]
    fn light_and_dark_use_brujulas_neutrals() {
        assert_eq!(Look::new(false, "#0c9a58", false).raised, Color32::WHITE);
        assert_eq!(
            Look::new(true, "#0c9a58", false).raised,
            Color32::from_rgb(0x1c, 0x24, 0x21)
        );
    }
}
