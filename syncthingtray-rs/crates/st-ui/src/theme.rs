//! Colors and egui style: light/dark theme, custom accent, rounded cards,
//! pill buttons, switches and the "Course Sync" inspired look.
//!
//! The light theme is the reference: a very pale blue-gray background, white
//! cards with a thin border and a soft shadow, dark navy text, muted gray
//! descriptions and a soft blue accent. The dark theme uses the same structure
//! with neutral dark surfaces. A custom accent color changes the active
//! elements, buttons and switches while keeping the calm backgrounds.

use egui::epaint::Shadow;
use egui::{Color32, CornerRadius, Margin, Stroke};
use st_core::settings::ThemeMode;

// Surfaces, borders and text colors come from the reference application
// (`blackboard-sync`, Windows theme: LIGHT and DARK tables).
pub const LIGHT_BACKGROUND: Color32 = Color32::from_rgb(0xf3, 0xf5, 0xf8);
pub const LIGHT_SURFACE: Color32 = Color32::from_rgb(0xff, 0xff, 0xff);
pub const LIGHT_BORDER: Color32 = Color32::from_rgb(0xdc, 0xe2, 0xeb);
pub const DARK_BACKGROUND: Color32 = Color32::from_rgb(0x17, 0x1b, 0x22);
pub const DARK_SURFACE: Color32 = Color32::from_rgb(0x20, 0x26, 0x30);
pub const DARK_BORDER: Color32 = Color32::from_rgb(0x39, 0x43, 0x52);
/// Muted description color in the light theme.
pub const LIGHT_MUTED: Color32 = Color32::from_rgb(0x5d, 0x69, 0x7b);
/// Muted description color in the dark theme.
pub const DARK_MUTED: Color32 = Color32::from_rgb(0xa1, 0xad, 0xbd);
/// Vertical gap between two cards of a page.
pub const CARD_GAP: f32 = 12.0;
/// Maximum width of the scrollable page content, centered on wide windows.
pub const CONTENT_MAX_WIDTH: f32 = 1200.0;
/// Default accent of the light theme: the blue of the reference design.
pub const ACCENT: Color32 = Color32::from_rgb(0x28, 0x64, 0xc5);
/// Default accent of the dark theme.
pub const ACCENT_DARK: Color32 = Color32::from_rgb(0x8a, 0xb4, 0xf8);
/// Success color: up-to-date folders, connected devices, checks.
pub const SECONDARY: Color32 = Color32::from_rgb(0x1f, 0xa9, 0x71);
pub const ERROR: Color32 = Color32::from_rgb(0xe5, 0x48, 0x4d);
/// Warning color: paused folders, remote device not in sync, log warnings.
pub const WARNING: Color32 = Color32::from_rgb(0xe0, 0x94, 0x22);
/// Extra pastel tones used by the icon tiles of the lists.
pub const VIOLET: Color32 = Color32::from_rgb(0x7c, 0x5c, 0xfc);
pub const ROSE: Color32 = Color32::from_rgb(0xe2, 0x55, 0x7a);
pub const CARD_RADIUS: u8 = 18;
pub const BUTTON_RADIUS: u8 = 10;
pub const NAV_RADIUS: u8 = 12;
/// Suggested accent colors, shown as clickable swatches in the settings.
pub const ACCENT_CHOICES: [&str; 10] = [
    "#2864c5", // blue (default, reference accent)
    "#8ab4f8", // light blue (reference accent in dark mode)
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

/// Blends `a` toward `b` (`t = 0` gives `a`, `t = 1` gives `b`).
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let [ar, ag, ab, _] = a.to_array();
    let [br, bg, bb, _] = b.to_array();
    let channel = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(channel(ar, br), channel(ag, bg), channel(ab, bb))
}

fn luminance(color: Color32) -> f32 {
    let [r, g, b, _] = color.to_array();
    0.2126 * r as f32 / 255.0 + 0.7152 * g as f32 / 255.0 + 0.0722 * b as f32 / 255.0
}

/// Text color placed on top of a filled accent button.
pub fn on_accent(accent: Color32) -> Color32 {
    if luminance(accent) > 0.62 {
        Color32::from_rgb(0x10, 0x18, 0x28)
    } else {
        Color32::WHITE
    }
}

/// Readable accent color on a pale tinted background.
pub fn accent_text(accent: Color32, dark: bool) -> Color32 {
    if dark {
        mix(accent, Color32::WHITE, 0.35)
    } else if luminance(accent) > 0.58 {
        mix(accent, Color32::from_rgb(0x10, 0x18, 0x28), 0.45)
    } else {
        accent
    }
}

