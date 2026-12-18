//! The review sheet: what a closed trade did, how it ended, and the note and tags the person
//! keeps about it. The numbers come from the paper engine via [`TradeReview`]; saving writes the
//! review only and never touches the account.

use super::overview::pnl_color;
use super::shot;
use crate::i18n::tr;
use crate::model::paper::PaperCurrency;
use crate::model::paper::format;
use crate::model::trade_review::{ExitReason, TradeOutcome, TradeReview};
use crate::ui::icons::Icon;
use crate::ui::kit;
use crate::ui::theme;
use eframe::egui::{self, Align, Id, Sense, Stroke, TextureHandle, Ui, vec2};
use std::collections::HashMap;

const WIDTH: f32 = 520.0;

/// What the person asked of the sheet.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Outcome {
    pub close: bool,
    pub save: bool,
    pub paste: bool,
}

impl Outcome {
    pub fn none() -> Self {
        Self::default()
    }
}

pub fn show(
    ctx: &egui::Context,
    review: &mut TradeReview,
    currency: PaperCurrency,
    textures: &mut HashMap<String, TextureHandle>,
) -> Outcome {
    let mut outcome = Outcome::none();
    if ctx.input(|i| i.key_pressed(egui::Key::V) && i.modifiers.command)
        && crate::native_bridge::clipboard_has_picture()
    {
        ctx.input_mut(|i| {
            i.consume_key(egui::Modifiers::COMMAND, egui::Key::V);
        });
        outcome.paste = true;
    }
    let id = kit::sheet::window_id(ctx, Id::unique(("trade-review", review.id.clone())));
    let ((), escaped) = kit::sheet::show_escapable(ctx, id, WIDTH, |ui| {
        body(ui, review, currency, &mut outcome, textures);
        footer(ui, review, &mut outcome);
    });
    outcome.close |= escaped;
    outcome
}

