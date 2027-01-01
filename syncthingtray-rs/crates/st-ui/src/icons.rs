//! Small line icons drawn with the egui painter.
//!
//! The interface uses no image files or icon fonts: every icon is a set of
//! strokes in a 24x24 box, so it stays sharp at any size and follows the theme
//! color (or the custom accent).

use egui::{Color32, CornerRadius, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui};

use crate::theme;

/// Icon shown in the sidebar, header, cards and empty states.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Home,
    Folder,
    Devices,
    Journal,
    Settings,
    Pause,
    Play,
    Refresh,
    Globe,
    Download,
    File,
    Check,
    Alert,
    Sparkle,
    Close,
    ChevronRight,
    Pencil,
    Plus,
    Search,
    Monitor,
    Sun,
    Moon,
    Info,
    Heart,
    Qr,
}

/// Paints `icon` inside `rect` (a square) using `color`.
pub fn paint(painter: &egui::Painter, rect: Rect, icon: Icon, color: Color32) {
    let k = rect.width() / 24.0;
    let p = |x: f32, y: f32| egui::pos2(rect.left() + x * k, rect.top() + y * k);
    let sw = (1.85 * k).max(1.25);
    let stroke = Stroke::new(sw, color);
    let line = |a: Pos2, b: Pos2| painter.line_segment([a, b], stroke);
    let path = |points: &[Pos2]| {
        painter.add(egui::Shape::line(points.to_vec(), stroke));
    };
    let circle = |center: Pos2, radius: f32| {
        painter.circle_stroke(center, radius * k, stroke);
    };
    let rounded = |x0: f32, y0: f32, x1: f32, y1: f32, radius: f32| {
        painter.rect_stroke(
            Rect::from_min_max(p(x0, y0), p(x1, y1)),
            CornerRadius::same((radius * k).round().max(1.0) as u8),
            stroke,
            StrokeKind::Inside,
        );
    };

    match icon {
        Icon::Home => {
            path(&[p(3.2, 11.2), p(12.0, 3.8), p(20.8, 11.2)]);
            path(&[
                p(5.6, 9.8),
                p(5.6, 20.0),
                p(9.6, 20.0),
                p(9.6, 14.2),
                p(14.4, 14.2),
                p(14.4, 20.0),
                p(18.4, 20.0),
                p(18.4, 9.8),
            ]);
        }
        Icon::Folder => {
            path(&[
                p(3.0, 19.0),
                p(3.0, 6.2),
                p(9.2, 6.2),
                p(11.6, 8.8),
                p(21.0, 8.8),
                p(21.0, 19.0),
                p(3.0, 19.0),
            ]);
        }
        Icon::Devices => {
            rounded(2.8, 4.8, 15.4, 14.2, 1.8);
            line(p(9.1, 14.2), p(9.1, 18.0));
            line(p(5.8, 18.0), p(12.4, 18.0));
            rounded(16.0, 8.0, 21.6, 20.4, 2.2);
            painter.circle_filled(p(18.8, 17.8), (1.0 * k).max(0.8), color);
        }
        Icon::Journal => {
            rounded(5.0, 3.0, 19.0, 21.0, 2.4);
            line(p(8.6, 8.0), p(15.4, 8.0));
            line(p(8.6, 12.0), p(15.4, 12.0));
            line(p(8.6, 16.0), p(13.2, 16.0));
        }
        Icon::Settings => {
            // Cog with eight rounded teeth and a centre hole, drawn as one
            // closed outline so it stays clean at header size.
            let center = p(12.0, 12.0);
            let tip = 9.2 * k;
            let root = 6.7 * k;
            let mut points = Vec::new();
            for index in 0..8 {
                let base = index as f32 * std::f32::consts::TAU / 8.0;
                for step in 0..=2 {
                    let angle = base - 0.34 + 0.085 * step as f32;
                    points.push(center + egui::vec2(angle.cos() * root, angle.sin() * root));
                }
                for step in 0..=4 {
                    let angle = base - 0.14 + 0.07 * step as f32;
                    points.push(center + egui::vec2(angle.cos() * tip, angle.sin() * tip));
                }
                for step in 0..=2 {
                    let angle = base + 0.17 + 0.085 * step as f32;
                    points.push(center + egui::vec2(angle.cos() * root, angle.sin() * root));
                }
            }
            points.push(points[0]);
            painter.add(egui::Shape::line(points, stroke));
            circle(center, 2.55);
        }
        Icon::Pause => {
            let radius = CornerRadius::same((1.8 * k).round().max(1.0) as u8);
            painter.rect_filled(Rect::from_min_max(p(6.4, 5.0), p(9.8, 19.0)), radius, color);
            painter.rect_filled(
                Rect::from_min_max(p(14.2, 5.0), p(17.6, 19.0)),
                radius,
                color,
            );
        }
        Icon::Play => {
            painter.add(egui::Shape::convex_polygon(
                vec![p(7.8, 4.8), p(19.2, 12.0), p(7.8, 19.2)],
                color,
                Stroke::NONE,
            ));
        }
        Icon::Refresh => {
            let center = p(12.0, 12.0);
            let radius = 7.7 * k;
            let start: f32 = -0.55;
            let end = start + std::f32::consts::TAU * 0.80;
            let mut points = Vec::with_capacity(29);
            for index in 0..=28 {
                let angle = start + (end - start) * index as f32 / 28.0;
                points.push(center + egui::vec2(angle.cos() * radius, angle.sin() * radius));
            }
            let tip = *points.last().expect("arc has points");
            let direction = egui::vec2(-end.sin(), end.cos());
            let normal = egui::vec2(-direction.y, direction.x);
            let back = tip - direction * (3.2 * k);
            line(tip, back + normal * (2.7 * k));
            line(tip, back - normal * (2.7 * k));
            painter.add(egui::Shape::line(points, stroke));
        }
        Icon::Globe => {
            let center = p(12.0, 12.0);
            circle(center, 8.8);
            let mut meridian = Vec::with_capacity(37);
            for index in 0..=36 {
                let angle = index as f32 * std::f32::consts::TAU / 36.0;
                meridian.push(center + egui::vec2(angle.cos() * 3.9 * k, angle.sin() * 8.8 * k));
            }
            painter.add(egui::Shape::line(meridian, stroke));
            line(p(3.4, 12.0), p(20.6, 12.0));
        }
        Icon::Download => {
            line(p(12.0, 3.8), p(12.0, 15.2));
            path(&[p(7.8, 11.0), p(12.0, 15.2), p(16.2, 11.0)]);
            path(&[p(4.0, 16.2), p(4.0, 19.8), p(20.0, 19.8), p(20.0, 16.2)]);
        }
        Icon::File => {
            path(&[
                p(6.4, 3.4),
                p(13.6, 3.4),
                p(18.6, 8.4),
                p(18.6, 20.6),
                p(6.4, 20.6),
                p(6.4, 3.4),
            ]);
            path(&[p(13.6, 3.4), p(13.6, 8.4), p(18.6, 8.4)]);
            line(p(9.2, 12.6), p(15.2, 12.6));
            line(p(9.2, 16.2), p(13.4, 16.2));
        }
        Icon::Check => {
            path(&[p(5.0, 12.4), p(9.8, 17.2), p(19.4, 7.0)]);
        }
        Icon::Alert => {
            circle(p(12.0, 12.0), 8.8);
            line(p(12.0, 7.4), p(12.0, 13.0));
            painter.circle_filled(p(12.0, 16.4), (1.05 * k).max(0.8), color);
        }
        Icon::Sparkle => {
            path(&[
                p(12.0, 3.0),
                p(14.2, 9.8),
                p(21.0, 12.0),
                p(14.2, 14.2),
                p(12.0, 21.0),
                p(9.8, 14.2),
                p(3.0, 12.0),
                p(9.8, 9.8),
                p(12.0, 3.0),
            ]);
        }
        Icon::Close => {
            line(p(6.0, 6.0), p(18.0, 18.0));
            line(p(18.0, 6.0), p(6.0, 18.0));
        }
        Icon::ChevronRight => {
            path(&[p(9.2, 5.4), p(15.8, 12.0), p(9.2, 18.6)]);
        }
        Icon::Pencil => {
            path(&[
                p(4.2, 19.8),
                p(4.8, 15.6),
                p(15.4, 5.0),
                p(19.0, 8.6),
                p(8.4, 19.2),
                p(4.2, 19.8),
            ]);
            line(p(13.2, 7.2), p(16.8, 10.8));
        }
        Icon::Plus => {
            line(p(12.0, 4.8), p(12.0, 19.2));
            line(p(4.8, 12.0), p(19.2, 12.0));
        }
        Icon::Search => {
            circle(p(10.7, 10.7), 6.2);
            line(p(15.4, 15.4), p(20.2, 20.2));
        }
        Icon::Monitor => {
            rounded(3.0, 4.5, 21.0, 15.5, 2.0);
            line(p(12.0, 15.5), p(12.0, 19.2));
            line(p(8.0, 19.4), p(16.0, 19.4));
        }
        Icon::Sun => {
            let center = p(12.0, 12.0);
            circle(center, 4.0);
            for index in 0..8 {
                let angle = index as f32 * std::f32::consts::TAU / 8.0;
                let (sin, cos) = angle.sin_cos();
                let inner = center + egui::vec2(cos * 6.3 * k, sin * 6.3 * k);
                let outer = center + egui::vec2(cos * 9.0 * k, sin * 9.0 * k);
                painter.line_segment([inner, outer], stroke);
            }
        }
        Icon::Moon => {
            // Crescent: the visible part of a circle cut by an offset circle.
            let center = p(12.0, 12.0);
            let cut = p(16.5, 9.5);
            let mut points = Vec::with_capacity(64);
            for step in 0..=36 {
                let angle = 0.635 + (4.0 / 36.0) * step as f32;
                points.push(center + egui::vec2(angle.cos() * 8.0 * k, angle.sin() * 8.0 * k));
            }
            for step in 0..=24 {
                let angle = 1.308 + (2.652 / 24.0) * step as f32;
                points.push(cut + egui::vec2(angle.cos() * 7.5 * k, angle.sin() * 7.5 * k));
            }
            points.push(points[0]);
            painter.add(egui::Shape::line(points, stroke));
        }
        Icon::Info => {
            circle(p(12.0, 12.0), 8.8);
            line(p(12.0, 11.0), p(12.0, 16.4));
            painter.circle_filled(p(12.0, 7.8), (1.05 * k).max(0.8), color);
        }
        Icon::Heart => {
            path(&[
                p(12.0, 20.2),
                p(10.7, 18.6),
                p(7.0, 15.4),
                p(4.8, 12.2),
                p(3.6, 9.2),
                p(5.4, 5.6),
                p(8.7, 5.4),
                p(10.6, 5.4),
                p(11.6, 6.8),
                p(12.0, 8.6),
                p(12.4, 6.8),
                p(13.4, 5.4),
                p(15.3, 5.4),
                p(18.6, 5.6),
                p(20.4, 9.2),
                p(19.2, 12.2),
                p(17.0, 15.4),
                p(13.3, 18.6),
                p(12.0, 20.2),
            ]);
        }
        Icon::Qr => {
            // Three finder squares and a few modules, like a QR code.
            rounded(3.4, 3.4, 10.2, 10.2, 1.4);
            rounded(13.8, 3.4, 20.6, 10.2, 1.4);
            rounded(3.4, 13.8, 10.2, 20.6, 1.4);
            painter.rect_filled(
                Rect::from_min_max(p(6.0, 6.0), p(7.6, 7.6)),
                CornerRadius::ZERO,
                color,
            );
            painter.rect_filled(
                Rect::from_min_max(p(16.4, 6.0), p(18.0, 7.6)),
                CornerRadius::ZERO,
                color,
            );
            painter.rect_filled(
                Rect::from_min_max(p(6.0, 16.4), p(7.6, 18.0)),
                CornerRadius::ZERO,
                color,
            );
            painter.rect_filled(
                Rect::from_min_max(p(13.8, 13.8), p(15.6, 15.6)),
                CornerRadius::ZERO,
                color,
            );
            painter.rect_filled(
                Rect::from_min_max(p(17.6, 13.8), p(20.6, 15.4)),
                CornerRadius::ZERO,
                color,
            );
            painter.rect_filled(
                Rect::from_min_max(p(13.8, 17.4), p(15.6, 20.6)),
                CornerRadius::ZERO,
                color,
            );
            painter.rect_filled(
                Rect::from_min_max(p(17.8, 18.2), p(20.6, 20.6)),
                CornerRadius::ZERO,
                color,
            );
        }
    }
}