/// Readable text color for the state colors (`SECONDARY`, `ERROR`,
/// `WARNING`): the vivid color stays for icons, fills and bars; the text
/// version is darkened in light mode and lightened in dark mode to keep at
/// least 4.5:1 on the surfaces and tinted badges.
pub fn state_text(color: Color32, dark: bool) -> Color32 {
    if dark {
        mix(color, Color32::WHITE, 0.35)
    } else {
        mix(color, Color32::BLACK, 0.35)
    }
}

/// Text color of a badge or tag: state colors use [`state_text`], accents
/// keep [`accent_text`].
pub fn tag_text(color: Color32, dark: bool) -> Color32 {
    if color == SECONDARY || color == ERROR || color == WARNING || color == Color32::GRAY {
        state_text(color, dark)
    } else {
        accent_text(color, dark)
    }
}

/// Paints the keyboard focus ring of a painted control: a 2 px accent outline
/// just outside `rect`, drawn at once without animation. Nothing is drawn
/// when the widget does not have focus.
pub fn focus_ring(ui: &egui::Ui, rect: egui::Rect, radius: u8, accent: Color32) {
    if ui.is_rect_visible(rect) {
        ui.painter().rect_stroke(
            rect.expand(2.0),
            egui::CornerRadius::same(radius.saturating_add(2)),
            egui::Stroke::new(2.0, accent),
            egui::StrokeKind::Inside,
        );
    }
}

/// Color of the secondary / soft buttons in the current theme.
pub fn soft_fill(ui: &egui::Ui) -> Color32 {
    ui.visuals().widgets.inactive.weak_bg_fill
}

/// Subtle background used for time pills, code tags and progress tracks.
pub fn subtle_fill(ui: &egui::Ui) -> Color32 {
    ui.visuals().faint_bg_color
}

