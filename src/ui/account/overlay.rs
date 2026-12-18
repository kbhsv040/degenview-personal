//! The Axiom-style account card: the person's video (or wallpaper) behind the account's own
//! figures, laid out like the Axiom profile the person designed in `~/axiom-overlay`. Esc and a
//! click outside close it; the arrows switch paper accounts and the capsule opens the Account tab.

use super::art;
use crate::host::account::AccountHost;
use crate::host::paper::PaperHost;
use crate::i18n::tr;
use crate::model::account::AccountProfile;
use crate::model::paper::format;
use crate::model::paper::{PaperAccount, PaperAccountMetrics, PaperPosition};
use crate::service::video::VideoFeed;
use crate::ui::kit;
use crate::ui::theme;
use eframe::egui::{self, Color32, Id, Order, Rect, Sense, Stroke, Ui, Vec2, pos2, vec2};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

/// The card is 16:9 like the Axiom profile.
const ASPECT: f32 = 16.0 / 9.0;
const MIN_WIDTH: f32 = 560.0;
const MAX_WIDTH: f32 = 980.0;
/// The video's texture width: the card scales it to fit.
const VIDEO_WIDTH: u32 = 880;

struct OpenPosition {
    symbol: String,
    side: &'static str,
    unrealized: f64,
}

struct Summary {
    account: PaperAccount,
    profile: AccountProfile,
    metrics: Option<PaperAccountMetrics>,
    positions: Vec<OpenPosition>,
    account_ids: Vec<u64>,
    selected_index: usize,
    total_pnl: f64,
    initial_balance: f64,
}

