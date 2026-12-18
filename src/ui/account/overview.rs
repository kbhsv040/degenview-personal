//! The Account overview: who the account is, what it is worth now, the trades that are open, and
//! the last ones that closed. The figures are the paper panel's own strip, so the tab never
//! disagrees with the program about what the account is worth.

use super::art;
use super::tab::{AccountView, PositionRow};
use crate::i18n::{tr, tr_n};
use crate::model::account::AccountProfile;
use crate::model::paper::format::{self, PnlTone};
use crate::model::paper::{PaperAccountMetrics, PaperCurrency, PaperPositionSide};
use crate::trading::model::StatTone;
use crate::trading::paper::stats;
use crate::ui::kit;
use crate::ui::theme;
use eframe::egui::{self, Align, Color32, Rect, Sense, Ui, Vec2, pos2, vec2};

const HERO_HEIGHT: f32 = 196.0;
const STAT_HEIGHT: f32 = 82.0;
/// From this width the two lists sit beside each other instead of one under the other.
const TWO_COLUMNS_AT: f32 = 1120.0;

/// Draws the overview and returns the review whose row the person clicked, if any.
pub fn show(ui: &mut Ui, view: &AccountView, profile: &AccountProfile) -> Option<String> {
    let Some(account) = view.account.as_ref() else {
        return None;
    };
    let currency = account.base_currency;
    hero(ui, view, profile, currency);
    ui.add_space(14.0);
    strip(ui, view.metrics.as_ref(), currency);
    ui.add_space(8.0);
    context_line(ui, view, currency);
    ui.add_space(20.0);

    if ui.available_width() >= TWO_COLUMNS_AT {
        let mut opened = None;
        ui.columns(2, |columns| {
            live_now(&mut columns[0], view, currency);
            opened = recent_trades(&mut columns[1], view, currency);
        });
        opened
    } else {
        live_now(ui, view, currency);
        ui.add_space(20.0);
        recent_trades(ui, view, currency)
    }
}

fn hero(ui: &mut Ui, view: &AccountView, profile: &AccountProfile, currency: PaperCurrency) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, HERO_HEIGHT), Sense::hover());
    let clip = ui.clip_rect();
    ui.set_clip_rect(clip.intersect(rect));
    art::wallpaper(ui, rect, profile);
    let painter = ui.painter().clone();
    painter.rect_filled(rect, 16.0, Color32::from_black_alpha(110));
    painter.rect_stroke(
        rect,
        16.0,
        egui::Stroke::new(1.0, Color32::from_white_alpha(26)),
        egui::StrokeKind::Inside,
    );

    let avatar = Rect::from_min_size(rect.min + vec2(26.0, 30.0), Vec2::splat(72.0));
    art::avatar(ui, avatar, profile, &profile.handle_text());

    let name = view.account.as_ref().map_or_else(
        || tr!("Paper account").to_owned(),
        |account| profile.name(&account.name).to_owned(),
    );
    painter.galley(
        pos2(avatar.right() + 18.0, avatar.top() - 3.0),
        kit::galley(
            ui,
            &name,
            kit::size::TITLE2 + 1.0,
            kit::BOLD,
            Color32::WHITE,
            f32::INFINITY,
        ),
        Color32::WHITE,
    );
    painter.galley(
        pos2(avatar.right() + 18.0, avatar.top() + 34.0),
        kit::galley(
            ui,
            &format!("@{}", profile.handle_text()),
            kit::size::BODY,
            kit::REGULAR,
            Color32::from_white_alpha(190),
            f32::INFINITY,
        ),
        Color32::from_white_alpha(190),
    );
    ui.set_clip_rect(clip);
    let badge = format!("{} · {}", currency.code(), tr!("Paper"));
    painter.galley(
        pos2(avatar.right() + 18.0, avatar.bottom() - 21.0),
        kit::galley(
            ui,
            &badge,
            kit::size::CAPTION + 0.5,
            kit::MEDIUM,
            Color32::from_white_alpha(170),
            f32::INFINITY,
        ),
        Color32::from_white_alpha(170),
    );

    let equity = view.metrics.as_ref().map_or(0.0, |metrics| metrics.equity);
    let equity_caption = kit::galley(
        ui,
        tr!("Equity"),
        kit::size::CAPTION + 0.5,
        kit::MEDIUM,
        Color32::from_white_alpha(170),
        f32::INFINITY,
    );
    painter.galley(
        pos2(
            rect.right() - 26.0 - equity_caption.size().x,
            rect.top() + 34.0,
        ),
        equity_caption,
        Color32::from_white_alpha(170),
    );
    let equity_text = format::money(equity, currency);
    let galley = kit::galley(
        ui,
        &equity_text,
        kit::size::TITLE2 + 10.0,
        kit::BOLD,
        Color32::WHITE,
        f32::INFINITY,
    );
    painter.galley(
        pos2(rect.right() - 26.0 - galley.size().x, rect.top() + 56.0),
        galley,
        Color32::WHITE,
    );
    let pnl = format::signed_money(view.total_pnl, currency);
    let pnl_galley = kit::galley(
        ui,
        &pnl,
        kit::size::HEADLINE,
        kit::MEDIUM,
        hero_tone(view.total_pnl),
        f32::INFINITY,
    );
    painter.galley(
        pos2(
            rect.right() - 26.0 - pnl_galley.size().x,
            rect.top() + 112.0,
        ),
        pnl_galley,
        hero_tone(view.total_pnl),
    );
    let caption = kit::galley(
        ui,
        tr!("Total result"),
        kit::size::CAPTION + 0.5,
        kit::REGULAR,
        Color32::from_white_alpha(160),
        f32::INFINITY,
    );
    painter.galley(
        pos2(rect.right() - 26.0 - caption.size().x, rect.top() + 144.0),
        caption,
        Color32::from_white_alpha(160),
    );

    if !view.positions.is_empty() {
        let dot = pos2(rect.left() + 34.0, rect.bottom() - 27.0);
        painter.circle_filled(dot, 4.0, theme::UP);
        painter.galley(
            pos2(dot.x + 10.0, dot.y - 7.0),
            kit::galley(
                ui,
                &tr_n!(
                    view.positions.len(),
                    "{count} position open",
                    "{count} positions open"
                ),
                kit::size::CAPTION + 0.5,
                kit::MEDIUM,
                Color32::from_white_alpha(200),
                f32::INFINITY,
            ),
            Color32::from_white_alpha(200),
        );
    }
}

