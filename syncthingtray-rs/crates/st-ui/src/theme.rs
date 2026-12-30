//! Colors and egui style: light/dark theme, custom accent, rounded cards.

use egui::{Color32, CornerRadius, Margin, Stroke};
use st_core::settings::ThemeMode;

pub const LIGHT_BACKGROUND: Color32 = Color32::from_rgb(0xf1, 0xf2, 0xf7);
pub const LIGHT_SURFACE: Color32 = Color32::from_rgb(0xff, 0xff, 0xff);
pub const DARK_BACKGROUND: Color32 = Color32::from_rgb(0x0e, 0x10, 0x16);
pub const DARK_SURFACE: Color32 = Color32::from_rgb(0x16, 0x19, 0x22);
/// Default accent of the light theme.
pub const ACCENT: Color32 = Color32::from_rgb(0x5b, 0x5b, 0xd6);
/// Default accent of the dark theme.
pub const ACCENT_DARK: Color32 = Color32::from_rgb(0x8b, 0x8c, 0xf7);
pub const SECONDARY: Color32 = Color32::from_rgb(0x12, 0xb5, 0xa5);
pub const ERROR: Color32 = Color32::from_rgb(0xd6, 0x45, 0x45);
/// Warning color: paused folders, remote device not in sync, log warnings.
pub const WARNING: Color32 = Color32::from_rgb(0xd9, 0x8a, 0x1f);
pub const CARD_RADIUS: u8 = 12;
/// Suggested accent colors, shown as clickable swatches in the settings.
pub const ACCENT_CHOICES: [&str; 10] = [
    "#5b5bd6", // indigo
    "#2563eb", // blue
    "#0ea5e9", // cyan
    "#12b5a5", // turquoise
    "#16a34a", // green
    "#65a30d", // lime
    "#eab308", // yellow
    "#f97316", // orange
    "#dc2626", // red
    "#db2777", // pink
];

/// Parses `#rrggbb`; `None` when the text is not a valid color.
pub fn parse_hex(text: &str) -> Option<Color32> {
    let hex = text.trim().strip_prefix('#')?;
    if hex.len() != 6 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let red = u8::from_str_radix(&hex[0..2], 16).ok()?;
    let green = u8::from_str_radix(&hex[2..4], 16).ok()?;
    let blue = u8::from_str_radix(&hex[4..6], 16).ok()?;
    Some(Color32::from_rgb(red, green, blue))
}

/// Accent color: settings value, or the default of the theme.
pub fn accent_color(setting: &str, dark: bool) -> Color32 {
    parse_hex(setting).unwrap_or(if dark { ACCENT_DARK } else { ACCENT })
}