fn body(
    ui: &mut Ui,
    review: &mut TradeReview,
    currency: PaperCurrency,
    outcome: &mut Outcome,
    textures: &mut HashMap<String, TextureHandle>,
) {
    let offset = crate::service::system::timezone::local_utc_offset_secs(crate::clock::now_ms());
    let tint = match review.outcome {
        TradeOutcome::Win => theme::UP,
        TradeOutcome::Loss => theme::DOWN,
        TradeOutcome::Breakeven => theme::text_secondary(),
    };
    egui::Frame::new()
        .inner_margin(egui::Margin::same(24))
        .show(ui, |ui| {
            kit::sheet::header(
                ui,
                Icon::List,
                &review.instrument.written(),
                &format::timestamp(review.exit_timestamp, offset),
                tint,
            );
            ui.add_space(16.0);
            pictures(ui, review, outcome, textures);
            ui.add_space(16.0);

            let side = if review.side.is_long() {
                tr!("Long")
            } else {
                tr!("Short")
            };
            ui.horizontal(|ui| {
                ui.label(kit::text(
                    side,
                    kit::size::CAPTION + 0.5,
                    kit::MEDIUM,
                    if review.side.is_long() {
                        theme::UP
                    } else {
                        theme::DOWN
                    },
                ));
                ui.label(kit::text(
                    tr!("Trade review"),
                    kit::size::CAPTION + 0.5,
                    kit::REGULAR,
                    theme::text_secondary(),
                ));
            });
            ui.add_space(6.0);
            ui.label(kit::text(
                &format::signed_money(review.net_pnl, currency),
                kit::size::TITLE2,
                kit::SEMIBOLD,
                pnl_color(review.net_pnl),
            ));
            ui.add_space(14.0);

            grid(ui, review, currency);
            if review.context.is_some() {
                ui.add_space(16.0);
                context(ui, review);
            }
            ui.add_space(16.0);

            ui.label(kit::text(
                tr!("How it ended"),
                kit::size::CAPTION + 0.5,
                kit::MEDIUM,
                theme::text_secondary(),
            ));
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                reason(ui, review, ExitReason::StopLoss, tr!("Stop loss"));
                reason(ui, review, ExitReason::TakeProfit, tr!("Take profit"));
                reason(ui, review, ExitReason::Manual, tr!("Manual"));
                reason(ui, review, ExitReason::Unknown, tr!("Unknown"));
            });
            ui.add_space(16.0);

            // A losing trade asks what went wrong and what to change; a winner asks what
            // worked and what to keep. The same two fields carry it either way.
            let (note_label, note_hint, lesson_label, lesson_hint) = match review.outcome {
                TradeOutcome::Win => (
                    tr!("What worked?"),
                    tr!("What did you do right?"),
                    tr!("What will you keep doing?"),
                    tr!("What made it work?"),
                ),
                TradeOutcome::Loss => (
                    tr!("What went wrong?"),
                    tr!("Where did it go against you?"),
                    tr!("What must you do better next time?"),
                    tr!("One thing to change."),
                ),
                TradeOutcome::Breakeven => (
                    tr!("What did you see?"),
                    tr!("What did you see?"),
                    tr!("What would you change?"),
                    tr!("One thing to change."),
                ),
            };
            ui.label(kit::text(
                note_label,
                kit::size::CAPTION + 0.5,
                kit::MEDIUM,
                theme::text_secondary(),
            ));
            ui.add_space(6.0);
            egui::TextEdit::multiline(&mut review.note)
                .hint_text(note_hint)
                .desired_rows(3)
                .desired_width(f32::INFINITY)
                .margin(vec2(10.0, 8.0))
                .show(ui);
            ui.add_space(12.0);
            ui.label(kit::text(
                lesson_label,
                kit::size::CAPTION + 0.5,
                kit::MEDIUM,
                theme::text_secondary(),
            ));
            ui.add_space(6.0);
            egui::TextEdit::multiline(&mut review.lesson)
                .hint_text(lesson_hint)
                .desired_rows(3)
                .desired_width(f32::INFINITY)
                .margin(vec2(10.0, 8.0))
                .show(ui);
            ui.add_space(12.0);

            ui.label(kit::text(
                tr!("Tags"),
                kit::size::CAPTION + 0.5,
                kit::MEDIUM,
                theme::text_secondary(),
            ));
            ui.add_space(6.0);
            let mut tags = review.tags.join(", ");
            let response = egui::TextEdit::singleline(&mut tags)
                .hint_text(tr!("trend, range, failed retest"))
                .desired_width(f32::INFINITY)
                .margin(vec2(10.0, 8.0))
                .show(ui)
                .response;
            if response.changed() {
                review.tags = parse_tags(&tags);
            }
            ui.add_space(2.0);
        });
}