/// Muted description color.
pub fn muted_text(ui: &egui::Ui) -> Color32 {
    ui.visuals()
        .weak_text_color
        .unwrap_or_else(|| ui.visuals().text_color())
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
        ThemeMode::System => ctx
            .system_theme()
            .map(|theme| theme == egui::Theme::Dark)
            .unwrap_or(false),
    };
    let accent = accent_color(accent_setting, dark);
    let (background, surface, border, text, weak, soft, input, faint, shadow, popup_shadow) =
        if dark {
            (
                DARK_BACKGROUND,
                DARK_SURFACE,
                DARK_BORDER,
                Color32::from_rgb(0xed, 0xf1, 0xf7),
                DARK_MUTED,
                Color32::from_rgb(0x2a, 0x33, 0x40),
                Color32::from_rgb(0x14, 0x19, 0x21),
                Color32::from_rgb(0x26, 0x2e, 0x3b),
                Color32::from_black_alpha(140),
                Color32::from_black_alpha(190),
            )
        } else {
            (
                LIGHT_BACKGROUND,
                LIGHT_SURFACE,
                LIGHT_BORDER,
                Color32::from_rgb(0x20, 0x2b, 0x3c),
                LIGHT_MUTED,
                Color32::from_rgb(0xed, 0xf2, 0xf8),
                Color32::from_rgb(0xff, 0xff, 0xff),
                Color32::from_rgb(0xf3, 0xf5, 0xf8),
                Color32::from_black_alpha(16),
                Color32::from_black_alpha(34),
            )
        };
    let radius = CornerRadius::same(BUTTON_RADIUS);

    ctx.all_styles_mut(|style| {
        let visuals = &mut style.visuals;
        visuals.dark_mode = dark;
        visuals.panel_fill = background;
        visuals.window_fill = surface;
        visuals.window_stroke = Stroke::new(1.0, border);
        visuals.window_corner_radius = CornerRadius::same(CARD_RADIUS);
        visuals.window_shadow = Shadow {
            offset: [0, 10],
            blur: 30,
            spread: 0,
            color: popup_shadow,
        };
        visuals.popup_shadow = Shadow {
            offset: [0, 8],
            blur: 24,
            spread: 0,
            color: shadow,
        };
        visuals.menu_corner_radius = CornerRadius::same(14);
        visuals.extreme_bg_color = input;
        visuals.text_edit_bg_color = Some(input);
        visuals.faint_bg_color = faint;
        visuals.override_text_color = Some(text);
        visuals.weak_text_color = Some(weak);
        visuals.weak_text_alpha = 1.0;
        visuals.hyperlink_color = accent;
        visuals.warn_fg_color = WARNING;
        visuals.error_fg_color = ERROR;
        visuals.selection.bg_fill = accent.gamma_multiply(0.22);
        visuals.selection.stroke = Stroke::new(1.0, accent);

        visuals.widgets.noninteractive.bg_fill = surface;
        visuals.widgets.noninteractive.weak_bg_fill = surface;
        visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, border);
        visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, text);
        visuals.widgets.noninteractive.corner_radius = radius;

        visuals.widgets.inactive.bg_fill = surface;
        visuals.widgets.inactive.weak_bg_fill = soft;
        visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, border);
        visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, text);
        visuals.widgets.inactive.corner_radius = radius;
        visuals.widgets.inactive.expansion = 0.0;

        visuals.widgets.hovered.bg_fill = accent.gamma_multiply(0.12);
        visuals.widgets.hovered.weak_bg_fill = accent.gamma_multiply(0.12);
        visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, accent.gamma_multiply(0.45));
        visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, text);
        visuals.widgets.hovered.corner_radius = radius;
        visuals.widgets.hovered.expansion = 0.0;

        visuals.widgets.active.bg_fill = accent.gamma_multiply(0.24);
        visuals.widgets.active.weak_bg_fill = accent.gamma_multiply(0.24);
        visuals.widgets.active.bg_stroke = Stroke::new(1.0, accent);
        visuals.widgets.active.fg_stroke = Stroke::new(1.0, text);
        visuals.widgets.active.corner_radius = radius;
        visuals.widgets.active.expansion = 0.0;

        visuals.widgets.open.bg_fill = soft;
        visuals.widgets.open.weak_bg_fill = soft;
        visuals.widgets.open.bg_stroke = Stroke::new(1.0, border);
        visuals.widgets.open.fg_stroke = Stroke::new(1.0, text);
        visuals.widgets.open.corner_radius = radius;
        visuals.widgets.open.expansion = 0.0;

        style.spacing.item_spacing = egui::vec2(8.0, 8.0);
        style.spacing.button_padding = egui::vec2(12.0, 8.0);
        style.spacing.interact_size.y = 32.0;
        // Text can be selected with the mouse and copied with Ctrl+C.
        style.interaction.selectable_labels = true;

        let proportional = egui::FontFamily::Proportional;
        let font = |size: f32| egui::FontId::new(size, proportional.clone());
        style
            .text_styles
            .insert(egui::TextStyle::Heading, font(28.0));
        style.text_styles.insert(egui::TextStyle::Body, font(14.0));
        style
            .text_styles
            .insert(egui::TextStyle::Button, font(14.0));
        style.text_styles.insert(egui::TextStyle::Small, font(12.0));
        style.text_styles.insert(
            egui::TextStyle::Monospace,
            egui::FontId::new(12.0, egui::FontFamily::Monospace),
        );
    });
    dark
}

/// Rounded white card with a thin border and a soft shadow, used for every
/// block of content.
pub fn card(ui: &mut egui::Ui, add_contents: impl FnOnce(&mut egui::Ui)) {
    card_response(ui, add_contents);
}

/// Shadow of a card around its edges. The light theme uses a faint shadow;
/// the dark theme needs a deeper and wider shadow to stand out from the dark
/// background.
pub(crate) fn card_shadow(dark: bool) -> Shadow {
    if dark {
        Shadow {
            offset: [0, 6],
            blur: 22,
            spread: 0,
            color: Color32::from_black_alpha(190),
        }
    } else {
        Shadow {
            offset: [0, 2],
            blur: 10,
            spread: 0,
            color: Color32::from_black_alpha(14),
        }
    }
}

/// Same as [`card`], and returns the response of the card container so a
/// right-click menu can be attached to the whole card.
pub fn card_response<R>(
    ui: &mut egui::Ui,
    add_contents: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<R> {
    let visuals = ui.visuals().clone();
    let shadow = card_shadow(visuals.dark_mode);
    egui::Frame::new()
        .fill(visuals.window_fill)
        .corner_radius(CARD_RADIUS)
        .inner_margin(Margin::same(20))
        .stroke(Stroke::new(
            1.0,
            visuals.widgets.noninteractive.bg_stroke.color,
        ))
        .shadow(shadow)
        .show(ui, |ui| {
            // Cards take the full width of the page, like a sheet of content.
            ui.set_min_width(ui.available_width());
            add_contents(ui)
        })
}

/// Kind of pill button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PillKind {
    /// Filled accent button for the main action of a screen.
    Primary,
    /// Pale accent tint with accent text, for "Voir tout" links.
    Tonal,
    /// Light gray pill, like "Synchroniser" or "Ouvrir".
    Soft,
    /// Transparent until hovered.
    Ghost,
    /// Pale red tint with red text, for destructive actions.
    Danger,
}

