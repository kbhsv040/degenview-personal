//! The Account tab: a person's paper account as a room rather than a table. The bar switches the
//! account, the sections look at the same ledger from four sides, and Profile holds what makes it
//! theirs. The journal reviews and screenshots of a later phase hang off the same tab.

use super::calendar::{self, CalendarState};
use super::journal;
use super::overview;
use super::profile::{self, ProfileState};
use super::review;
use super::shot;
use super::trades;
use crate::clock::now_ms;
use crate::host::account::AccountHost;
use crate::host::paper::PaperHost;
use crate::i18n::tr;
use crate::model::paper::{
    PaperAccount, PaperAccountMetrics, PaperClosedTrade, PaperCurrency, PaperFill,
    PaperJournalEntry, PaperOrder, PaperPosition,
};
use crate::model::trade_review::{EntryContext, TradeGroup, TradeReview, group_closed_trades};
use crate::service::work_queue;
use crate::ui::icons::Icon;
use crate::ui::kit;
use crate::ui::kit::bar::{self, Button, Item};
use crate::ui::kit::header_controls;
use crate::ui::theme;
use degenview_market_core::{Timeframe, VenueSymbol};
use eframe::egui::{self, Ui};
use std::collections::HashSet;
use std::sync::Arc;

/// The widest the page grows, as on the Portfolio tab.
const CONTENT_MAX_WIDTH: f32 = 1480.0;
const PAGE_MARGIN: f32 = 16.0;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum AccountSection {
    #[default]
    Overview,
    Calendar,
    Trades,
    Journal,
    Profile,
}