/// The paper panel's own figures: Balance, Realized P&L, Available, Margin used and Margin
/// buffer, in as many columns as the width affords.
fn strip(ui: &mut Ui, metrics: Option<&PaperAccountMetrics>, currency: PaperCurrency) {
    let strip = stats::stats(metrics, currency);
    let gap = 10.0;
    let available = ui.available_width();
    let per_row = if available >= 980.0 {
        5
    } else if available >= 620.0 {
        3
    } else {
        2
    };
    let width = ((available - gap * (per_row - 1) as f32) / per_row as f32).max(120.0);
    for (index, chunk) in strip.cells.chunks(per_row).enumerate() {
        if index > 0 {
            ui.add_space(8.0);
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for cell in chunk {
                ui.allocate_ui_with_layout(
                    vec2(width, STAT_HEIGHT),
                    egui::Layout::top_down(Align::Min),
                    |ui| {
                        stat_card(
                            ui,
                            &cell.title,
                            &cell.value,
                            stat_color(cell.tone),
                            &cell.help,
                        );
                    },
                );
            }
        });
    }
}

fn stat_card(ui: &mut Ui, label: &str, value: &str, color: Color32, help: &str) {
    kit::card_frame(false).show(ui, |ui| {
        ui.set_min_size(vec2(ui.available_width(), STAT_HEIGHT - 24.0));
        ui.vertical(|ui| {
            ui.add(
                egui::Label::new(kit::text(
                    label,
                    kit::size::CAPTION + 0.5,
                    kit::REGULAR,
                    theme::text_secondary(),
                ))
                .truncate(),
            )
            .on_hover_text(help);
            ui.add_space(6.0);
            ui.add(
                egui::Label::new(kit::text(value, kit::size::HEADLINE, kit::BOLD, color))
                    .truncate(),
            )
            .on_hover_text(help);
        });
    });
}

fn context_line(ui: &mut Ui, view: &AccountView, currency: PaperCurrency) {
    let win_rate = view.win_rate.map_or_else(
        || tr!("No trades yet").to_owned(),
        |rate| format::percent(rate),
    );
    ui.horizontal_wrapped(|ui| {
        ui.label(kit::text(
            tr!(
                "Today {today} · Win rate {rate} · Unrealized {open}",
                today = format::signed_money(view.day_pnl, currency),
                rate = win_rate,
                open = format::signed_money(view.unrealized, currency)
            ),
            kit::size::CAPTION + 0.5,
            kit::REGULAR,
            theme::text_secondary(),
        ));
    });
}

fn live_now(ui: &mut Ui, view: &AccountView, currency: PaperCurrency) {
    section_heading(ui, tr!("Live now"), view.positions.len());
    ui.add_space(8.0);
    if view.positions.is_empty() {
        quiet_line(ui, tr!("Nothing is open."));
        return;
    }
    for row in &view.positions {
        position_row(ui, row, currency);
        ui.add_space(6.0);
    }
}

fn recent_trades(ui: &mut Ui, view: &AccountView, currency: PaperCurrency) -> Option<String> {
    section_heading(ui, tr!("Latest trades"), view.groups.len());
    ui.add_space(8.0);
    if view.groups.is_empty() {
        quiet_line(ui, tr!("Nothing has closed yet."));
        return None;
    }
    let mut opened = None;
    for group in view.groups.iter().take(6) {
        if trade_row(ui, group, currency) {
            opened = Some(group.id.clone());
        }
        ui.add_space(6.0);
    }
    opened
}

