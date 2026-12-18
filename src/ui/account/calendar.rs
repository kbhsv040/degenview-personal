//! The month calendar of closed trades: one cell per day, the day's net result under its number.
//! A click picks a day and lists what closed on it. The month is the viewer's local month.

use super::overview::pnl_color;
use super::tab::AccountView;
use crate::i18n::{datetime, tr, tr_n};
use crate::model::paper::format;
use crate::model::trade_review::TradeReview;
use crate::ui::icons::Icon;
use crate::ui::kit;
use crate::ui::theme;
use degenview_market_core::calendar::{civil_from_days, days_from_civil};
use eframe::egui::{self, Align, Rect, Sense, Ui, pos2, vec2};
use std::collections::HashMap;

const DAY_MS: i64 = 86_400_000;
const CELL_HEIGHT: f32 = 58.0;
const CELL_GAP: f32 = 4.0;

#[derive(Default)]
pub struct CalendarState {
    month: Option<(i64, i64)>,
    selected: Option<i64>,
}

impl CalendarState {
    /// The calendar open on `year`/`month`, for a picture of a month with trades in it.
    #[cfg(test)]
    pub fn at_month(year: i64, month: i64) -> Self {
        Self {
            month: Some((year, month)),
            selected: None,
        }
    }
}

pub fn show(
    ui: &mut Ui,
    state: &mut CalendarState,
    view: &AccountView,
    _profile: &crate::model::account::AccountProfile,
    reviews: &[TradeReview],
) -> Option<String> {
    let now = crate::clock::now_ms();
    let offset = crate::service::system::timezone::local_utc_offset_secs(now);
    let today_date = (now + offset * 1_000).div_euclid(DAY_MS);
    let (today_year, today_month, _) = civil_from_days(today_date);
    let (mut year, mut month) = *state.month.get_or_insert((today_year, today_month));
    let currency = view.currency();
    let turned = month_header(ui, &mut year, &mut month, today_year, today_month);
    if turned {
        state.selected = None;
    }
    state.month = Some((year, month));

    let (month_net, month_count, month_wins) = month_results(reviews, year, month, offset);
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.label(kit::text(
            tr!("Month net"),
            kit::size::CAPTION + 0.5,
            kit::MEDIUM,
            theme::text_secondary(),
        ));
        ui.label(kit::text(
            &format::signed_money(month_net, currency),
            kit::size::HEADLINE,
            kit::BOLD,
            pnl_color(month_net),
        ));
        if month_count > 0 {
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                ui.label(kit::text(
                    &format!(
                        "{} · {}",
                        tr_n!(month_count, "{count} closed trade", "{count} closed trades"),
                        format!(
                            "{} {}",
                            tr!("Win rate"),
                            format::percent(month_wins as f64 / month_count as f64)
                        )
                    ),
                    kit::size::CAPTION + 0.5,
                    kit::REGULAR,
                    theme::text_secondary(),
                ));
            });
        }
    });

    let days = days_in_month(year, month);
    let first = days_from_civil(year, month, 1);
    let first_weekday = (first + 3).rem_euclid(7) as usize;
    let rows = (first_weekday + days as usize).div_ceil(7);
    let by_day = day_results(reviews, offset);

    ui.add_space(14.0);
    let width = ui.available_width();
    let cell_width = ((width - CELL_GAP * 6.0) / 7.0).max(36.0);
    let grid_height = 24.0 + rows as f32 * (CELL_HEIGHT + CELL_GAP);
    let (grid, _) = ui.allocate_exact_size(vec2(width, grid_height), Sense::hover());
    let painter = ui.painter().clone();

    for column in 0..7 {
        let rect = Rect::from_min_size(
            pos2(
                grid.left() + column as f32 * (cell_width + CELL_GAP),
                grid.top(),
            ),
            vec2(cell_width, 20.0),
        );
        painter.galley(
            pos2(rect.center().x - 4.0, rect.top()),
            kit::galley(
                ui,
                &datetime::weekday_initial(column),
                kit::size::CAPTION,
                kit::MEDIUM,
                theme::text_secondary(),
                f32::INFINITY,
            ),
            theme::text_secondary(),
        );
    }
    let top = grid.top() + 24.0;
    for row in 0..rows {
        for column in 0..7 {
            let index = row * 7 + column;
            if index < first_weekday {
                continue;
            }
            let day = index - first_weekday;
            if day >= days as usize {
                continue;
            }
            let date = first + day as i64;
            let (_, _, number) = civil_from_days(date);
            let rect = Rect::from_min_size(
                pos2(
                    grid.left() + column as f32 * (cell_width + CELL_GAP),
                    top + row as f32 * (CELL_HEIGHT + CELL_GAP),
                ),
                vec2(cell_width, CELL_HEIGHT),
            );
            let response = ui
                .interact(
                    rect,
                    ui.scope_id().with(("account-day", date)),
                    Sense::click(),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            let selected = state.selected == Some(date);
            let today = date == today_date;
            let day_net = by_day.get(&date).map(|(net, _)| *net);
            painter.rect_filled(
                rect,
                8.0,
                if selected {
                    theme::selected_tint(response.hovered())
                } else if response.hovered() {
                    theme::ink(18)
                } else if let Some(net) = day_net {
                    // A winning day is green, a losing one red, at a tint that keeps the text
                    // readable in both themes.
                    theme::with_alpha(pnl_color(net), 0.12)
                } else {
                    theme::card_fill(false)
                },
            );
            painter.rect_stroke(
                rect,
                8.0,
                egui::Stroke::new(
                    1.0,
                    if today {
                        theme::with_alpha(theme::text_secondary(), 0.55)
                    } else {
                        theme::card_border(false)
                    },
                ),
                egui::StrokeKind::Inside,
            );
            painter.galley(
                pos2(rect.left() + 7.0, rect.top() + 5.0),
                kit::galley(
                    ui,
                    &number.to_string(),
                    kit::size::CAPTION + 0.5,
                    kit::MEDIUM,
                    theme::text_primary(),
                    f32::INFINITY,
                ),
                theme::text_primary(),
            );
            if let Some((net, count)) = by_day.get(&date) {
                let text = format::signed_money(*net, currency);
                let galley = kit::galley(
                    ui,
                    &text,
                    kit::size::CAPTION,
                    kit::MEDIUM,
                    pnl_color(*net),
                    cell_width - 10.0,
                );
                painter.galley(
                    pos2(rect.left() + 6.0, rect.bottom() - 20.0),
                    galley,
                    pnl_color(*net),
                );
                if *count > 0 {
                    let count = kit::galley(
                        ui,
                        &tr_n!(*count, "{count} closed trade", "{count} closed trades"),
                        kit::size::CAPTION - 0.5,
                        kit::REGULAR,
                        theme::text_secondary(),
                        f32::INFINITY,
                    );
                    painter.galley(
                        pos2(rect.right() - count.size().x - 6.0, rect.top() + 6.0),
                        count,
                        theme::text_secondary(),
                    );
                }
            }
            if response.clicked() {
                state.selected = Some(date);
            }
        }
    }

    ui.add_space(18.0);
    let selected = state.selected;
    match selected {
        None => {
            ui.label(kit::text(
                tr!("Select a day to see what closed."),
                kit::size::BODY,
                kit::REGULAR,
                theme::text_secondary(),
            ));
        }
        Some(date) => {
            let (year, month, day) = civil_from_days(date);
            ui.label(kit::text(
                &datetime::weekday_month_day((year, month, day), true),
                kit::size::HEADLINE,
                kit::BOLD,
                theme::text_primary(),
            ));
            ui.add_space(6.0);
            let mut found = 0;
            let mut opened = None;
            for review in reviews {
                let local = (review.exit_timestamp + offset * 1_000).div_euclid(DAY_MS);
                if local != date {
                    continue;
                }
                found += 1;
                let net = review.net_pnl;
                let card = kit::card_frame(false).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(kit::text(
                            &review.instrument.written(),
                            kit::size::BODY,
                            kit::MEDIUM,
                            theme::text_primary(),
                        ));
                        ui.label(kit::text(
                            review.side.badge_text(),
                            kit::size::CAPTION,
                            kit::BOLD,
                            theme::text_secondary(),
                        ));
                        if review.closes > 1 {
                            ui.label(kit::text(
                                &format!("×{}", review.closes),
                                kit::size::CAPTION,
                                kit::REGULAR,
                                theme::text_tertiary(),
                            ));
                        }
                        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                            ui.label(kit::text(
                                format::signed_money(net, currency),
                                kit::size::BODY,
                                kit::MEDIUM,
                                pnl_color(net),
                            ));
                        });
                    });
                });
                let response = ui
                    .interact(
                        card.response.rect,
                        egui::Id::unique(("calendar-review", review.id.clone())),
                        egui::Sense::click(),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                if response.clicked() {
                    opened = Some(review.id.clone());
                }
                ui.add_space(4.0);
            }
            if let Some(id) = opened {
                return Some(id);
            }
            if found == 0 {
                ui.label(kit::text(
                    tr!("No trades yet closed that day."),
                    kit::size::BODY,
                    kit::REGULAR,
                    theme::text_secondary(),
                ));
            }
        }
    }
    None
}