/// Rounded pill button drawn by hand so hover, disabled and custom accent
/// states stay consistent with the reference design.
pub fn pill_button(
    ui: &mut egui::Ui,
    label: &str,
    kind: PillKind,
    accent: Color32,
    enabled: bool,
) -> egui::Response {
    pill_button_sized(ui, label, kind, accent, enabled, 0.0)
}

/// [`pill_button`] with a minimum width, used for page actions.
pub fn pill_button_sized(
    ui: &mut egui::Ui,
    label: &str,
    kind: PillKind,
    accent: Color32,
    enabled: bool,
    min_width: f32,
) -> egui::Response {
    let dark = ui.visuals().dark_mode;
    let text_color = ui.visuals().text_color();
    let muted = muted_text(ui);
    let soft = soft_fill(ui);
    let on_accent = on_accent(accent);

    let (fill, hover_fill, fg) = match kind {
        PillKind::Primary => (
            accent,
            mix(
                accent,
                if luminance(accent) > 0.62 {
                    Color32::BLACK
                } else {
                    Color32::WHITE
                },
                0.10,
            ),
            on_accent,
        ),
        PillKind::Tonal => (
            accent.gamma_multiply(if dark { 0.24 } else { 0.12 }),
            accent.gamma_multiply(if dark { 0.34 } else { 0.20 }),
            accent_text(accent, dark),
        ),
        PillKind::Soft => (
            soft,
            mix(soft, accent, if dark { 0.22 } else { 0.12 }),
            text_color,
        ),
        PillKind::Ghost => (
            Color32::TRANSPARENT,
            if dark {
                accent.gamma_multiply(0.20)
            } else {
                accent.gamma_multiply(0.09)
            },
            text_color,
        ),
        PillKind::Danger => (
            ERROR.gamma_multiply(if dark { 0.24 } else { 0.11 }),
            ERROR.gamma_multiply(if dark { 0.34 } else { 0.19 }),
            state_text(ERROR, dark),
        ),
    };

    let font = egui::FontId::proportional(14.0);
    let text_color_final = if enabled { fg } else { muted };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font, text_color_final);
    let size = egui::vec2((galley.size().x + 24.0).max(min_width), 34.0);
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(size, sense);
    if ui.is_rect_visible(rect) {
        let active = enabled && response.is_pointer_button_down_on();
        let hovered = enabled && response.hovered();
        let fill = if !enabled {
            match kind {
                PillKind::Primary => accent.gamma_multiply(0.34),
                PillKind::Tonal | PillKind::Danger => soft,
                PillKind::Soft => soft.gamma_multiply(0.62),
                PillKind::Ghost => Color32::TRANSPARENT,
            }
        } else if active {
            match kind {
                PillKind::Primary => mix(accent, Color32::BLACK, 0.14),
                _ => hover_fill,
            }
        } else if hovered {
            hover_fill
        } else {
            fill
        };
        let painter = ui.painter();
        painter.rect_filled(rect, CornerRadius::same(BUTTON_RADIUS), fill);
        let text_pos = egui::pos2(
            rect.center().x - galley.size().x / 2.0,
            rect.center().y - galley.size().y / 2.0,
        );
        painter.galley(text_pos, galley, text_color_final);
    }
    if enabled && response.has_focus() {
        focus_ring(ui, rect, BUTTON_RADIUS, accent);
    }
    if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

/// Accent button for the main action of a screen.
pub fn primary_button(ui: &mut egui::Ui, text: &str, accent: Color32) -> egui::Response {
    pill_button(ui, text, PillKind::Primary, accent, true)
}

/// Light gray pill button, like "Synchroniser" or "Ouvrir".
pub fn soft_button(
    ui: &mut egui::Ui,
    text: &str,
    accent: Color32,
    enabled: bool,
) -> egui::Response {
    pill_button(ui, text, PillKind::Soft, accent, enabled)
}