/// The indicator picture read from the candles at entry, when it is known.
fn context(ui: &mut Ui, review: &TradeReview) {
    let Some(context) = &review.context else {
        return;
    };
    let one =
        |value: Option<f64>| value.map_or_else(|| "—".to_owned(), |value| format!("{value:.1}"));
    let price = |value: Option<f64>| {
        value.map_or_else(
            || "—".to_owned(),
            |value| format::price(value, &review.instrument),
        )
    };
    ui.label(kit::text(
        tr!("Entry context"),
        kit::size::CAPTION + 0.5,
        kit::MEDIUM,
        theme::text_secondary(),
    ));
    ui.add_space(6.0);
    ui.columns(4, |columns| {
        stat(&mut columns[0], tr!("RSI"), &one(context.rsi14));
        stat(&mut columns[1], tr!("EMA 20"), &price(context.ema20));
        stat(&mut columns[2], tr!("EMA 50"), &price(context.ema50));
        stat(
            &mut columns[3],
            tr!("Bands"),
            &format!(
                "{} – {}",
                price(context.bollinger_lower),
                price(context.bollinger_upper)
            ),
        );
    });
    ui.add_space(8.0);
    ui.columns(4, |columns| {
        stat(&mut columns[0], tr!("ATR"), &price(context.atr14));
        stat(&mut columns[1], tr!("ADX"), &one(context.adx14));
        stat(&mut columns[2], tr!("CHOP"), &one(context.chop14));
        stat(
            &mut columns[3],
            tr!("Range score"),
            &context
                .range_score
                .map_or_else(|| "—".to_owned(), |score| format!("{score}/3")),
        );
    });
    ui.add_space(8.0);
    let percent =
        |value: Option<f64>| value.map_or_else(|| "—".to_owned(), |value| format!("{value:.1}%"));
    ui.columns(4, |columns| {
        stat(
            &mut columns[0],
            tr!("EMA distance"),
            &percent(context.distance_to_ema_pct),
        );
        stat(
            &mut columns[1],
            tr!("Band position"),
            &percent(context.band_position.map(|value| value * 100.0)),
        );
        stat(
            &mut columns[2],
            tr!("BBW percentile"),
            &percent(context.bbw_percentile),
        );
        stat(
            &mut columns[3],
            tr!("Volume ratio"),
            &context
                .volume_ratio
                .map_or_else(|| "—".to_owned(), |value| format!("×{value:.2}")),
        );
    });
}

/// The trade's pictures, the entry and the exit, with a way to draw them again. When there are
/// none yet, says so and offers the paste; the sheet never pretends a picture exists.
fn pictures(
    ui: &mut Ui,
    review: &TradeReview,
    outcome: &mut Outcome,
    textures: &mut HashMap<String, TextureHandle>,
) {
    let width = ui.available_width();
    let mut shots: Vec<(&'static str, &String)> = Vec::new();
    for path in &review.shots {
        let label = if path.ends_with("trade.png") {
            tr!("Trade")
        } else if path.ends_with("exit.png") {
            tr!("Exit")
        } else {
            tr!("Entry")
        };
        shots.push((label, path));
    }
    if shots.is_empty() {
        egui::Frame::new()
            .fill(theme::surface())
            .corner_radius(8)
            .inner_margin(egui::Margin::symmetric(16, 18))
            .show(ui, |ui| {
                ui.set_width(width);
                ui.vertical_centered(|ui| {
                    ui.label(kit::text(
                        tr!("No trade screenshots yet"),
                        kit::size::CAPTION + 0.5,
                        kit::REGULAR,
                        theme::text_secondary(),
                    ));
                    ui.add_space(8.0);
                    if ui.button(tr!("Paste screenshot (Ctrl+V)")).clicked() {
                        outcome.paste = true;
                    }
                });
            });
        return;
    }
    let id = egui::Id::unique(("review-shot-tab", review.id.as_str()));
    let mut selected = ui.data_mut(|data| data.get_temp::<usize>(id).unwrap_or(0));
    selected = selected.min(shots.len() - 1);
    ui.horizontal(|ui| {
        if shots.len() > 1 {
            for (index, (label, _)) in shots.iter().enumerate() {
                if ui.selectable_label(selected == index, *label).clicked() {
                    selected = index;
                }
            }
        }
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            if ui.button(tr!("Paste screenshot (Ctrl+V)")).clicked() {
                outcome.paste = true;
            }
        });
    });
    ui.data_mut(|data| data.insert_temp(id, selected));
    ui.add_space(6.0);
    textures.retain(|path, _| review.shots.contains(path));
    let (_, path) = shots[selected];
    if !textures.contains_key(path)
        && let Some(absolute) = shot::absolute(path)
        && let Some(texture) = load_texture(ui.ctx(), &absolute)
    {
        textures.insert(path.clone(), texture);
    }
    if let Some(texture) = textures.get(path) {
        ui.add(
            egui::Image::from_texture((texture.id(), texture.size_vec2()))
                .fit_to_exact_size(egui::vec2(width, width * 9.0 / 16.0))
                .corner_radius(8),
        );
    }
}