fn month_header(
    ui: &mut Ui,
    year: &mut i64,
    month: &mut i64,
    today_year: i64,
    today_month: i64,
) -> bool {
    let mut turned = false;
    ui.horizontal(|ui| {
        ui.label(kit::text(
            &datetime::month_year(*year, *month),
            kit::size::HEADLINE,
            kit::BOLD,
            theme::text_primary(),
        ));
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            if icons_button(ui, Icon::ChevronRight, tr!("Go to next month")).clicked() {
                *month += 1;
                if *month > 12 {
                    *month = 1;
                    *year += 1;
                }
                turned = true;
            }
            if icons_button(ui, Icon::ChevronLeft, tr!("Go to previous month")).clicked() {
                *month -= 1;
                if *month < 1 {
                    *month = 12;
                    *year -= 1;
                }
                turned = true;
            }
            if (*year, *month) != (today_year, today_month)
                && kit::push_button(ui, None, tr!("Today"), true).clicked()
            {
                *year = today_year;
                *month = today_month;
                turned = true;
            }
        });
    });
    turned
}

fn icons_button(ui: &mut Ui, icon: Icon, tooltip: &str) -> egui::Response {
    crate::ui::icons::button(ui, icon, 18.0, theme::text_secondary(), tooltip)
}

fn days_in_month(year: i64, month: i64) -> u32 {
    let next = if month == 12 {
        days_from_civil(year + 1, 1, 1)
    } else {
        days_from_civil(year, month + 1, 1)
    };
    (next - days_from_civil(year, month, 1)) as u32
}

fn month_results(
    reviews: &[TradeReview],
    year: i64,
    month: i64,
    offset: i64,
) -> (f64, usize, usize) {
    let mut net = 0.0;
    let mut count = 0;
    let mut wins = 0;
    for review in reviews {
        let date = (review.exit_timestamp + offset * 1_000).div_euclid(DAY_MS);
        let (review_year, review_month, _) = civil_from_days(date);
        if (review_year, review_month) != (year, month) {
            continue;
        }
        net += review.net_pnl;
        count += 1;
        if review.net_pnl > 0.0 {
            wins += 1;
        }
    }
    (net, count, wins)
}

fn day_results(reviews: &[TradeReview], offset: i64) -> HashMap<i64, (f64, usize)> {
    let mut map: HashMap<i64, (f64, usize)> = HashMap::new();
    for review in reviews {
        let day = (review.exit_timestamp + offset * 1_000).div_euclid(DAY_MS);
        let entry = map.entry(day).or_insert((0.0, 0));
        entry.0 += review.net_pnl;
        entry.1 += 1;
    }
    map
}
