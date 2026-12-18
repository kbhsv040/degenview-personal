//! The profile's pictures: a round avatar with a monogram behind it while the file loads, and a
//! wallpaper that is either the chosen photograph or a quiet field in the account's accent.

use crate::model::account::AccountProfile;
use crate::ui::kit;
use crate::ui::theme;
use eframe::egui::{self, Color32, Rect, Ui, Vec2};

pub(super) fn accent(profile: &AccountProfile) -> Color32 {
    profile
        .accent_rgb()
        .map(|[red, green, blue]| Color32::from_rgb(red, green, blue))
        .unwrap_or(theme::UP)
}

pub(super) fn avatar(ui: &Ui, rect: Rect, profile: &AccountProfile, fallback: &str) {
    kit::monogram_with(ui, rect, fallback, 0.42, Some(kit::BOLD));
    if let Some(path) = &profile.avatar {
        egui::Image::new(file_uri(path))
            .fit_to_exact_size(rect.size())
            .corner_radius((rect.width() / 2.0) as u8)
            .paint_at(ui, rect);
    }
}

pub(super) fn wallpaper(ui: &Ui, rect: Rect, profile: &AccountProfile) {
    let color = accent(profile);
    let painter = ui.painter();
    painter.rect_filled(rect, 0.0, color.gamma_multiply(0.55));
    painter.circle_filled(
        rect.right_top() + Vec2::new(-rect.width() * 0.12, rect.height() * 0.55),
        rect.width() * 0.42,
        theme::with_alpha_byte(color, 70),
    );
    painter.circle_filled(
        rect.left_bottom() + Vec2::new(rect.width() * 0.14, -rect.height() * 0.08),
        rect.width() * 0.24,
        Color32::from_black_alpha(18),
    );
    if let Some(path) = &profile.wallpaper {
        egui::Image::new(file_uri(path))
            .fit_to_exact_size(rect.size())
            .paint_at(ui, rect);
    }
}

pub(super) fn preview(ui: &Ui, rect: Rect, path: Option<&std::path::Path>, radius: f32) {
    let painter = ui.painter();
    painter.rect_filled(rect, radius, theme::well_fill());
    if let Some(path) = path {
        egui::Image::new(file_uri(path))
            .fit_to_exact_size(rect.size())
            .corner_radius(radius as u8)
            .paint_at(ui, rect);
    } else {
        painter.rect_stroke(
            rect,
            radius,
            egui::Stroke::new(1.0, theme::card_border(false)),
            egui::StrokeKind::Inside,
        );
    }
}

fn file_uri(path: &std::path::Path) -> String {
    format!("file://{}", path.to_string_lossy())
}