/// Draws the overlay when it is open and answers whether "Open the Account tab" was clicked. The
/// caller closes the overlay and opens the tab.
pub fn show(ctx: &egui::Context, paper: &mut PaperHost, account: &mut AccountHost) -> bool {
    if !account.overlay_open() {
        stop_video();
        return false;
    }
    let Some(summary) = summarize(paper, account) else {
        account.set_overlay_open(false);
        stop_video();
        return false;
    };
    let screen = ctx.content_rect();
    let width = (screen.width() * 0.66).clamp(MIN_WIDTH, MAX_WIDTH);
    let card = Rect::from_center_size(screen.center(), vec2(width, width / ASPECT));

    let mut close = ctx.input(|input| input.key_pressed(egui::Key::Escape));
    let mut open_account = false;
    let mut select: Option<u64> = None;

    egui::Area::new(Id::unique("account-overlay-scrim"))
        .order(Order::Middle)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            let (rect, response) = ui.allocate_exact_size(screen.size(), Sense::click());
            ui.painter()
                .rect_filled(rect, 0.0, Color32::from_black_alpha(150));
            if response.clicked() {
                close = true;
            }
        });

    let texture = video_texture(ctx);
    egui::Area::new(Id::unique("account-overlay-card"))
        .order(Order::Foreground)
        .fixed_pos(card.min)
        .show(ctx, |ui| {
            let (rect, _) = ui.allocate_exact_size(card.size(), Sense::hover());
            ui.set_clip_rect(ui.clip_rect().intersect(rect));
            let painter = ui.painter().clone();
            if let Some(texture) = texture {
                painter.image(
                    texture,
                    rect,
                    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                    Color32::WHITE,
                );
            } else {
                art::wallpaper(ui, rect, &summary.profile);
            }
            painter.rect_filled(rect, 0.0, Color32::from_black_alpha(72));

            let w = rect.width();
            let h = rect.height();
            let at = |x: f32, y: f32| rect.min + vec2(w * x, h * y);
            let fs = |fraction: f32| h * fraction;
            let white = Color32::WHITE;
            let soft = Color32::from_white_alpha(200);
            let accent = art::accent(&summary.profile);
            let gain = summary.total_pnl >= 0.0;
            let up = if gain { accent } else { theme::DOWN };

            // The program's own mark, in white for the dark backdrop. The source is cropped to
            // the mark itself (2:1), so its height is the Axiom logo's 6.2% of the card.
            {
                let logo_h = fs(0.062);
                let logo = Rect::from_min_size(at(0.043, 0.062), vec2(logo_h * 2.0, logo_h));
                egui::Image::new(egui::include_image!(
                    "../../../assets/brand/DegenView-mark-white.png"
                ))
                .fit_to_exact_size(logo.size())
                .paint_at(ui, logo);
            }

            // Brand at the top right, where Axiom puts its own.
            let name = summary.profile.name(&summary.account.name).to_owned();
            let brand = kit::galley(ui, "DEGENVIEW", fs(0.066), kit::REGULAR, white, w * 0.45);
            painter.galley(
                pos2(
                    rect.right() - w * 0.03 - brand.size().x,
                    rect.top() + h * 0.058,
                ),
                brand,
                white,
            );

            // The account's name, large, where Axiom puts the trader's.
            let title = kit::galley(ui, &name, fs(0.064), kit::REGULAR, white, w * 0.9);
            painter.galley(at(0.043, 0.20), title, white);

            // The green result box.
            let box_rect = Rect::from_min_size(at(0.043, 0.305), vec2(w * 0.44, h * 0.136));
            painter.rect_filled(box_rect, 0.0, up);
            let result = format::signed_money(summary.total_pnl, summary.account.base_currency);
            let result_galley = kit::galley(
                ui,
                &result,
                fs(0.10),
                kit::BOLD,
                if gain { Color32::BLACK } else { Color32::WHITE },
                box_rect.width() * 0.92,
            );
            painter.galley(
                pos2(
                    box_rect.left() + w * 0.03,
                    box_rect.center().y - result_galley.size().y / 2.0,
                ),
                result_galley,
                if gain { Color32::BLACK } else { Color32::WHITE },
            );

            // PNL, Invested, Position, Open.
            let mut row = 0.525;
            let ratio = (summary.initial_balance > 0.0)
                .then(|| summary.total_pnl / summary.initial_balance);
            let pnl_text =
                ratio.map_or_else(|| "—".to_owned(), |ratio| format::signed_percent(ratio));
            let pnl_color = if summary.total_pnl > 0.0 {
                accent
            } else if summary.total_pnl < 0.0 {
                theme::DOWN
            } else {
                soft
            };
            stat(ui, &painter, rect, row, tr!("PNL"), &pnl_text, pnl_color);
            row += 0.064;
            stat(
                ui,
                &painter,
                rect,
                row,
                tr!("Invested"),
                &format::money(summary.initial_balance, summary.account.base_currency),
                white,
            );
            row += 0.064;
            let equity = summary
                .metrics
                .as_ref()
                .map_or(summary.account.cash_balance, |metrics| metrics.equity);
            stat(
                ui,
                &painter,
                rect,
                row,
                tr!("Position"),
                &format::money(equity, summary.account.base_currency),
                white,
            );
            row += 0.064;
            let open = match summary.positions.split_first() {
                None => tr!("—").to_owned(),
                Some((first, rest)) => {
                    let mut text = format!(
                        "{} {} {}",
                        first.symbol,
                        first.side,
                        format::signed_money(first.unrealized, summary.account.base_currency)
                    );
                    if !rest.is_empty() {
                        text.push_str(&format!(" +{}", rest.len()));
                    }
                    text
                }
            };
            stat(ui, &painter, rect, row, tr!("Open"), &open, soft);

            // Avatar and handle bottom left.
            let avatar = Rect::from_min_size(
                pos2(
                    rect.left() + w * 0.043,
                    rect.bottom() - h * 0.085 - h * 0.13,
                ),
                Vec2::splat(h * 0.13),
            );
            avatar_block(ui, &painter, avatar, &summary.profile, h);
            let handle = kit::galley(
                ui,
                &format!("@{}", summary.profile.handle_text()),
                fs(0.046),
                kit::SEMIBOLD,
                white,
                w * 0.6,
            );
            painter.galley(
                pos2(
                    avatar.right() + w * 0.018,
                    avatar.center().y - handle.size().y / 2.0,
                ),
                handle,
                white,
            );

            // The footer: what this is, and the way into the tab.
            let meta = kit::galley(
                ui,
                &format!(
                    "{} · {} · {}",
                    summary.account.base_currency.code(),
                    tr!("Paper"),
                    env!("CARGO_PKG_VERSION")
                ),
                fs(0.028),
                kit::REGULAR,
                Color32::from_white_alpha(235),
                w * 0.6,
            );
            painter.galley(
                pos2(
                    rect.left() + w * 0.043,
                    rect.bottom() - h * 0.03 - meta.size().y,
                ),
                meta,
                Color32::from_white_alpha(235),
            );
            open_capsule(ui, &painter, rect, &mut open_account);

            // The arrows switch accounts, as Axiom's switch traders.
            if summary.account_ids.len() > 1 {
                let radius = h * 0.032;
                for (direction, top, label) in [
                    (-1i32, 0.393, tr!("Previous account")),
                    (1i32, 0.502, tr!("Next account")),
                ] {
                    let center = pos2(
                        rect.right() - w * 0.03 - radius,
                        rect.top() + h * (top + 0.032),
                    );
                    let nav = Rect::from_center_size(center, Vec2::splat(radius * 2.0));
                    let response = ui
                        .interact(nav, Id::unique(("axiom-nav", direction)), Sense::click())
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text(label);
                    painter.circle_filled(
                        center,
                        radius,
                        Color32::from_rgba_unmultiplied(18, 20, 23, 184),
                    );
                    painter.circle_stroke(
                        center,
                        radius,
                        Stroke::new(1.0, Color32::from_white_alpha(36)),
                    );
                    let color = Color32::WHITE;
                    let tip = center.y - radius * 0.16 * (direction as f32);
                    let base = center.y + radius * 0.14 * (direction as f32);
                    let wing = radius * 0.3;
                    painter.line_segment(
                        [pos2(center.x - wing, base), pos2(center.x, tip)],
                        Stroke::new(2.0, color),
                    );
                    painter.line_segment(
                        [pos2(center.x + wing, base), pos2(center.x, tip)],
                        Stroke::new(2.0, color),
                    );
                    if response.clicked() {
                        let len = summary.account_ids.len() as i32;
                        let index = summary.selected_index as i32 + direction;
                        let index = (index.rem_euclid(len)) as usize;
                        select = Some(summary.account_ids[index]);
                    }
                }
            }
        });

    if let Some(id) = select {
        let _ = paper.select_account(id);
    }
    if open_account || close {
        account.set_overlay_open(false);
        stop_video();
    }
    open_account
}

