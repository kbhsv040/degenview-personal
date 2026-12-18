//! Pictures of the Account tab's journal and review sheet, for a person to look at. Run by
//! hand: `DEGENVIEW_GALLERY_DIR=<dir> cargo test --lib account_gallery -- --ignored`.

use super::journal::{self, JournalState};
use super::review;
use super::tab::{AccountView, PositionRow};
use crate::model::paper::{
    PaperAccount, PaperAccountMetrics, PaperClosedTrade, PaperCurrency, PaperInstrument,
    PaperJournalEntry, PaperPosition, PaperPositionSide,
};
use crate::model::trade_review::{EntryContext, ExitReason, TradeReview, group_closed_trades};
use crate::ui::render_tests::Screen;
use crate::ui::theme;
use degenview_market_core::DataSource;
use eframe::egui::{self, vec2};

const NOW: i64 = 1_790_000_000_000;
const HOUR: i64 = 3_600_000;

fn instrument(symbol: &str) -> PaperInstrument {
    PaperInstrument::chart(symbol, symbol, DataSource::Binance)
}

fn close(
    account_id: u64,
    symbol: &str,
    entry: i64,
    exit: i64,
    entry_price: f64,
    exit_price: f64,
    quantity: f64,
) -> PaperClosedTrade {
    let direction = 1.0;
    PaperClosedTrade {
        id: 0,
        account_id,
        instrument: instrument(symbol),
        side: PaperPositionSide::Long,
        entry_timestamp: entry,
        exit_timestamp: exit,
        entry_price,
        exit_price,
        quantity,
        gross_pnl: (exit_price - entry_price) * quantity * direction,
        commission: 2.0,
    }
}

fn account() -> PaperAccount {
    PaperAccount {
        id: 54,
        name: "Demo 10k".to_owned(),
        base_currency: PaperCurrency::Usd,
        initial_balance: 10_000.0,
        cash_balance: 10_842.5,
        realized_pnl: 842.5,
        settings: Default::default(),
        created_at: NOW - 40 * 24 * HOUR,
    }
}

fn position_row() -> PositionRow {
    let position = PaperPosition {
        account_id: 54,
        instrument: instrument("SOLUSDT"),
        signed_quantity: 20.0,
        average_entry_price: 62.24,
        realized_gross_pnl: 0.0,
        commissions: 0.0,
        opened_at: NOW - 4 * HOUR,
        updated_at: NOW,
    };
    PositionRow {
        position,
        mark: Some(58.85),
        unrealized: -67.8,
        return_ratio: Some(-0.0545),
    }
}

fn view() -> AccountView {
    let closes = vec![
        close(
            54,
            "BTCUSDT",
            NOW - 30 * HOUR,
            NOW - 26 * HOUR,
            46_900.0,
            47_640.0,
            1.0,
        ),
        close(
            54,
            "ETHUSDT",
            NOW - 22 * HOUR,
            NOW - 20 * HOUR,
            2_980.0,
            2_951.0,
            4.0,
        ),
        close(
            54,
            "SOLUSDT",
            NOW - 12 * HOUR,
            NOW - 9 * HOUR,
            198.0,
            205.0,
            20.0,
        ),
        close(
            54,
            "SOLUSDT",
            NOW - 12 * HOUR,
            NOW - 7 * HOUR,
            198.0,
            202.0,
            10.0,
        ),
    ];
    AccountView {
        revision: 1,
        selected: Some(54),
        account: Some(account()),
        accounts: vec![],
        positions: vec![position_row()],
        trades: Vec::new(),
        orders: Vec::new(),
        fills: Vec::new(),
        groups: group_closed_trades(&closes),
        journal: vec![
            PaperJournalEntry {
                id: 1,
                account_id: 54,
                timestamp: NOW - 2 * HOUR,
                message: "Bought 1 BTCUSDT at 47,000.".to_owned(),
                note: None,
            },
            PaperJournalEntry {
                id: 2,
                account_id: 54,
                timestamp: NOW - HOUR,
                message: "Sold 1 BTCUSDT at 47,640.".to_owned(),
                note: None,
            },
        ],
        metrics: Some(PaperAccountMetrics {
            balance: 10_842.5,
            equity: 10_842.5,
            realized_pnl: 842.5,
            unrealized_pnl: 0.0,
            position_margin: 0.0,
            orders_margin: 0.0,
            available_funds: 10_842.5,
            margin_buffer: 0.0,
        }),
        unrealized: 0.0,
        day_pnl: 640.0,
        total_pnl: 842.5,
        win_rate: Some(0.67),
    }
}