/// Reads a picture of a trade from disk once and keeps it as a texture; the sheet asks again for
/// the same file on every frame, and a 1600 × 900 PNG is not read again for that.
fn load_texture(ctx: &egui::Context, path: &std::path::Path) -> Option<TextureHandle> {
    let bytes = std::fs::read(path).ok()?;
    let image = image::load_from_memory(&bytes).ok()?.to_rgba8();
    let size = [image.width() as usize, image.height() as usize];
    let pixels = egui::ColorImage::from_rgba_unmultiplied(size, image.as_raw());
    Some(ctx.load_texture(
        format!("trade-shot-{}", path.display()),
        pixels,
        egui::TextureOptions::LINEAR,
    ))
}

fn grid(ui: &mut Ui, review: &TradeReview, currency: PaperCurrency) {
    ui.columns(3, |columns| {
        stat(
            &mut columns[0],
            tr!("Entry"),
            &format::price(review.entry_price, &review.instrument),
        );
        columns[0].add_space(10.0);
        stat(
            &mut columns[0],
            tr!("Commission"),
            &format::money(review.commission, currency),
        );

        stat(
            &mut columns[1],
            tr!("Exit"),
            &format::price(review.exit_price, &review.instrument),
        );
        columns[1].add_space(10.0);
        stat(
            &mut columns[1],
            tr!("Net result"),
            &format::signed_money(review.net_pnl, currency),
        );

        stat(
            &mut columns[2],
            tr!("Quantity"),
            &format::quantity(review.quantity, &review.instrument),
        );
        columns[2].add_space(10.0);
        stat(
            &mut columns[2],
            tr!("Part-closes"),
            &review.closes.to_string(),
        );
    });
}

fn stat(ui: &mut Ui, label: &str, value: &str) {
    ui.vertical(|ui| {
        ui.label(kit::text(
            label,
            kit::size::CAPTION + 0.5,
            kit::REGULAR,
            theme::text_secondary(),
        ));
        ui.label(kit::text(
            value,
            kit::size::BODY,
            kit::MEDIUM,
            theme::text_primary(),
        ));
    });
}

fn reason(ui: &mut Ui, review: &mut TradeReview, value: ExitReason, label: &str) {
    if ui
        .selectable_label(review.exit_reason == value, label)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
    {
        review.exit_reason = value;
    }
}

fn footer(ui: &mut Ui, review: &mut TradeReview, outcome: &mut Outcome) {
    let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(
        line.x_range(),
        line.center().y,
        Stroke::new(1.0, theme::separator()),
    );
    egui::Frame::new()
        .inner_margin(egui::Margin::symmetric(24, 14))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                if ui
                    .selectable_label(review.reviewed, tr!("Reviewed"))
                    .on_hover_text(tr!("Mark this trade as gone through"))
                    .clicked()
                {
                    review.reviewed = !review.reviewed;
                    outcome.save = true;
                }
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    if kit::sheet_button(ui, tr!("Save"), true, true).clicked() {
                        outcome.save = true;
                        outcome.close = true;
                    }
                    if kit::sheet_button(ui, tr!("Cancel"), false, true).clicked() {
                        outcome.close = true;
                    }
                });
            });
        });
}

fn parse_tags(text: &str) -> Vec<String> {
    let mut tags: Vec<String> = Vec::new();
    for tag in text.split(',') {
        let tag = tag.trim();
        if !tag.is_empty() && !tags.iter().any(|known| known == tag) {
            tags.push(tag.to_owned());
        }
    }
    tags
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_are_split_trimmed_and_deduplicated() {
        assert_eq!(parse_tags(""), Vec::<String>::new());
        assert_eq!(parse_tags(" range , , trend,"), vec!["range", "trend"]);
        assert_eq!(parse_tags("range,range, Range"), vec!["range", "Range"]);
    }
}
