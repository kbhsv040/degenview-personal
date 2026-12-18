//! The journal: every trade the account closed, with the notes and tags the person wrote about
//! it, searchable and filterable by tag. A row opens the review sheet. Below the reviews sits the
//! paper engine's own activity log (fills, rejections, account changes), in its own words.

use super::overview::pnl_color;
use super::tab::AccountView;
use crate::i18n::{tr, tr_n};
use crate::model::paper::format;
use crate::model::trade_review::TradeReview;
use crate::ui::icons::Icon;
use crate::ui::kit;
use crate::ui::theme;
use eframe::egui::{self, Align, Id, Sense, Ui, vec2};

#[derive(Default)]
pub struct JournalState {
    pub query: String,
    /// The tag the list is filtered to, if any.
    pub tag: Option<String>,
}

/// Draws the journal and returns the id of the review the person clicked, if any.
pub fn show(
    ui: &mut Ui,
    state: &mut JournalState,
    view: &AccountView,
    reviews: &[TradeReview],
) -> Option<String> {
    let mut opened = None;
    ui.horizontal(|ui| {
        ui.label(kit::text(
            tr!("Trade journal"),
            kit::size::HEADLINE,
            kit::BOLD,
            theme::text_primary(),
        ));
        ui.label(kit::text(
            &tr_n!(reviews.len(), "{count} trade", "{count} trades"),
            kit::size::CAPTION + 0.5,
            kit::MEDIUM,
            theme::text_secondary(),
        ));
    });
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        kit::search_field(
            ui,
            Id::unique("account-journal-search"),
            &mut state.query,
            tr!("Search symbol, tag or note"),
            300.0,
        );
    });

    let tags = collect_tags(reviews);
    if !tags.is_empty() {
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            for tag in &tags {
                let selected = state.tag.as_deref() == Some(tag.as_str());
                if tag_chip(ui, tag, selected).clicked() {
                    state.tag = if selected { None } else { Some(tag.clone()) };
                }
            }
        });
    }
    ui.add_space(12.0);

    let offset = crate::service::system::timezone::local_utc_offset_secs(crate::clock::now_ms());
    let shown: Vec<&TradeReview> = reviews
        .iter()
        .filter(|review| state.tag.as_deref().is_none_or(|tag| has_tag(review, tag)))
        .filter(|review| matches(review, &state.query))
        .collect();

    if reviews.is_empty() {
        kit::empty_state(
            ui,
            ui.available_rect_before_wrap(),
            Icon::Books,
            tr!("Nothing to review yet"),
            tr!("Trades you close appear here, with the notes and tags you add."),
        );
        return None;
    }
    if shown.is_empty() {
        ui.label(kit::text(
            tr!("No trades match the filter."),
            kit::size::BODY,
            kit::REGULAR,
            theme::text_secondary(),
        ));
        return None;
    }

    for review in &shown {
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
                    if review.side.is_long() {
                        theme::UP
                    } else {
                        theme::DOWN
                    },
                ));
                if review.closes > 1 {
                    ui.label(kit::text(
                        &format!("×{}", review.closes),
                        kit::size::CAPTION,
                        kit::REGULAR,
                        theme::text_tertiary(),
                    ));
                }
                if review.reviewed {
                    ui.label(kit::text(
                        tr!("Reviewed"),
                        kit::size::CAPTION,
                        kit::MEDIUM,
                        theme::UP,
                    ));
                }
                for tag in &review.tags {
                    review_tag(ui, tag);
                }
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    ui.label(kit::text(
                        format::signed_money(review.net_pnl, view.currency()),
                        kit::size::BODY,
                        kit::MEDIUM,
                        pnl_color(review.net_pnl),
                    ));
                    ui.label(kit::text(
                        &format::timestamp(review.exit_timestamp, offset),
                        kit::size::CAPTION,
                        kit::REGULAR,
                        theme::text_secondary(),
                    ));
                });
            });
            if !review.note.is_empty() {
                ui.add_space(4.0);
                ui.add(
                    egui::Label::new(kit::text(
                        &review.note,
                        kit::size::CAPTION + 0.5,
                        kit::REGULAR,
                        theme::text_secondary(),
                    ))
                    .truncate(),
                )
                .on_hover_text(&review.note);
            }
        });
        let response = ui
            .interact(
                card.response.rect,
                Id::unique(("journal-review", review.id.clone())),
                Sense::click(),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if response.clicked() {
            opened = Some(review.id.clone());
        }
        ui.add_space(6.0);
    }

    ui.add_space(18.0);
    kit::divider(ui);
    ui.add_space(10.0);
    activity(ui, view);
    opened
}