fn stat(
    ui: &Ui,
    painter: &egui::Painter,
    rect: Rect,
    row: f32,
    label: &str,
    value: &str,
    color: Color32,
) {
    let w = rect.width();
    let h = rect.height();
    let label_galley = kit::galley(ui, label, h * 0.042, kit::REGULAR, Color32::WHITE, w * 0.26);
    painter.galley(
        pos2(rect.left() + w * 0.043, rect.top() + h * row),
        label_galley,
        Color32::WHITE,
    );
    let value_galley = kit::galley(ui, value, h * 0.042, kit::REGULAR, color, w * 0.55);
    painter.galley(
        pos2(rect.left() + w * 0.043 + w * 0.26, rect.top() + h * row),
        value_galley,
        color,
    );
}

fn avatar_block(ui: &Ui, painter: &egui::Painter, rect: Rect, profile: &AccountProfile, h: f32) {
    let radius = (h * 0.02) as u8;
    painter.rect_filled(rect, radius, Color32::from_rgb(39, 44, 52));
    if let Some(path) = &profile.avatar {
        egui::Image::new(format!("file://{}", path.to_string_lossy()))
            .fit_to_exact_size(rect.size())
            .corner_radius(radius)
            .paint_at(ui, rect);
        return;
    }
    let letter = profile
        .handle_text()
        .chars()
        .next()
        .map(|first| first.to_uppercase().to_string())
        .unwrap_or_else(|| "V".to_owned());
    let galley = kit::galley(
        ui,
        &letter,
        h * 0.06,
        kit::SEMIBOLD,
        Color32::WHITE,
        rect.width(),
    );
    painter.galley(rect.center() - galley.size() / 2.0, galley, Color32::WHITE);
}