impl AccountSection {
    const ALL: [Self; 5] = [
        Self::Overview,
        Self::Calendar,
        Self::Trades,
        Self::Journal,
        Self::Profile,
    ];

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Overview => tr!("Overview"),
            Self::Calendar => tr!("Trade calendar"),
            Self::Trades => tr!("Trades"),
            Self::Journal => tr!("Journal"),
            Self::Profile => tr!("Profile"),
        }
    }

    fn icon(self) -> Icon {
        match self {
            Self::Overview => Icon::ChartLine,
            Self::Calendar => Icon::Calendar,
            Self::Trades => Icon::List,
            Self::Journal => Icon::Books,
            Self::Profile => Icon::PersonCircle,
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct AccountChoice {
    pub id: u64,
    pub name: String,
}

#[derive(Clone, Debug)]
pub(super) struct PositionRow {
    pub position: PaperPosition,
    pub mark: Option<f64>,
    pub unrealized: f64,
    pub return_ratio: Option<f64>,
}

pub(super) struct AccountView {
    pub revision: u64,
    pub selected: Option<u64>,
    pub account: Option<PaperAccount>,
    pub accounts: Vec<AccountChoice>,
    pub positions: Vec<PositionRow>,
    pub trades: Vec<PaperClosedTrade>,
    /// The account's orders and fills, read for the exit reason a fill tells.
    pub orders: Vec<PaperOrder>,
    pub fills: Vec<PaperFill>,
    /// The closed trades folded into one entry per position, so part-closes count once.
    pub groups: Vec<TradeGroup>,
    pub journal: Vec<PaperJournalEntry>,
    pub metrics: Option<PaperAccountMetrics>,
    pub unrealized: f64,
    pub day_pnl: f64,
    pub total_pnl: f64,
    pub win_rate: Option<f64>,
}

impl AccountView {
    fn build(host: &PaperHost, now_ms: i64) -> Self {
        let snapshot = host.snapshot();
        let selected = snapshot
            .selected_account_id
            .filter(|id| snapshot.accounts.iter().any(|account| account.id == *id))
            .or_else(|| snapshot.accounts.first().map(|account| account.id));
        let account = selected
            .and_then(|id| snapshot.accounts.iter().find(|account| account.id == id))
            .cloned();
        let orders = snapshot.orders.clone();
        let fills = snapshot.fills.clone();
        let mine = |owner: u64| Some(owner) == selected;
        let positions: Vec<PositionRow> = snapshot
            .positions
            .iter()
            .filter(|position| mine(position.account_id))
            .map(|position| PositionRow {
                position: position.clone(),
                mark: host.mark(position),
                unrealized: host.unrealized_pnl(position),
                return_ratio: host.return_ratio(position),
            })
            .collect();
        let mut trades: Vec<PaperClosedTrade> = snapshot
            .closed_trades
            .iter()
            .filter(|trade| mine(trade.account_id))
            .cloned()
            .collect();
        trades.sort_by_key(|trade| std::cmp::Reverse(trade.exit_timestamp));
        let groups = group_closed_trades(&trades);
        let mut journal: Vec<PaperJournalEntry> = snapshot
            .journal
            .iter()
            .filter(|entry| mine(entry.account_id))
            .cloned()
            .collect();
        journal.sort_by_key(|entry| std::cmp::Reverse(entry.timestamp));

        let metrics = selected.map(|id| host.metrics(id));
        let unrealized = positions.iter().map(|row| row.unrealized).sum();
        let offset = crate::service::system::timezone::local_utc_offset_secs(now_ms);
        let (day_start, day_end) = local_day_bounds(now_ms, offset);
        let realized_today: f64 = groups
            .iter()
            .filter(|group| group.exit_timestamp >= day_start && group.exit_timestamp < day_end)
            .map(|group| group.net_pnl)
            .sum();
        let total_pnl = metrics
            .as_ref()
            .zip(account.as_ref())
            .map_or(0.0, |(metrics, account)| {
                metrics.equity - account.initial_balance
            });
        let wins = groups.iter().filter(|group| group.net_pnl > 0.0).count();
        let win_rate = (!groups.is_empty()).then(|| wins as f64 / groups.len() as f64);
        Self {
            revision: host.revision(),
            selected,
            account,
            accounts: snapshot
                .accounts
                .iter()
                .map(|account| AccountChoice {
                    id: account.id,
                    name: account.name.clone(),
                })
                .collect(),
            positions,
            trades,
            orders,
            fills,
            groups,
            journal,
            metrics,
            unrealized,
            day_pnl: realized_today + unrealized,
            total_pnl,
            win_rate,
        }
    }

    pub(super) fn currency(&self) -> PaperCurrency {
        self.account
            .as_ref()
            .map_or(PaperCurrency::Usd, |account| account.base_currency)
    }
}

fn local_day_bounds(now_ms: i64, offset_secs: i64) -> (i64, i64) {
    const DAY: i64 = 86_400_000;
    let offset = offset_secs * 1_000;
    let local = now_ms + offset;
    let start = local.div_euclid(DAY) * DAY;
    (start - offset, start + DAY - offset)
}

pub struct AccountTab {
    id: u64,
    section: AccountSection,
    cached: Option<Arc<AccountView>>,
    calendar: CalendarState,
    journal: journal::JournalState,
    profile: ProfileState,
    /// The reviews of the account shown, refreshed when the paper engine's revision moves.
    reviews: Vec<TradeReview>,
    reviews_key: Option<(u64, Option<u64>)>,
    /// The review being edited, if the sheet is open. Closing without Save drops it.
    review_draft: Option<TradeReview>,
    /// The entry-context reading under way, if any: its review and the answer's handle.
    context_job: Option<(String, work_queue::Pending<Option<EntryContext>>)>,
    /// The review whose context the worker should read next.
    context_wanted: Option<String>,
    /// Reviews whose context could not be read, so the worker does not try them again.
    context_failed: HashSet<String>,
    /// The review sheet's pictures, decoded once per file and dropped when the sheet closes.
    shot_textures: std::collections::HashMap<String, egui::TextureHandle>,
}

impl AccountTab {
    pub fn new(id: u64) -> Self {
        Self {
            id,
            section: AccountSection::Overview,
            cached: None,
            calendar: CalendarState::default(),
            journal: journal::JournalState::default(),
            profile: ProfileState::default(),
            reviews: Vec::new(),
            reviews_key: None,
            review_draft: None,
            context_job: None,
            context_wanted: None,
            context_failed: HashSet::new(),
            shot_textures: std::collections::HashMap::new(),
        }
    }

    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn title(&self) -> &'static str {
        tr!("Account")
    }

    fn view(&mut self, host: &PaperHost) -> Arc<AccountView> {
        let now = now_ms();
        if let Some(view) = &self.cached
            && view.revision == host.revision()
        {
            return Arc::clone(view);
        }
        let view = Arc::new(AccountView::build(host, now));
        self.cached = Some(Arc::clone(&view));
        view
    }

    pub fn ui(&mut self, ui: &mut Ui, paper: &mut PaperHost, account: &mut AccountHost) {
        let view = self.view(paper);
        // Reviews are derived from the closed trades, which only change with the engine's
        // revision. Syncing per frame would write `updated_at` every frame.
        let key = (view.revision, view.selected);
        if self.reviews_key != Some(key) {
            if let Some(selected) = view.selected {
                match account.sync_reviews(selected, &view.trades, &view.orders, &view.fills) {
                    Ok(reviews) => self.reviews = reviews,
                    Err(_) => self.reviews.clear(),
                }
            } else {
                self.reviews.clear();
            }
            self.reviews_key = Some(key);
            if let Some(newest) = self.reviews.first()
                && newest.context.is_none()
            {
                self.context_wanted = Some(newest.id.clone());
            }
        }
        self.poll_context(account);
        self.request_context(ui.ctx());
        egui::Panel::top(egui::Id::unique(("account-header", self.id)))
            .exact_size(kit::bar::HEIGHT)
            .frame(egui::Frame::new().fill(theme::chrome()))
            .show(ui, |ui| {
                self.show_bar(ui, paper, account, &view);
            });

        if view.account.is_some() {
            egui::Panel::top(egui::Id::unique(("account-sections", self.id)))
                .exact_size(64.0)
                .frame(
                    egui::Frame::new()
                        .fill(theme::background())
                        .inner_margin(egui::Margin::symmetric(0, 12)),
                )
                .show(ui, |ui| {
                    aligned(ui, |ui| {
                        let items = AccountSection::ALL.map(|section| kit::TabItem {
                            value: section,
                            title: section.label(),
                            icon: section.icon(),
                            count: 0,
                        });
                        kit::tab_bar_regular(
                            ui,
                            egui::Id::unique(("account-sections-tabs", self.id)),
                            &items,
                            &mut self.section,
                        );
                    });
                });
        }

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(theme::background())
                    .inner_margin(egui::Margin::ZERO),
            )
            .show(ui, |ui| {
                capped(ui, |ui| {
                    ui.add_space(16.0);
                    ui.horizontal(|ui| {
                        ui.add_space(PAGE_MARGIN);
                        ui.vertical(|ui| {
                            ui.set_width((ui.available_width() - PAGE_MARGIN).max(0.0));
                            if let Some((notice, is_error)) = account.notice() {
                                let tint = if is_error { kit::RED } else { theme::UP };
                                if kit::notice_card(
                                    ui,
                                    if is_error {
                                        Icon::Triangle
                                    } else {
                                        Icon::CheckmarkSeal
                                    },
                                    tint,
                                    &notice,
                                    None,
                                    Some(tr!("Dismiss")),
                                ) {
                                    account.clear_notice();
                                }
                                ui.add_space(12.0);
                            }
                            if let Some(error) = account.load_error() {
                                if kit::notice_card(
                                    ui,
                                    Icon::Triangle,
                                    kit::RED,
                                    tr!("The account profiles are unreadable"),
                                    Some(error),
                                    None,
                                ) {}
                                ui.add_space(12.0);
                            }
                            match view.account.as_ref() {
                                None => empty_account(ui, paper, account),
                                Some(account_data) => {
                                    let profile = account.profile(account_data);
                                    match self.section {
                                        AccountSection::Overview => {
                                            if let Some(id) = overview::show(ui, &view, &profile) {
                                                self.open_review(&id);
                                            }
                                        }
                                        AccountSection::Calendar => {
                                            if let Some(id) = calendar::show(
                                                ui,
                                                &mut self.calendar,
                                                &view,
                                                &profile,
                                                &self.reviews,
                                            ) {
                                                self.open_review(&id);
                                            }
                                        }
                                        AccountSection::Trades => {
                                            if let Some(id) =
                                                trades::show(ui, &self.reviews, view.currency())
                                            {
                                                self.open_review(&id);
                                            }
                                        }
                                        AccountSection::Journal => {
                                            if let Some(id) = journal::show(
                                                ui,
                                                &mut self.journal,
                                                &view,
                                                &self.reviews,
                                            ) {
                                                self.open_review(&id);
                                            }
                                        }
                                        AccountSection::Profile => {
                                            profile::show(
                                                ui,
                                                &mut self.profile,
                                                &profile,
                                                account,
                                                account_data,
                                            );
                                        }
                                    }
                                }
                            }
                        });
                    });
                });
            });

        if let Some(mut draft) = self.review_draft.take() {
            // The worker may have read the context after the sheet opened; a save must keep it
            // rather than write the draft's older, empty one over it.
            if draft.context.is_none()
                && let Some(stored) = self.reviews.iter().find(|review| review.id == draft.id)
            {
                draft.context = stored.context.clone();
            }
            if draft.shots.is_empty()
                && let Some(stored) = self.reviews.iter().find(|review| review.id == draft.id)
            {
                draft.shots = stored.shots.clone();
            }
            let outcome = review::show(
                ui.ctx(),
                &mut draft,
                view.currency(),
                &mut self.shot_textures,
            );
            if outcome.paste {
                match shot::paste(&draft) {
                    Ok(path) => {
                        draft.shots = vec![path];
                        self.shot_textures.clear();
                        if let Err(error) = account.save_review(&draft) {
                            account.set_notice(error, true);
                        }
                        if let Some(stored) =
                            self.reviews.iter_mut().find(|review| review.id == draft.id)
                        {
                            *stored = draft.clone();
                        }
                    }
                    Err(error) => account.set_notice(error, true),
                }
            }
            if outcome.save {
                match account.save_review(&draft) {
                    Ok(()) => {
                        if let Some(stored) = self.reviews.iter_mut().find(|r| r.id == draft.id) {
                            *stored = draft.clone();
                        }
                    }
                    Err(error) => account.set_notice(error, true),
                }
            }
            if !outcome.close {
                self.review_draft = Some(draft);
            } else {
                self.shot_textures.clear();
            }
        }
    }

    /// Takes a finished entry-context reading and keeps it on the review.
    fn poll_context(&mut self, account: &mut AccountHost) {
        let Some((id, mut job)) = self.context_job.take() else {
            return;
        };
        let Some(context) = job.poll_or(|| None) else {
            self.context_job = Some((id, job));
            return;
        };
        if let Some(review) = self.reviews.iter_mut().find(|review| review.id == id) {
            match context {
                Some(context) => {
                    review.context = Some(context.clone());
                    if let Err(error) = account.save_review(review) {
                        account.set_notice(error, true);
                    }
                    if let Some(draft) = &mut self.review_draft
                        && draft.id == id
                        && draft.context.is_none()
                    {
                        draft.context = Some(context);
                    }
                }
                None => {
                    self.context_failed.insert(id);
                }
            }
        }
    }

    /// Opens a review in the sheet and asks for its entry context and pictures if it has none.
    fn open_review(&mut self, id: &str) {
        self.review_draft = self.reviews.iter().find(|review| review.id == id).cloned();
        if self
            .review_draft
            .as_ref()
            .is_some_and(|draft| draft.context.is_none())
        {
            self.context_wanted = Some(id.to_owned());
        }
    }

    /// Reads the entry context the tab asked for, through the provider's work queue, and keeps
    /// the answer on the review.
    fn request_context(&mut self, ctx: &egui::Context) {
        if self.context_job.is_some() {
            return;
        }
        // The newest review is asked for first; after it, every older review missing its
        // values is read too, so the indicator picture is kept without opening each sheet.
        let id = self.context_wanted.clone().or_else(|| {
            self.reviews
                .iter()
                .find(|review| {
                    review.context.is_none() && !self.context_failed.contains(&review.id)
                })
                .map(|review| review.id.clone())
        });
        let Some(id) = id else {
            return;
        };
        self.context_wanted = None;
        if self.context_failed.contains(&id) {
            return;
        }
        let Some(review) = self
            .reviews
            .iter()
            .find(|review| review.id == id && review.context.is_none())
            .cloned()
        else {
            return;
        };
        let source = review.instrument.source;
        let job = work_queue::start_for(source, Some(ctx.into()), move || {
            read_entry_context(&review)
        });
        self.context_job = Some((id, job));
    }

    fn show_bar(
        &mut self,
        ui: &mut Ui,
        paper: &mut PaperHost,
        account: &mut AccountHost,
        view: &AccountView,
    ) {
        let account_name = view.account.as_ref().map_or_else(
            || tr!("No account").to_owned(),
            |account_data| {
                account
                    .profile(account_data)
                    .name(&account_data.name)
                    .to_owned()
            },
        );
        let mut account_button = BarButton::new("account", tr!("Switch paper account"))
            .icon(Icon::Briefcase)
            .label(account_name)
            .with_menu(BarMenu::Accounts)
            .chevron();
        account_button.keep_label = true;
        let mut left = vec![Item::Button(account_button)];
        if view.account.is_none() {
            left.push(Item::Separator);
        }
        let mut right = Vec::new();
        if !account.has_demo(paper) {
            right.push(Item::Button(
                BarButton::new("create-demo", tr!("Create the 10k USD demo account"))
                    .icon(Icon::Plus)
                    .label(tr!("Demo 10k"))
                    .on_click(BarAction::CreateDemo),
            ));
        }
        right.push(Item::Button(
            BarButton::new("profile", tr!("Edit profile"))
                .icon(Icon::Pencil)
                .on_click(BarAction::EditProfile),
        ));
        right.push(Item::Button(
            BarButton::new("overlay", tr!("Open the account overlay"))
                .icon(Icon::PersonCircle)
                .on_click(BarAction::OpenOverlay),
        ));

        let names: Vec<String> = view
            .accounts
            .iter()
            .map(|choice| choice.name.clone())
            .collect();
        let labels: Vec<&str> = names.iter().map(String::as_str).collect();
        let actions = bar::show(ui, &left, &right, |ui, menu, response, _| match menu {
            BarMenu::Accounts => {
                kit::fitted_menu(ui, response, egui::RectAlign::BOTTOM_START, &labels, |ui| {
                    for choice in &view.accounts {
                        if header_controls::choice(
                            ui,
                            &choice.name,
                            view.selected == Some(choice.id),
                        ) && let Err(error) = paper.select_account(choice.id)
                        {
                            account.set_notice(error.to_string(), true);
                        }
                    }
                });
            }
        });
        for action in actions {
            match action {
                BarAction::CreateDemo => {
                    if let Err(error) = account.ensure_demo(paper) {
                        account.set_notice(error, true);
                    } else {
                        self.section = AccountSection::Overview;
                    }
                }
                BarAction::EditProfile => self.section = AccountSection::Profile,
                BarAction::OpenOverlay => account.set_overlay_open(true),
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum BarAction {
    CreateDemo,
    EditProfile,
    OpenOverlay,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum BarMenu {
    Accounts,
}

type BarButton = Button<BarAction, BarMenu>;

/// How many bars before the entry the entry context is warmed with.
const CONTEXT_WARMUP_BARS: i64 = 400;
/// The bars the entry context is read on; the plan's default timeframe for a paper trade.
const CONTEXT_TIMEFRAME: &str = "2h";

/// Reads a trade's entry context from its market's candles. This is network work: call it on a
/// worker thread, never on the UI thread.
fn read_entry_context(review: &TradeReview) -> Option<EntryContext> {
    let instrument = &review.instrument;
    let symbol_text = if instrument.symbol.is_empty() {
        instrument
            .key
            .split_once(':')
            .map_or(instrument.key.as_str(), |(_, symbol)| symbol)
    } else {
        instrument.symbol.as_str()
    };
    let timeframe = Timeframe::parse(CONTEXT_TIMEFRAME).ok()?;
    let bar = timeframe.nominal_ms();
    let symbol = VenueSymbol::new(instrument.source, symbol_text);
    let request = degenview_market::venue::candles::CandleRequest {
        symbol: &symbol,
        timeframe,
        span: degenview_market::venue::candles::Span::Between {
            start_ms: review.entry_timestamp - CONTEXT_WARMUP_BARS * bar,
            end_ms: review.entry_timestamp + 2 * bar,
            max: (CONTEXT_WARMUP_BARS + 8) as usize,
        },
    };
    let candles = crate::service::fetch_candles(&request).ok()?;
    EntryContext::read(&candles, review.entry_timestamp)
}

fn empty_account(ui: &mut Ui, paper: &mut PaperHost, account: &mut AccountHost) {
    ui.add_space(40.0);
    ui.vertical_centered(|ui| {
        let width = ui.available_width().min(420.0);
        ui.allocate_ui(egui::vec2(width, 300.0), |ui| {
            let rect = ui.max_rect();
            kit::empty_state(
                ui,
                rect,
                Icon::PersonCircle,
                tr!("No account to show yet"),
                tr!("Create a demo account with 10,000 USD and start with a clean room. Account 1 is never touched."),
            );
            ui.add_space(8.0);
            if kit::large_prominent_button(ui, tr!("Create demo account"), true, 180.0).clicked()
                && let Err(error) = account.ensure_demo(paper)
            {
                account.set_notice(error, true);
            }
        });
    });
}

fn capped<R>(ui: &mut Ui, content: impl FnOnce(&mut Ui) -> R) -> R {
    let full = ui.max_rect();
    let width = full.width().min(CONTENT_MAX_WIDTH);
    let column = egui::Rect::from_min_max(
        egui::pos2(full.center().x - width / 2.0, full.top()),
        egui::pos2(full.center().x + width / 2.0, full.bottom()),
    );
    ui.scope_builder(egui::UiBuilder::new().max_rect(column), content)
        .inner
}

fn aligned<R>(ui: &mut Ui, content: impl FnOnce(&mut Ui) -> R) -> R {
    capped(ui, |ui| {
        let inset = ui.max_rect().shrink2(egui::vec2(PAGE_MARGIN, 0.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(inset), content)
            .inner
    })
}
