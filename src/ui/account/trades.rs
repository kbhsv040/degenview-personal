//! Every trade in the account, newest close first: the part-closes of one position folded into
//! one row, with the review (notes, tags, exit reason) the person wrote about it. A row opens the
//! review sheet. The columns give way to the width: nothing runs past the right edge.

use super::overview::pnl_color;
use crate::i18n::tr;
use crate::model::paper::PaperCurrency;
use crate::model::paper::format;
use crate::model::trade_review::TradeReview;
use crate::ui::kit;
use crate::ui::theme;
use eframe::egui::{self, Align, Sense, Ui};
use egui_extras::{Column, TableBuilder};

/// Draws the list and returns the id of the review the person clicked, if any.
pub fn show(ui: &mut Ui, reviews: &[TradeReview], currency: PaperCurrency) -> Option<String> {
    ui.horizontal(|ui| {
        ui.label(kit::text(
            tr!("Closed trades"),
            kit::size::HEADLINE,
            kit::BOLD,
            theme::text_primary(),
        ));
        ui.label(kit::text(
            &reviews.len().to_string(),
            kit::size::CAPTION + 0.5,
            kit::MEDIUM,
            theme::text_secondary(),
        ));
    });
    ui.add_space(10.0);
    if reviews.is_empty() {
        ui.label(kit::text(
            tr!("Nothing has closed yet."),
            kit::size::BODY,
            kit::REGULAR,
            theme::text_secondary(),
        ));
        return None;
    }

    let offset = crate::service::system::timezone::local_utc_offset_secs(crate::clock::now_ms());
    let mut opened = None;
    let table = TableBuilder::new(ui)
        .id_salt("account-trades")
        .striped(true)
        .sense(Sense::click())
        .vscroll(false)
        .column(Column::auto().at_least(110.0))
        .column(Column::auto().at_least(56.0))
        .column(Column::auto().at_least(88.0))
        .column(Column::auto().at_least(86.0))
        .column(Column::auto().at_least(86.0))
        .column(Column::exact(116.0).clip(true))
        .column(Column::remainder().at_least(126.0).clip(true));
    table
        .header(22.0, |mut header| {
            header.col(|ui| head(ui, tr!("Symbol")));
            header.col(|ui| head(ui, tr!("Side")));
            header.col(|ui| head(ui, tr!("Quantity")));
            header.col(|ui| head(ui, tr!("Entry")));
            header.col(|ui| head(ui, tr!("Exit")));
            header.col(|ui| {
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    head(ui, tr!("Net result"));
                });
            });
            header.col(|ui| head(ui, tr!("Closed")));
        })
        .body(|body| {
            body.rows(26.0, reviews.len(), |mut row| {
                let review = &reviews[row.index()];
                row.col(|ui| {
                    cell(ui, &review.instrument.written(), theme::text_primary());
                });
                row.col(|ui| {
                    cell(
                        ui,
                        review.side.badge_text(),
                        if review.side.is_long() {
                            theme::UP
                        } else {
                            theme::DOWN
                        },
                    );
                });
                row.col(|ui| {
                    let mut quantity = format::quantity(review.quantity, &review.instrument);
                    if review.closes > 1 {
                        quantity.push_str(&format!(" ×{}", review.closes));
                    }
                    cell(ui, &quantity, theme::text_secondary());
                });
                row.col(|ui| {
                    cell(
                        ui,
                        &format::price(review.entry_price, &review.instrument),
                        theme::text_secondary(),
                    );
                });
                row.col(|ui| {
                    cell(
                        ui,
                        &format::price(review.exit_price, &review.instrument),
                        theme::text_secondary(),
                    );
                });
                row.col(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        ui.label(kit::text(
                            format::signed_money(review.net_pnl, currency),
                            kit::size::BODY,
                            kit::MEDIUM,
                            pnl_color(review.net_pnl),
                        ));
                    });
                });
                row.col(|ui| {
                    cell(
                        ui,
                        &format::timestamp(review.exit_timestamp, offset),
                        theme::text_secondary(),
                    );
                });
                if row.response().clicked() {
                    opened = Some(review.id.clone());
                }
            });
        });
    if opened.is_some() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    opened
}

fn head(ui: &mut Ui, text: &str) {
    ui.add(
        egui::Label::new(kit::text(
            text,
            kit::size::CAPTION + 0.5,
            kit::MEDIUM,
            theme::text_secondary(),
        ))
        .truncate(),
    );
}

fn cell(ui: &mut Ui, text: &str, color: egui::Color32) {
    ui.add(egui::Label::new(kit::text(text, kit::size::BODY, kit::REGULAR, color)).truncate())
        .on_hover_text(text);
}