/// Draws a standalone icon of `size` pixels.
pub fn icon(ui: &mut Ui, icon: Icon, size: f32, color: Color32) -> Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(size, size), Sense::hover());
    if ui.is_rect_visible(rect) {
        paint(ui.painter(), rect, icon, color);
    }
    response
}

/// Pastel rounded square with a centered icon, used at the start of list rows.
pub fn icon_tile(ui: &mut Ui, icon: Icon, fg: Color32, bg: Color32, size: f32) -> Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(size, size), Sense::hover());
    if ui.is_rect_visible(rect) {
        let radius = (size * 0.30).round().clamp(8.0, 14.0) as u8;
        ui.painter()
            .rect_filled(rect, CornerRadius::same(radius), bg);
        let inner = size * 0.52;
        let icon_rect = Rect::from_center_size(rect.center(), egui::vec2(inner, inner));
        paint(ui.painter(), icon_rect, icon, fg);
    }
    response
}

/// Application logo: a rounded accent square with two white sync arrows.
pub fn brand(ui: &mut Ui, size: f32, accent: Color32) -> Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(size, size), Sense::hover());
    if ui.is_rect_visible(rect) {
        let radius = (size * 0.30).round() as u8;
        ui.painter()
            .rect_filled(rect, CornerRadius::same(radius), accent);
        let fg = theme::on_accent(accent);
        let inner = size * 0.64;
        let icon_rect = Rect::from_center_size(rect.center(), egui::vec2(inner, inner));
        paint(ui.painter(), icon_rect, Icon::Refresh, fg);
    }
    response
}