/// Pale accent pill button, like "Voir tout".
pub fn tonal_button(
    ui: &mut egui::Ui,
    text: &str,
    accent: Color32,
    enabled: bool,
) -> egui::Response {
    pill_button(ui, text, PillKind::Tonal, accent, enabled)
}

/// Pale red pill button for destructive actions.
pub fn danger_button(
    ui: &mut egui::Ui,
    text: &str,
    accent: Color32,
    enabled: bool,
) -> egui::Response {
    pill_button(ui, text, PillKind::Danger, accent, enabled)
}

/// iOS-style switch used for every boolean setting and for pause/resume.
/// Returns the usual response; `changed()` is true when the user clicked it.
pub fn toggle(
    ui: &mut egui::Ui,
    value: &mut bool,
    accent: Color32,
    enabled: bool,
) -> egui::Response {
    let (rect, mut response) = ui.allocate_exact_size(
        egui::vec2(42.0, 24.0),
        if enabled {
            egui::Sense::click()
        } else {
            egui::Sense::hover()
        },
    );
    if enabled && response.clicked() {
        *value = !*value;
        response.mark_changed();
    }
    let dark = ui.visuals().dark_mode;
    let off = if dark {
        Color32::from_rgb(0x3a, 0x45, 0x58)
    } else {
        Color32::from_rgb(0xcb, 0xd5, 0xe1)
    };
    let t = if enabled {
        ui.ctx().animate_bool_responsive(response.id, *value)
    } else if *value {
        1.0
    } else {
        0.0
    };
    if ui.is_rect_visible(rect) {
        let knob_margin = 3.0;
        let knob_radius = rect.height() / 2.0 - knob_margin;
        let track = if enabled {
            mix(off, accent, t)
        } else {
            mix(off, accent, t * 0.45)
        };
        let painter = ui.painter();
        painter.rect_filled(rect, CornerRadius::same(12), track);
        if enabled && response.hovered() {
            painter.rect_stroke(
                rect.expand(1.5),
                CornerRadius::same(13),
                Stroke::new(1.5, accent.gamma_multiply(0.35)),
                egui::StrokeKind::Outside,
            );
        }
        let left = rect.left() + knob_margin + knob_radius;
        let right = rect.right() - knob_margin - knob_radius;
        let center = egui::pos2(left + (right - left) * t, rect.center().y);
        painter.circle_filled(
            center + egui::vec2(0.0, 1.0),
            knob_radius,
            Color32::from_black_alpha(24),
        );
        painter.circle_filled(
            center,
            knob_radius,
            if enabled {
                Color32::WHITE
            } else {
                Color32::from_rgb(0xe8, 0xec, 0xf2)
            },
        );
    }
    if enabled && response.has_focus() {
        focus_ring(ui, rect, 12, accent);
    }
    if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_colors_and_defaults() {
        assert_eq!(parse_hex("#2864c5"), Some(ACCENT));
        assert_eq!(parse_hex(" #1fa971 "), Some(SECONDARY));
        assert_eq!(parse_hex("#fff"), None);
        assert_eq!(parse_hex("rouge"), None);
        assert_eq!(parse_hex("#zzzzzz"), None);
        assert_eq!(accent_color("", false), ACCENT);
        assert_eq!(accent_color("", true), ACCENT_DARK);
        assert_eq!(
            parse_hex("#12b5a5"),
            Some(Color32::from_rgb(0x12, 0xb5, 0xa5))
        );
        assert_eq!(
            accent_color("#12b5a5", true),
            Color32::from_rgb(0x12, 0xb5, 0xa5)
        );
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

    #[test]
    fn dark_cards_cast_a_stronger_shadow() {
        let light = card_shadow(false);
        let dark = card_shadow(true);
        assert_eq!(light.color.a(), 14);
        assert!(dark.color.a() > light.color.a());
        assert!(dark.blur > light.blur);
    }

    #[test]
    fn colors_blend_and_keep_readable_text() {
        let white = Color32::WHITE;
        let black = Color32::BLACK;
        assert_eq!(mix(white, black, 0.0), white);
        assert_eq!(mix(white, black, 1.0), black);
        assert_eq!(mix(white, black, 0.5), Color32::from_rgb(128, 128, 128));
        assert_eq!(on_accent(ACCENT), Color32::WHITE);
        assert_eq!(
            on_accent(Color32::from_rgb(0xea, 0xb3, 0x08)),
            Color32::from_rgb(0x10, 0x18, 0x28)
        );
    }

    fn relative_luminance(color: Color32) -> f32 {
        let channel = |value: u8| {
            let v = value as f32 / 255.0;
            if v <= 0.03928 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        let [r, g, b, _] = color.to_array();
        0.2126 * channel(r) + 0.7152 * channel(g) + 0.0722 * channel(b)
    }

    fn contrast(a: Color32, b: Color32) -> f32 {
        let (la, lb) = (relative_luminance(a), relative_luminance(b));
        let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
        (hi + 0.05) / (lo + 0.05)
    }

    /// Blends a color at `factor` opacity over `background`, like a frame
    /// filled with `color.gamma_multiply(factor)`.
    fn tint(color: Color32, background: Color32, factor: f32) -> Color32 {
        let [cr, cg, cb, _] = color.to_array();
        let [br, bg, bb, _] = background.to_array();
        let channel = |c: u8, b: u8| (c as f32 * factor + b as f32 * (1.0 - factor)).round() as u8;
        Color32::from_rgb(channel(cr, br), channel(cg, bg), channel(cb, bb))
    }

    #[test]
    fn muted_and_state_texts_keep_readable_contrast() {
        let white = Color32::from_rgb(0xff, 0xff, 0xff);
        let page = Color32::from_rgb(0xf3, 0xf5, 0xf8);
        let soft = Color32::from_rgb(0xed, 0xf2, 0xf8);
        let dark_surface = Color32::from_rgb(0x20, 0x26, 0x30);
        let dark_soft = Color32::from_rgb(0x2a, 0x33, 0x40);
        for bg in [white, page, soft] {
            let ratio = contrast(LIGHT_MUTED, bg);
            assert!(ratio >= 4.5, "muted {LIGHT_MUTED:?} on {bg:?}: {ratio}");
        }
        for bg in [dark_surface, dark_soft] {
            let ratio = contrast(DARK_MUTED, bg);
            assert!(ratio >= 4.5, "muted {DARK_MUTED:?} on {bg:?}: {ratio}");
        }
        for color in [SECONDARY, ERROR, WARNING, Color32::GRAY] {
            let light = state_text(color, false);
            assert_eq!(tag_text(color, false), light);
            for bg in [white, page, soft] {
                let ratio = contrast(light, bg);
                assert!(ratio >= 4.5, "state {light:?} on {bg:?}: {ratio}");
            }
            let ratio = contrast(light, tint(color, white, 0.13));
            assert!(ratio >= 4.5, "state {light:?} on light badge: {ratio}");
            let dark = state_text(color, true);
            assert_eq!(tag_text(color, true), dark);
            for bg in [dark_surface, dark_soft] {
                let ratio = contrast(dark, bg);
                assert!(ratio >= 4.5, "state {dark:?} on {bg:?}: {ratio}");
            }
            let ratio = contrast(dark, tint(color, dark_surface, 0.24));
            assert!(ratio >= 4.5, "state {dark:?} on dark badge: {ratio}");
        }
        // Accent badges keep the accent text rule.
        assert_eq!(tag_text(ACCENT, false), accent_text(ACCENT, false));
        assert_eq!(tag_text(ACCENT, true), accent_text(ACCENT, true));
    }

    #[test]
    fn painted_controls_take_focus_and_activate_with_keyboard() {
        let ctx = egui::Context::default();
        let mut focused = false;
        let mut clicked = false;
        let mut ring_drawn = false;
        for step in 0..3 {
            let events = match step {
                1 => vec![key_event(egui::Key::Tab)],
                2 => vec![key_event(egui::Key::Enter)],
                _ => Vec::new(),
            };
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(400.0, 200.0),
                )),
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                let response = pill_button(ui, "Tester", PillKind::Soft, ACCENT, true);
                if response.has_focus() {
                    focused = true;
                }
                if response.clicked() {
                    clicked = true;
                }
            });
            output.textures_delta.clear();
            if output.shapes.iter().any(|clipped| {
                matches!(&clipped.shape, egui::epaint::Shape::Rect(rect)
                    if rect.stroke.width == 2.0 && rect.stroke.color == ACCENT)
            }) {
                ring_drawn = true;
            }
        }
        assert!(focused, "the painted pill did not take keyboard focus");
        assert!(clicked, "Enter did not activate the focused pill");
        assert!(ring_drawn, "the focus ring was not painted");
    }

    fn key_event(key: egui::Key) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::default(),
        }
    }
}