/// The paper engine's log: fills, rejections and account changes.
fn activity(ui: &mut Ui, view: &AccountView) {
    ui.horizontal(|ui| {
        ui.label(kit::text(
            tr!("Account activity"),
            kit::size::HEADLINE,
            kit::BOLD,
            theme::text_primary(),
        ));
        ui.label(kit::text(
            &tr_n!(view.journal.len(), "{count} entry", "{count} entries"),
            kit::size::CAPTION + 0.5,
            kit::MEDIUM,
            theme::text_secondary(),
        ));
    });
    ui.add_space(8.0);
    if view.journal.is_empty() {
        ui.label(kit::text(
            tr!("Fills, rejections and account changes are written here."),
            kit::size::BODY,
            kit::REGULAR,
            theme::text_secondary(),
        ));
        return;
    }
    let offset = crate::service::system::timezone::local_utc_offset_secs(crate::clock::now_ms());
    for entry in &view.journal {
        kit::card_frame(false).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(kit::text(
                    &format::timestamp(entry.timestamp, offset),
                    kit::size::CAPTION + 0.5,
                    kit::REGULAR,
                    theme::text_secondary(),
                ));
                ui.add_space(8.0);
                let text = entry.text();
                ui.add(
                    egui::Label::new(kit::text(
                        &text,
                        kit::size::BODY,
                        kit::REGULAR,
                        theme::text_primary(),
                    ))
                    .truncate(),
                )
                .on_hover_text(text);
            });
        });
        ui.add_space(4.0);
    }
}

/// The tags the account's reviews use, alphabetically, once each.
fn collect_tags(reviews: &[TradeReview]) -> Vec<String> {
    let mut tags: Vec<String> = reviews
        .iter()
        .flat_map(|review| review.tags.iter().cloned())
        .collect();
    tags.sort_by_key(|tag| tag.to_lowercase());
    tags.dedup();
    tags
}

fn has_tag(review: &TradeReview, tag: &str) -> bool {
    review.tags.iter().any(|candidate| candidate == tag)
}

fn matches(review: &TradeReview, query: &str) -> bool {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return true;
    }
    review.instrument.written().to_lowercase().contains(&query)
        || review.side.badge_text().to_lowercase().contains(&query)
        || review.note.to_lowercase().contains(&query)
        || review
            .tags
            .iter()
            .any(|tag| tag.to_lowercase().contains(&query))
}

/// A review's tag as a small tinted capsule, for reading only.
fn review_tag(ui: &mut Ui, label: &str) {
    let tint = theme::SYSTEM_ACCENT;
    let galley = kit::galley(
        ui,
        label,
        kit::size::CAPTION - 0.5,
        kit::MEDIUM,
        tint,
        f32::INFINITY,
    );
    let size = vec2(galley.size().x + 12.0, galley.size().y + 5.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter()
        .rect_filled(rect, size.y / 2.0, theme::with_alpha(tint, 0.14));
    ui.painter().galley(rect.min + vec2(6.0, 2.5), galley, tint);
}

/// A filter capsule: tinted while selected, plain otherwise.
fn tag_chip(ui: &mut Ui, label: &str, selected: bool) -> egui::Response {
    let tint = if selected {
        theme::SYSTEM_ACCENT
    } else {
        theme::text_secondary()
    };
    let galley = kit::galley(
        ui,
        label,
        kit::size::CAPTION + 0.5,
        kit::MEDIUM,
        tint,
        f32::INFINITY,
    );
    let size = vec2(galley.size().x + 18.0, galley.size().y + 8.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    ui.painter().rect_filled(
        rect,
        size.y / 2.0,
        theme::with_alpha(tint, if selected { 0.22 } else { 0.08 }),
    );
    ui.painter().galley(rect.min + vec2(9.0, 4.0), galley, tint);
    response
}