fn context() -> EntryContext {
    EntryContext {
        rsi14: Some(42.4),
        ema20: Some(47_118.0),
        ema50: Some(46_980.5),
        bollinger_upper: Some(47_812.0),
        bollinger_lower: Some(46_240.0),
        atr14: Some(612.0),
        adx14: Some(18.2),
        chop14: Some(61.8),
        bbw_percentile: Some(22.0),
        ema_slope: Some(0.42),
        distance_to_ema_pct: Some(0.7),
        band_position: Some(0.62),
        volume_ratio: Some(1.3),
        range_score: Some(3),
    }
}

fn reviews() -> Vec<TradeReview> {
    let closes = vec![
        close(
            54,
            "BTCUSDT",
            NOW - 30 * HOUR,
            NOW - 26 * HOUR,
            46_900.0,
            47_640.0,
            1.0,
        ),
        close(
            54,
            "ETHUSDT",
            NOW - 22 * HOUR,
            NOW - 20 * HOUR,
            2_980.0,
            2_951.0,
            4.0,
        ),
        close(
            54,
            "SOLUSDT",
            NOW - 12 * HOUR,
            NOW - 9 * HOUR,
            198.0,
            205.0,
            20.0,
        ),
        close(
            54,
            "SOLUSDT",
            NOW - 12 * HOUR,
            NOW - 7 * HOUR,
            198.0,
            202.0,
            10.0,
        ),
    ];
    let groups = group_closed_trades(&closes);
    groups
        .iter()
        .enumerate()
        .map(|(index, group)| {
            let mut review = TradeReview::from_group(group, NOW);
            match index {
                0 => {
                    review.note =
                        "Entered off the range low after the sweep, exit into the prior high."
                            .to_owned();
                    review.tags = vec!["range".to_owned(), "good plan".to_owned()];
                    review.exit_reason = ExitReason::TakeProfit;
                    review.reviewed = true;
                    review.context = Some(context());
                }
                1 => {
                    review.note = "Chased the breakout.".to_owned();
                    review.tags = vec!["FOMO".to_owned()];
                }
                2 => {
                    review.tags = vec!["range".to_owned()];
                    review.context = Some(context());
                }
                _ => {}
            }
            review
        })
        .collect()
}

fn frame(
    name: &str,
    size: egui::Vec2,
    theme_name: &str,
    app_theme: theme::AppTheme,
    body: impl Fn(&mut egui::Ui),
) {
    let mut screen = Screen::new(size);
    egui_extras::install_image_loaders(&screen.ctx);
    theme::apply(&screen.ctx, app_theme);
    let mut last = None;
    for _ in 0..4 {
        last = Some(screen.run(Vec::new(), |ui| {
            let full = ui.max_rect();
            ui.painter().rect_filled(full, 0.0, theme::background());
            body(ui);
        }));
    }
    screen.save(&format!("{name}-{theme_name}"), last.expect("a frame"));
}

fn both_themes(name: &str, size: egui::Vec2, body: impl Fn(&mut egui::Ui) + Copy) {
    let _theme = theme::RestoreDefaultTheme;
    for (theme_name, app_theme) in [
        ("dark", theme::AppTheme::Dark),
        ("light", theme::AppTheme::Light),
    ] {
        frame(name, size, theme_name, app_theme, body);
    }
}

#[test]
#[ignore = "writes PNGs for a person to look at"]
fn account_gallery_journal() {
    if crate::ui::render_tests::gallery_dir().is_none() {
        return;
    }
    let view = view();
    let reviews = reviews();
    both_themes("account-journal-1100", vec2(1100.0, 900.0), |ui| {
        let mut state = JournalState::default();
        journal::show(ui, &mut state, &view, &reviews);
    });
}