/// Round icon button of the header (pause, settings, avatar...). It has a
/// light soft background, like the circular controls of the reference design.
pub fn round_button(
    ui: &mut Ui,
    icon: Icon,
    tooltip: &str,
    enabled: bool,
    accent: Color32,
) -> Response {
    let size = 36.0;
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(size, size),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    if ui.is_rect_visible(rect) {
        let visuals = ui.visuals();
        let rest = visuals.widgets.inactive.weak_bg_fill;
        let fill = if !enabled {
            rest.gamma_multiply(0.55)
        } else if response.is_pointer_button_down_on() {
            accent.gamma_multiply(0.24)
        } else if response.hovered() {
            accent.gamma_multiply(0.14)
        } else {
            rest
        };
        let painter = ui.painter();
        painter.circle_filled(rect.center(), size / 2.0, fill);
        let fg = if enabled {
            visuals.text_color()
        } else {
            theme::muted_text(ui)
        };
        let inner = 18.0;
        let icon_rect = Rect::from_center_size(rect.center(), egui::vec2(inner, inner));
        paint(painter, icon_rect, icon, fg);
        if enabled && response.has_focus() {
            painter.circle_stroke(
                rect.center(),
                size / 2.0 + 2.0,
                egui::Stroke::new(2.0, accent),
            );
        }
    }
    let response = if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    };
    if tooltip.is_empty() {
        response
    } else {
        response.on_hover_text(tooltip)
    }
}