/// Applies the theme and the accent color to the whole interface.
/// Returns `true` when the result is dark.
pub fn apply(ctx: &egui::Context, mode: ThemeMode, accent_setting: &str) -> bool {
    // Select the style first: egui picks the active style from this preference.
    ctx.set_theme(match mode {
        ThemeMode::Light => egui::ThemePreference::Light,
        ThemeMode::Dark => egui::ThemePreference::Dark,
        ThemeMode::System => egui::ThemePreference::System,
    });
    let dark = match mode {
        ThemeMode::Light => false,
        ThemeMode::Dark => true,
        ThemeMode::System => ctx.system_theme().map(|theme| theme == egui::Theme::Dark).unwrap_or(false),
    };
    let accent = accent_color(accent_setting, dark);
    let (background, surface) = if dark {
        (DARK_BACKGROUND, DARK_SURFACE)
    } else {
        (LIGHT_BACKGROUND, LIGHT_SURFACE)
    };
    let text = if dark {
        Color32::from_rgb(0xe4, 0xe6, 0xf0)
    } else {
        Color32::from_rgb(0x1d, 0x20, 0x2b)
    };
    let border = if dark {
        Color32::from_rgb(0x2a, 0x2f, 0x3d)
    } else {
        Color32::from_rgb(0xe0, 0xe3, 0xec)
    };
    let radius = CornerRadius::same(CARD_RADIUS);

    ctx.all_styles_mut(|style| {
        let visuals = &mut style.visuals;
        visuals.dark_mode = dark;
        visuals.panel_fill = background;
        visuals.window_fill = background;
        visuals.extreme_bg_color = surface;
        visuals.faint_bg_color = if dark {
            Color32::from_rgb(0x1c, 0x20, 0x2b)
        } else {
            Color32::from_rgb(0xe7, 0xe9, 0xf2)
        };
        visuals.override_text_color = Some(text);
        visuals.hyperlink_color = accent;
        visuals.selection.bg_fill = accent.gamma_multiply(0.45);
        visuals.selection.stroke = Stroke::new(1.0, accent);
        visuals.window_stroke = Stroke::new(1.0, border);
        visuals.widgets.noninteractive.bg_fill = surface;
        visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, border);
        visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, text);
        visuals.widgets.noninteractive.corner_radius = radius;
        visuals.widgets.inactive.bg_fill = surface;
        visuals.widgets.inactive.weak_bg_fill = surface;
        visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, border);
        visuals.widgets.inactive.corner_radius = radius;
        visuals.widgets.hovered.bg_fill = accent.gamma_multiply(0.22);
        visuals.widgets.hovered.weak_bg_fill = accent.gamma_multiply(0.22);
        visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, accent);
        visuals.widgets.hovered.corner_radius = radius;
        visuals.widgets.active.bg_fill = accent;
        visuals.widgets.active.weak_bg_fill = accent;
        visuals.widgets.active.corner_radius = radius;
        visuals.widgets.open.bg_fill = surface;
        visuals.widgets.open.weak_bg_fill = surface;
        visuals.widgets.open.corner_radius = radius;
        style.spacing.item_spacing = egui::vec2(10.0, 10.0);
        style.spacing.button_padding = egui::vec2(14.0, 7.0);
        // Text can be selected with the mouse and copied with Ctrl+C.
        style.interaction.selectable_labels = true;
        // Larger text than egui's defaults: easier to read.
        let font = |size: f32| egui::FontId::new(size, egui::FontFamily::Proportional);
        style.text_styles.insert(egui::TextStyle::Heading, font(24.0));
        style.text_styles.insert(egui::TextStyle::Body, font(15.0));
        style.text_styles.insert(egui::TextStyle::Button, font(15.0));
        style.text_styles.insert(egui::TextStyle::Small, font(12.5));
    });
    dark
}

/// Rounded card with a surface background, used for every block of content.
pub fn card(ui: &mut egui::Ui, add_contents: impl FnOnce(&mut egui::Ui)) {
    card_response(ui, add_contents);
}

/// Same as [`card`], and returns the response of the card container so a
/// right-click menu can be attached to the whole card.
pub fn card_response<R>(
    ui: &mut egui::Ui,
    add_contents: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<R> {
    let visuals = ui.visuals().clone();
    egui::Frame::new()
        .fill(visuals.extreme_bg_color)
        .corner_radius(CARD_RADIUS)
        .inner_margin(Margin::same(18))
        .stroke(visuals.widgets.noninteractive.bg_stroke)
        .show(ui, |ui| {
            // Cards take the full width of the page, like a sheet of content.
            ui.set_min_width(ui.available_width());
            add_contents(ui)
        })
}

/// Accent button for the main action of a screen.
pub fn primary_button(ui: &mut egui::Ui, text: &str, accent: Color32) -> egui::Response {
    ui.add(
        egui::Button::new(egui::RichText::new(text).color(Color32::WHITE).strong())
            .fill(accent)
            .corner_radius(CARD_RADIUS)
            .min_size(egui::vec2(120.0, 34.0)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_colors_and_defaults() {
        assert_eq!(parse_hex("#5b5bd6"), Some(ACCENT));
        assert_eq!(parse_hex(" #12b5a5 "), Some(SECONDARY));
        assert_eq!(parse_hex("#fff"), None);
        assert_eq!(parse_hex("rouge"), None);
        assert_eq!(parse_hex("#zzzzzz"), None);
        assert_eq!(accent_color("", false), ACCENT);
        assert_eq!(accent_color("", true), ACCENT_DARK);
        assert_eq!(accent_color("#12b5a5", true), SECONDARY);
        assert_eq!(accent_color("pas une couleur", false), ACCENT);
    }

    #[test]
    fn accent_choices_are_ten_valid_colors() {
        assert_eq!(ACCENT_CHOICES.len(), 10);
        for hex in ACCENT_CHOICES {
            assert!(parse_hex(hex).is_some(), "bad color {hex}");
        }
        assert_eq!(parse_hex(ACCENT_CHOICES[0]), Some(ACCENT));
        let mut sorted = ACCENT_CHOICES;
        sorted.sort_unstable();
        for pair in sorted.windows(2) {
            assert_ne!(pair[0], pair[1]);
        }
    }
}