#[test]
#[ignore = "writes PNGs for a person to look at"]
fn account_gallery_calendar() {
    if crate::ui::render_tests::gallery_dir().is_none() {
        return;
    }
    let view = view();
    let profile = crate::model::account::AccountProfile::new(54, "Paper Trading");
    let reviews = reviews();
    both_themes("account-calendar-1100", vec2(1100.0, 950.0), |ui| {
        let mut state = super::calendar::CalendarState::at_month(2026, 9);
        super::calendar::show(ui, &mut state, &view, &profile, &reviews);
    });
}

#[test]
#[ignore = "writes PNGs for a person to look at"]
fn account_gallery_overview() {
    if crate::ui::render_tests::gallery_dir().is_none() {
        return;
    }
    let view = view();
    let profile = crate::model::account::AccountProfile::new(54, "Paper Trading");
    both_themes("account-overview-1480", vec2(1480.0, 1000.0), |ui| {
        super::overview::show(ui, &view, &profile);
    });
    both_themes("account-overview-760", vec2(760.0, 1000.0), |ui| {
        super::overview::show(ui, &view, &profile);
    });
}

#[test]
#[ignore = "writes PNGs for a person to look at"]
fn account_gallery_trades() {
    if crate::ui::render_tests::gallery_dir().is_none() {
        return;
    }
    let _theme = theme::RestoreDefaultTheme;
    for width in [760.0, 1100.0, 1480.0] {
        for (theme_name, app_theme) in [
            ("dark", theme::AppTheme::Dark),
            ("light", theme::AppTheme::Light),
        ] {
            let reviews = reviews();
            frame(
                &format!("account-trades-{}", width as u32),
                vec2(width, 700.0),
                theme_name,
                app_theme,
                move |ui| {
                    super::trades::show(ui, &reviews, PaperCurrency::Usd);
                },
            );
        }
    }
}

#[test]
#[ignore = "writes PNGs for a person to look at"]
fn account_gallery_profile() {
    if crate::ui::render_tests::gallery_dir().is_none() {
        return;
    }
    let store: crate::store::SharedStore = std::sync::Arc::new(std::sync::Mutex::new(
        crate::store::Store::open_in_memory().unwrap(),
    ));
    let mut paper = crate::host::paper::PaperHost::load(store.clone());
    let mut host = crate::host::account::AccountHost::load(store);
    let id = paper
        .create_account(
            "Paper Trading",
            PaperCurrency::Usd,
            100_000.0,
            Default::default(),
        )
        .unwrap();
    let mut profile = crate::model::account::AccountProfile::new(id, "Paper Trading");
    profile.handle = "kbhsv".to_owned();
    profile.accent = Some("#17C972".to_owned());
    host.set_profile(profile.clone()).unwrap();
    let account = paper.snapshot().accounts.first().cloned().unwrap();
    let mut state = super::profile::ProfileState::default();
    let _theme = theme::RestoreDefaultTheme;
    for (theme_name, app_theme) in [
        ("dark", theme::AppTheme::Dark),
        ("light", theme::AppTheme::Light),
    ] {
        let mut screen = Screen::new(vec2(1180.0, 1200.0));
        egui_extras::install_image_loaders(&screen.ctx);
        theme::apply(&screen.ctx, app_theme);
        let mut last = None;
        for _ in 0..4 {
            last = Some(screen.run(Vec::new(), |ui| {
                let full = ui.max_rect();
                ui.painter().rect_filled(full, 0.0, theme::background());
                super::profile::show(ui, &mut state, &profile, &mut host, &account);
            }));
        }
        screen.save(
            &format!("account-profile-1180-{theme_name}"),
            last.expect("a frame"),
        );
    }
}