/// One closed trade; true when it was clicked.
fn trade_row(
    ui: &mut Ui,
    group: &crate::model::trade_review::TradeGroup,
    currency: PaperCurrency,
) -> bool {
    let pnl = group.net_pnl;
    let tone = pnl_color(pnl);
    let offset = crate::service::system::timezone::local_utc_offset_secs(crate::clock::now_ms());
    let card = kit::card_frame(false).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(kit::text(
                &group.instrument().written(),
                kit::size::BODY,
                kit::MEDIUM,
                theme::text_primary(),
            ));
            ui.label(kit::text(
                group.side().badge_text(),
                kit::size::CAPTION,
                kit::BOLD,
                theme::text_secondary(),
            ));
            if group.trades.len() > 1 {
                ui.label(kit::text(
                    &format!("×{}", group.trades.len()),
                    kit::size::CAPTION,
                    kit::REGULAR,
                    theme::text_tertiary(),
                ));
            }
            ui.label(kit::text(
                format::timestamp(group.exit_timestamp, offset),
                kit::size::CAPTION,
                kit::REGULAR,
                theme::text_secondary(),
            ));
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                ui.label(kit::text(
                    format::signed_money(pnl, currency),
                    kit::size::BODY,
                    kit::MEDIUM,
                    tone,
                ));
            });
        });
    });
    ui.interact(
        card.response.rect,
        egui::Id::unique(("overview-trade", group.id.clone())),
        Sense::click(),
    )
    .on_hover_cursor(egui::CursorIcon::PointingHand)
    .clicked()
}

fn position_row(ui: &mut Ui, row: &PositionRow, currency: PaperCurrency) {
    let position = &row.position;
    let tone = pnl_color(row.unrealized);
    kit::card_frame(false).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(kit::text(
                &position.instrument.written(),
                kit::size::BODY,
                kit::MEDIUM,
                theme::text_primary(),
            ));
            ui.label(kit::text(
                position.side().badge_text(),
                kit::size::CAPTION,
                kit::BOLD,
                side_color(position.side()),
            ));
            ui.add_space(6.0);
            ui.label(kit::text(
                tr!(
                    "{quantity} at {entry}",
                    quantity = format::quantity(position.quantity(), &position.instrument),
                    entry = format::price(position.average_entry_price, &position.instrument)
                ),
                kit::size::CAPTION + 0.5,
                kit::REGULAR,
                theme::text_secondary(),
            ));
            if let Some(mark) = row.mark {
                ui.label(kit::text(
                    tr!(
                        "Current {price}",
                        price = format::price(mark, &position.instrument)
                    ),
                    kit::size::CAPTION + 0.5,
                    kit::REGULAR,
                    theme::text_secondary(),
                ));
            }
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                ui.label(kit::text(
                    format::signed_money(row.unrealized, currency),
                    kit::size::BODY,
                    kit::MEDIUM,
                    tone,
                ));
                if let Some(ratio) = row.return_ratio {
                    ui.label(kit::text(
                        format::signed_percent(ratio),
                        kit::size::CAPTION,
                        kit::REGULAR,
                        tone,
                    ));
                }
            });
        });
    });
}

fn section_heading(ui: &mut Ui, title: &str, count: usize) {
    ui.horizontal(|ui| {
        ui.label(kit::text(
            title,
            kit::size::HEADLINE,
            kit::BOLD,
            theme::text_primary(),
        ));
        if count > 0 {
            ui.label(kit::text(
                &count.to_string(),
                kit::size::CAPTION + 0.5,
                kit::MEDIUM,
                theme::text_secondary(),
            ));
        }
    });
}

fn quiet_line(ui: &mut Ui, text: &str) {
    ui.label(kit::text(
        text,
        kit::size::BODY,
        kit::REGULAR,
        theme::text_secondary(),
    ));
}

fn stat_color(tone: StatTone) -> Color32 {
    match tone {
        StatTone::Neutral => theme::text_primary(),
        StatTone::Profit => theme::UP,
        StatTone::Loss | StatTone::Critical => theme::DOWN,
        StatTone::Thin => theme::ORANGE,
    }
}

pub(super) fn pnl_color(value: f64) -> Color32 {
    match format::pnl_tone(value) {
        PnlTone::Profit => theme::UP,
        PnlTone::Loss => theme::DOWN,
        PnlTone::Flat => theme::text_secondary(),
    }
}

fn hero_tone(value: f64) -> Color32 {
    match format::pnl_tone(value) {
        PnlTone::Profit => Color32::from_rgb(80, 236, 160),
        PnlTone::Loss => Color32::from_rgb(255, 130, 130),
        PnlTone::Flat => Color32::from_white_alpha(200),
    }
}

fn side_color(side: PaperPositionSide) -> Color32 {
    if side.is_long() {
        theme::UP
    } else {
        theme::DOWN
    }
}