fn open_capsule(ui: &mut Ui, painter: &egui::Painter, rect: Rect, open_account: &mut bool) {
    let w = rect.width();
    let h = rect.height();
    let galley = kit::galley(
        ui,
        tr!("Account"),
        h * 0.03,
        kit::MEDIUM,
        Color32::WHITE,
        w * 0.3,
    );
    let size = galley.size() + vec2(h * 0.05, h * 0.028);
    let capsule = Rect::from_min_size(
        pos2(
            rect.right() - w * 0.043 - size.x,
            rect.bottom() - h * 0.03 - size.y,
        ),
        size,
    );
    let response = ui
        .interact(capsule, Id::unique("axiom-open-account"), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tr!("Open the Account tab"));
    painter.rect_filled(
        capsule,
        capsule.height() / 2.0,
        Color32::from_rgba_unmultiplied(18, 20, 23, if response.hovered() { 220 } else { 165 }),
    );
    painter.rect_stroke(
        capsule,
        capsule.height() / 2.0,
        Stroke::new(1.0, Color32::from_white_alpha(40)),
        egui::StrokeKind::Inside,
    );
    painter.galley(
        capsule.center() - galley.size() / 2.0,
        galley,
        Color32::WHITE,
    );
    if response.clicked() {
        *open_account = true;
    }
}

fn summarize(paper: &PaperHost, account: &AccountHost) -> Option<Summary> {
    let snapshot = paper.snapshot();
    let selected = snapshot
        .selected_account_id
        .filter(|id| snapshot.accounts.iter().any(|account| account.id == *id))
        .or_else(|| snapshot.accounts.first().map(|account| account.id))?;
    let selected_account = snapshot
        .accounts
        .iter()
        .find(|account| account.id == selected)?
        .clone();
    let positions: Vec<&PaperPosition> = snapshot
        .positions
        .iter()
        .filter(|position| position.account_id == selected)
        .collect();
    let mut lines = Vec::with_capacity(positions.len());
    for position in &positions {
        lines.push(OpenPosition {
            symbol: position.instrument.written(),
            side: position.side().badge_text(),
            unrealized: paper.unrealized_pnl(position),
        });
    }
    let metrics = paper.metrics(selected);
    let total_pnl = metrics.equity - selected_account.initial_balance;
    let account_ids: Vec<u64> = snapshot.accounts.iter().map(|account| account.id).collect();
    let selected_index = account_ids
        .iter()
        .position(|id| *id == selected)
        .unwrap_or(0);
    Some(Summary {
        profile: account.profile(&selected_account),
        initial_balance: selected_account.initial_balance,
        account: selected_account,
        metrics: Some(metrics),
        positions: lines,
        account_ids,
        selected_index,
        total_pnl,
    })
}

/// The video's texture, started on demand: the person's own Axiom clip when it is there.
fn video_texture(ctx: &egui::Context) -> Option<egui::TextureId> {
    let path = video_path()?;
    let mut guard = BACKDROP.lock().ok()?;
    let stale = guard
        .as_ref()
        .is_some_and(|backdrop| backdrop.feed.path() != path.as_path());
    if stale {
        *guard = None;
    }
    if guard.is_none() {
        let feed = VideoFeed::open(&path, VIDEO_WIDTH)?;
        *guard = Some(Backdrop {
            feed,
            texture: None,
        });
    }
    let backdrop = guard.as_mut()?;
    if let Some(frame) = backdrop.feed.poll() {
        let (width, height) = backdrop.feed.size();
        let image = egui::ColorImage::from_rgba_unmultiplied([width, height], &frame);
        match &mut backdrop.texture {
            Some(texture) => texture.set(image, egui::TextureOptions::LINEAR),
            None => {
                backdrop.texture = Some(ctx.load_texture(
                    "account-overlay-video",
                    image,
                    egui::TextureOptions::LINEAR,
                ));
            }
        }
    }
    ctx.request_repaint_after(Duration::from_millis(40));
    backdrop.texture.as_ref().map(|texture| texture.id())
}

fn stop_video() {
    if let Ok(mut guard) = BACKDROP.lock() {
        *guard = None;
    }
}

fn video_path() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("DEGENVIEW_ACCOUNT_VIDEO") {
        let path = PathBuf::from(path);
        if path.is_file() {
            return Some(path);
        }
    }
    let home = std::env::var_os("HOME")?;
    let path = PathBuf::from(home).join("axiom-overlay/video.mp4");
    path.is_file().then_some(path)
}

struct Backdrop {
    feed: VideoFeed,
    texture: Option<egui::TextureHandle>,
}

static BACKDROP: Mutex<Option<Backdrop>> = Mutex::new(None);