#[test]
#[ignore = "writes PNGs for a person to look at"]
fn account_gallery_overlay() {
    if crate::ui::render_tests::gallery_dir().is_none() {
        return;
    }
    let store: crate::store::SharedStore = std::sync::Arc::new(std::sync::Mutex::new(
        crate::store::Store::open_in_memory().unwrap(),
    ));
    let mut paper = crate::host::paper::PaperHost::load(store.clone());
    let mut host = crate::host::account::AccountHost::load(store);
    let id = paper
        .create_account(
            "Paper Trading",
            PaperCurrency::Usd,
            100_000.0,
            Default::default(),
        )
        .unwrap();
    let mut profile = crate::model::account::AccountProfile::new(id, "Paper Trading");
    profile.handle = "kbhsv".to_owned();
    host.set_profile(profile).unwrap();
    host.set_overlay_open(true);

    let _theme = theme::RestoreDefaultTheme;
    for (theme_name, app_theme) in [
        ("dark", theme::AppTheme::Dark),
        ("light", theme::AppTheme::Light),
    ] {
        let mut screen = Screen::new(vec2(1400.0, 900.0));
        egui_extras::install_image_loaders(&screen.ctx);
        theme::apply(&screen.ctx, app_theme);
        let ctx = screen.ctx.clone();
        let mut draw = |screen: &mut Screen| {
            screen.run(Vec::new(), |ui| {
                let full = ui.max_rect();
                ui.painter().rect_filled(full, 0.0, theme::background());
                super::show_overlay(&ctx, &mut paper, &mut host);
            })
        };
        for _ in 0..4 {
            draw(&mut screen);
        }
        // The mark is decoded off the frame's thread; wait for it so the picture shows it
        // instead of the loading arc.
        for _ in 0..200 {
            if !ctx.has_pending_images() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
            draw(&mut screen);
        }
        let last = draw(&mut screen);
        screen.save(&format!("account-overlay-{theme_name}"), last);
    }
}

#[test]
#[ignore = "writes PNGs for a person to look at"]
fn account_gallery_review_sheet() {
    if crate::ui::render_tests::gallery_dir().is_none() {
        return;
    }
    let _theme = theme::RestoreDefaultTheme;
    let mut screen = Screen::new(vec2(900.0, 900.0));
    egui_extras::install_image_loaders(&screen.ctx);
    theme::apply(&screen.ctx, theme::AppTheme::Dark);
    let ctx = screen.ctx.clone();
    let mut review = reviews().remove(0);
    let mut textures = std::collections::HashMap::new();
    let mut last = None;
    for _ in 0..4 {
        last = Some(screen.run(Vec::new(), |ui| {
            let full = ui.max_rect();
            ui.painter().rect_filled(full, 0.0, theme::background());
            review::show(&ctx, &mut review, PaperCurrency::Usd, &mut textures);
        }));
    }
    screen.save("account-review-sheet-dark", last.expect("a frame"));
}

#[test]
#[ignore = "writes PNGs for a person to look at; reads journal/7 of XDG_DATA_HOME"]
fn account_gallery_review_shots() {
    if crate::ui::render_tests::gallery_dir().is_none() {
        return;
    }
    let _theme = theme::RestoreDefaultTheme;
    for (theme_name, app_theme) in [
        ("dark", theme::AppTheme::Dark),
        ("light", theme::AppTheme::Light),
    ] {
        let mut screen = Screen::new(vec2(560.0, 1000.0));
        egui_extras::install_image_loaders(&screen.ctx);
        theme::apply(&screen.ctx, app_theme);
        let mut last = None;
        for _ in 0..30 {
            last = Some(screen.run(Vec::new(), |ui| {
                let full = ui.max_rect();
                ui.painter().rect_filled(full, 0.0, theme::background());
                let mut review = shot_review();
                let mut textures = std::collections::HashMap::new();
                let _ = review::show(ui.ctx(), &mut review, PaperCurrency::Usd, &mut textures);
            }));
        }
        screen.save(
            &format!("account-review-shots-{theme_name}"),
            last.expect("a frame"),
        );
    }
}

fn shot_review() -> TradeReview {
    let trade = close(
        7,
        "BTCUSDT",
        1_700_144_000_000,
        1_700_288_000_000,
        36_000.0,
        37_200.0,
        1.0,
    );
    let group = group_closed_trades(&[trade]).pop().expect("one group");
    let mut review = TradeReview::from_group(&group, NOW);
    review.exit_reason = ExitReason::TakeProfit;
    review.note = "Entered the range low, exit into the prior high.".to_owned();
    review.tags = vec!["range".to_owned()];
    review.lesson = "Wait for the retest before the entry.".to_owned();
    review.shots = vec!["journal/7/7-binance-btcusdt-long-1700144000000/trade.png".to_owned()];
    review
}
