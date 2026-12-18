//! Trade reviews: one record for each trade a paper account closed, the notes the person
//! writes about it, and the pictures taken when it opened and closed.
//!
//! A review is local to this Mac and never synced. It is derived from the closed trades of the
//! paper engine, not written by it: `group_closed_trades` folds the part-closes of one position
//! (same account, instrument, side and entry time) into a single trade, and
//! [`crate::store::trade_review::Store::sync_trade_reviews`] refreshes the derived numbers while
//! keeping what the person wrote.

use crate::model::indicators::{bollinger, ema, rsi};
use crate::model::paper::{
    PaperClosedTrade, PaperFill, PaperInstrument, PaperOrder, PaperOrderRole, PaperOrderSide,
    PaperPositionSide,
};
use degenview_market_core::Kline;
use serde::{Deserialize, Serialize};

/// Why a trade ended, as well as it can be told from the account's orders.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ExitReason {
    StopLoss,
    TakeProfit,
    Manual,
    /// No order explains the exit (the engine closed it, or the orders are gone).
    #[default]
    Unknown,
}

/// How the trade ended, for the calendar and the list.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TradeOutcome {
    Win,
    Loss,
    #[default]
    Breakeven,
}

impl TradeOutcome {
    pub fn of_net(net_pnl: f64) -> Self {
        if net_pnl > 0.0 {
            Self::Win
        } else if net_pnl < 0.0 {
            Self::Loss
        } else {
            Self::Breakeven
        }
    }
}

/// The indicator picture when the trade opened, read from the chart's candles (Phase 4). Every
/// field is optional so a review can be written before the context exists, and a read that fails
/// costs only the fields it could not fill.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct EntryContext {
    #[serde(default)]
    pub rsi14: Option<f64>,
    #[serde(default)]
    pub ema20: Option<f64>,
    #[serde(default)]
    pub ema50: Option<f64>,
    #[serde(default)]
    pub bollinger_upper: Option<f64>,
    #[serde(default)]
    pub bollinger_lower: Option<f64>,
    #[serde(default)]
    pub atr14: Option<f64>,
    #[serde(default)]
    pub adx14: Option<f64>,
    #[serde(default)]
    pub chop14: Option<f64>,
    /// Where the Bollinger-band width sat among the chart's recent bars, 0–100.
    #[serde(default)]
    pub bbw_percentile: Option<f64>,
    /// EMA50 change over the last bars, in percent.
    #[serde(default)]
    pub ema_slope: Option<f64>,
    /// The entry close's distance from EMA 20, in percent.
    #[serde(default)]
    pub distance_to_ema_pct: Option<f64>,
    /// Where the entry close sat between the Bollinger bands: 0 the lower, 1 the upper.
    #[serde(default)]
    pub band_position: Option<f64>,
    /// The entry bar's volume against the average of the bars before it.
    #[serde(default)]
    pub volume_ratio: Option<f64>,
    /// How many of the range conditions held (ADX 14 < 25, CHOP 14 > 55, BBW percentile < 35).
    #[serde(default)]
    pub range_score: Option<u8>,
}

impl EntryContext {
    /// The indicator picture at `entry_ms`, read from `candles` (the market's own bars, oldest
    /// first). Only bars that opened at or before the entry are used, so a bar after the entry
    /// can never leak into the reading. `None` when no bar reaches that far back.
    ///
    /// `range_score` counts the three conditions of a range: ADX 14 below 25, CHOP 14 above 55,
    /// and the Bollinger-band width in the lowest 35 percent of the last hundred bars. A
    /// condition it cannot read counts as not held.
    pub fn read(candles: &[Kline], entry_ms: i64) -> Option<Self> {
        let index = candles
            .iter()
            .rposition(|candle| candle.open_time <= entry_ms)?;
        let window = &candles[..=index];
        let last = |series: &[Option<f64>]| series.last().copied().flatten();

        let mut context = Self::default();
        context.rsi14 = last(&rsi(window, 14));
        let ema20 = ema(window, 20);
        let ema50 = ema(window, 50);
        context.ema20 = last(&ema20);
        context.ema50 = last(&ema50);
        if let (Some(now), Some(before)) = (
            last(&ema50),
            ema50
                .len()
                .checked_sub(4)
                .and_then(|i| ema50.get(i).copied().flatten()),
        ) && before != 0.0
        {
            context.ema_slope = Some((now - before) / before * 100.0);
        }

        let (upper, middle, lower) = bollinger(window, 20, 2.0);
        context.bollinger_upper = last(&upper);
        context.bollinger_lower = last(&lower);
        if let Some(close) = window.last().map(|candle| candle.close) {
            if let Some(ema20) = context.ema20
                && ema20 != 0.0
            {
                context.distance_to_ema_pct = Some((close - ema20) / ema20 * 100.0);
            }
            if let (Some(upper), Some(lower)) = (context.bollinger_upper, context.bollinger_lower)
                && (upper - lower).abs() > f64::EPSILON
            {
                context.band_position = Some((close - lower) / (upper - lower));
            }
        }
        context.atr14 = atr(window, 14);
        context.adx14 = adx(window, 14);
        context.chop14 = chop(window, 14);
        context.bbw_percentile = band_width_percentile(&upper, &middle, &lower);
        context.volume_ratio = volume_ratio(window, 20);
        context.range_score = Some(
            u8::from(context.adx14.is_some_and(|value| value < 25.0))
                + u8::from(context.chop14.is_some_and(|value| value > 55.0))
                + u8::from(context.bbw_percentile.is_some_and(|value| value < 35.0)),
        );
        Some(context)
    }
}

/// A bar's true range, index-aligned with `candles`.
fn true_ranges(candles: &[Kline]) -> Vec<f64> {
    let mut ranges = Vec::with_capacity(candles.len());
    for (i, candle) in candles.iter().enumerate() {
        let high_low = candle.high - candle.low;
        let range = if i == 0 {
            high_low
        } else {
            let previous_close = candles[i - 1].close;
            high_low
                .max((candle.high - previous_close).abs())
                .max((candle.low - previous_close).abs())
        };
        ranges.push(range);
    }
    ranges
}

/// Wilder's ATR of the last bar.
fn atr(candles: &[Kline], period: usize) -> Option<f64> {
    if period == 0 || candles.len() <= period {
        return None;
    }
    let ranges = true_ranges(candles);
    let mut value = ranges[1..=period].iter().sum::<f64>() / period as f64;
    for range in &ranges[period + 1..] {
        value = (value * (period - 1) as f64 + range) / period as f64;
    }
    (value > 0.0).then_some(value)
}

/// Wilder's ADX of the last bar.
fn adx(candles: &[Kline], period: usize) -> Option<f64> {
    if period == 0 || candles.len() <= period * 2 {
        return None;
    }
    let mut plus = vec![0.0; candles.len()];
    let mut minus = vec![0.0; candles.len()];
    for i in 1..candles.len() {
        let up = candles[i].high - candles[i - 1].high;
        let down = candles[i - 1].low - candles[i].low;
        plus[i] = if up > down && up > 0.0 { up } else { 0.0 };
        minus[i] = if down > up && down > 0.0 { down } else { 0.0 };
    }
    let mut plus_sum: f64 = plus[1..=period].iter().sum();
    let mut minus_sum: f64 = minus[1..=period].iter().sum();
    let period_f = period as f64;
    let direction = |plus_sum: f64, minus_sum: f64| {
        if plus_sum + minus_sum > 0.0 {
            100.0 * (plus_sum - minus_sum).abs() / (plus_sum + minus_sum)
        } else {
            0.0
        }
    };
    let mut readings = vec![direction(plus_sum, minus_sum)];
    for i in (period + 1)..candles.len() {
        plus_sum = plus_sum - plus_sum / period_f + plus[i];
        minus_sum = minus_sum - minus_sum / period_f + minus[i];
        readings.push(direction(plus_sum, minus_sum));
    }
    if readings.len() < period {
        return None;
    }
    let mut value = readings[..period].iter().sum::<f64>() / period_f;
    for reading in &readings[period..] {
        value = (value * (period - 1) as f64 + reading) / period_f;
    }
    Some(value)
}

/// The Choppiness Index of the last `period` bars, 0 to 100: high in a range.
fn chop(candles: &[Kline], period: usize) -> Option<f64> {
    if period < 2 || candles.len() <= period {
        return None;
    }
    let ranges = true_ranges(candles);
    let window = &candles[candles.len() - period..];
    let range_sum: f64 = ranges[candles.len() - period..].iter().sum();
    let highest = window
        .iter()
        .fold(f64::MIN, |high, candle| high.max(candle.high));
    let lowest = window
        .iter()
        .fold(f64::MAX, |low, candle| low.min(candle.low));
    let span = highest - lowest;
    if span <= 0.0 || range_sum <= 0.0 {
        return None;
    }
    let value = 100.0 * (range_sum / span).log10() / (period as f64).log10();
    Some(value.clamp(0.0, 100.0))
}

/// Where the newest Bollinger-band width sits among the last hundred, 0 to 100.
fn band_width_percentile(
    upper: &[Option<f64>],
    middle: &[Option<f64>],
    lower: &[Option<f64>],
) -> Option<f64> {
    let mut widths = Vec::new();
    for i in 0..upper.len() {
        if let (Some(upper), Some(middle), Some(lower)) = (upper[i], middle[i], lower[i])
            && middle != 0.0
        {
            widths.push((upper - lower) / middle * 100.0);
        }
    }
    let current = *widths.last()?;
    let recent = &widths[widths.len().saturating_sub(100)..];
    let hits = recent.iter().filter(|width| **width <= current).count();
    Some(hits as f64 / recent.len() as f64 * 100.0)
}

/// The newest bar's volume against the average of the `period` bars before it.
fn volume_ratio(candles: &[Kline], period: usize) -> Option<f64> {
    let index = candles.len().checked_sub(1)?;
    let start = (index + 1).saturating_sub(period);
    if index - start < 5 {
        return None;
    }
    let average = candles[start..index]
        .iter()
        .map(|candle| candle.volume)
        .sum::<f64>()
        / (index - start) as f64;
    (average > 0.0).then(|| candles[index].volume / average)
}

/// One trade: the part-closes of a position folded together, with the person's notes.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct TradeReview {
    /// Stable identity: account, instrument, side and entry time.
    pub id: String,
    pub account_id: u64,
    pub instrument: PaperInstrument,
    #[serde(default)]
    pub side: PaperPositionSide,
    /// Epoch milliseconds of the first entry.
    pub entry_timestamp: i64,
    /// Epoch milliseconds of the last close.
    pub exit_timestamp: i64,
    /// Quantity-weighted average of the entries.
    pub entry_price: f64,
    /// Quantity-weighted average of the exits.
    pub exit_price: f64,
    /// The quantity closed by the trade, summed over its part-closes.
    pub quantity: f64,
    /// Gross profit summed over the part-closes, before commissions.
    pub gross_pnl: f64,
    /// Net profit summed over the part-closes.
    pub net_pnl: f64,
    pub commission: f64,
    /// How many part-closes make up the trade.
    pub closes: usize,
    #[serde(default)]
    pub outcome: TradeOutcome,
    #[serde(default)]
    pub exit_reason: ExitReason,
    /// Whether the person has gone through this review. Kept as written; nothing derives it.
    #[serde(default)]
    pub reviewed: bool,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub note: String,
    /// What the person wants to do better next time, in their own words.
    #[serde(default)]
    pub lesson: String,
    /// Pictures of the chart at entry and exit, relative to the app's data directory.
    #[serde(default)]
    pub shots: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<EntryContext>,
    /// Epoch milliseconds.
    pub created_at: i64,
    /// Epoch milliseconds.
    pub updated_at: i64,
}

impl TradeReview {
    /// The identity of the trade a part-close belongs to.
    pub fn id_of(trade: &PaperClosedTrade) -> String {
        format!(
            "{}|{}|{}|{}",
            trade.account_id,
            trade.instrument.key,
            side_key(trade.side),
            trade.entry_timestamp
        )
    }

    /// A review made from one group of part-closes, with nothing written by the person yet.
    pub fn from_group(group: &TradeGroup, now_ms: i64) -> Self {
        let first = &group.trades[0];
        Self {
            id: group.id.clone(),
            account_id: first.account_id,
            instrument: first.instrument.clone(),
            side: first.side,
            entry_timestamp: first.entry_timestamp,
            exit_timestamp: group.exit_timestamp,
            entry_price: group.entry_price,
            exit_price: group.exit_price,
            quantity: group.quantity,
            gross_pnl: group.gross_pnl,
            net_pnl: group.net_pnl,
            commission: group.commission,
            closes: group.trades.len(),
            outcome: TradeOutcome::of_net(group.net_pnl),
            exit_reason: ExitReason::Unknown,
            reviewed: false,
            tags: Vec::new(),
            note: String::new(),
            lesson: String::new(),
            shots: Vec::new(),
            context: None,
            created_at: now_ms,
            updated_at: now_ms,
        }
    }

    /// Takes the numbers of the group, keeping everything the person wrote.
    pub fn refresh_from(&mut self, group: &TradeGroup, now_ms: i64) {
        self.exit_timestamp = group.exit_timestamp;
        self.entry_price = group.entry_price;
        self.exit_price = group.exit_price;
        self.quantity = group.quantity;
        self.gross_pnl = group.gross_pnl;
        self.net_pnl = group.net_pnl;
        self.commission = group.commission;
        self.closes = group.trades.len();
        self.outcome = TradeOutcome::of_net(group.net_pnl);
        self.updated_at = now_ms;
    }
}

/// Reads why a trade ended from the account's orders and fills, as well as they tell it: a stop
/// or take-profit order that filled at the exit means that, any other exit-side fill means the
/// person closed it, and nothing means the engine's own close or orders that are gone.
///
/// Only fills of this account and market on the side that closes the trade count, between the
/// entry and the exit (a close settled a moment after the recorded exit is still the exit). A
/// reason the person already chose is kept: this is only asked for [`ExitReason::Unknown`].
pub fn infer_exit_reason(
    review: &TradeReview,
    orders: &[PaperOrder],
    fills: &[PaperFill],
) -> ExitReason {
    if review.exit_reason != ExitReason::Unknown {
        return review.exit_reason;
    }
    let closing_side = if review.side.is_long() {
        PaperOrderSide::Sell
    } else {
        PaperOrderSide::Buy
    };
    const SETTLE_MS: i64 = 10 * 60 * 1_000;
    let near_exit = |timestamp: i64| (timestamp - review.exit_timestamp).abs() <= SETTLE_MS;
    let mut manual = false;
    for fill in fills {
        if fill.account_id != review.account_id
            || fill.instrument.key != review.instrument.key
            || fill.side != closing_side
            || fill.timestamp < review.entry_timestamp
            || fill.timestamp > review.exit_timestamp + SETTLE_MS
        {
            continue;
        }
        manual = true;
        if !near_exit(fill.timestamp) {
            continue;
        }
        let order = orders
            .iter()
            .find(|order| order.id == fill.order_id && order.account_id == review.account_id);
        match order.map(|order| order.role) {
            Some(PaperOrderRole::StopLoss) => return ExitReason::StopLoss,
            Some(PaperOrderRole::TakeProfit) => return ExitReason::TakeProfit,
            _ => {}
        }
    }
    if manual {
        ExitReason::Manual
    } else {
        ExitReason::Unknown
    }
}

/// The part-closes of one trade, in the order the engine stored them.
#[derive(Clone, Debug, PartialEq)]
pub struct TradeGroup {
    pub id: String,
    pub trades: Vec<PaperClosedTrade>,
    pub entry_price: f64,
    pub exit_price: f64,
    pub quantity: f64,
    pub gross_pnl: f64,
    pub net_pnl: f64,
    pub commission: f64,
    pub exit_timestamp: i64,
}

/// Folds the part-closes of one position into one trade each. The order of the result follows
/// the last close, newest first, so the list and the calendar read the way a person expects.
pub fn group_closed_trades(trades: &[PaperClosedTrade]) -> Vec<TradeGroup> {
    let mut groups: Vec<TradeGroup> = Vec::new();
    for trade in trades {
        let id = TradeReview::id_of(trade);
        match groups.iter_mut().find(|group| group.id == id) {
            Some(group) => group.push(trade),
            None => {
                let mut group = TradeGroup {
                    id,
                    trades: Vec::new(),
                    entry_price: 0.0,
                    exit_price: 0.0,
                    quantity: 0.0,
                    gross_pnl: 0.0,
                    net_pnl: 0.0,
                    commission: 0.0,
                    exit_timestamp: 0,
                };
                group.push(trade);
                groups.push(group);
            }
        }
    }
    for group in &mut groups {
        group.finished();
    }
    groups.sort_by(|a, b| b.exit_timestamp.cmp(&a.exit_timestamp));
    groups
}

impl TradeGroup {
    /// The market the trade was made in.
    pub fn instrument(&self) -> &PaperInstrument {
        &self.trades[0].instrument
    }

    /// The side the position was opened on.
    pub fn side(&self) -> PaperPositionSide {
        self.trades[0].side
    }

    fn push(&mut self, trade: &PaperClosedTrade) {
        self.trades.push(trade.clone());
        self.exit_timestamp = self.exit_timestamp.max(trade.exit_timestamp);
        let quantity = trade.quantity.max(0.0);
        self.entry_price += trade.entry_price * quantity;
        self.exit_price += trade.exit_price * quantity;
        self.quantity += quantity;
        self.gross_pnl += trade.gross_pnl;
        self.commission += trade.commission;
        self.net_pnl += trade.net_pnl();
    }

    /// `entry_price` and `exit_price` are running sums while the group is built: finish the
    /// quantity-weighted averages once every part-close has been added.
    fn finished(&mut self) {
        if self.quantity > 0.0 {
            self.entry_price /= self.quantity;
            self.exit_price /= self.quantity;
        } else {
            let count = self.trades.len() as f64;
            self.entry_price /= count;
            self.exit_price /= count;
        }
    }
}

fn side_key(side: PaperPositionSide) -> &'static str {
    match side {
        PaperPositionSide::Long => "long",
        PaperPositionSide::Short => "short",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use degenview_market_core::DataSource;

    fn instrument(symbol: &str) -> PaperInstrument {
        PaperInstrument::chart(symbol, symbol, DataSource::Binance)
    }

    fn close(
        symbol: &str,
        side: PaperPositionSide,
        entry_timestamp: i64,
        entry_price: f64,
        exit_timestamp: i64,
        exit_price: f64,
        quantity: f64,
        commission: f64,
    ) -> PaperClosedTrade {
        let direction = match side {
            PaperPositionSide::Long => 1.0,
            PaperPositionSide::Short => -1.0,
        };
        PaperClosedTrade {
            id: 0,
            account_id: 7,
            instrument: instrument(symbol),
            side,
            entry_timestamp,
            exit_timestamp,
            entry_price,
            exit_price,
            quantity,
            gross_pnl: (exit_price - entry_price) * quantity * direction,
            commission,
        }
    }

    #[test]
    fn part_closes_of_one_entry_fold_into_one_trade() {
        let closes = vec![
            close(
                "BTCUSDT",
                PaperPositionSide::Long,
                1_000,
                100.0,
                2_000,
                110.0,
                2.0,
                1.0,
            ),
            close(
                "BTCUSDT",
                PaperPositionSide::Long,
                1_000,
                100.0,
                3_000,
                120.0,
                2.0,
                1.0,
            ),
        ];
        let groups = group_closed_trades(&closes);
        assert_eq!(groups.len(), 1);
        let group = &groups[0];
        // 4 units: 2 out at 110, 2 out at 120.
        assert_eq!(group.quantity, 4.0);
        assert!((group.entry_price - 100.0).abs() < 1e-9);
        assert!((group.exit_price - 115.0).abs() < 1e-9);
        assert!((group.gross_pnl - 60.0).abs() < 1e-9);
        assert!((group.net_pnl - 58.0).abs() < 1e-9);
        assert!((group.commission - 2.0).abs() < 1e-9);
        assert_eq!(group.exit_timestamp, 3_000);
    }

    #[test]
    fn a_review_from_a_group_counts_the_part_closes() {
        let closes = vec![
            close(
                "SOLUSDT",
                PaperPositionSide::Short,
                1_000,
                200.0,
                2_000,
                190.0,
                1.0,
                0.5,
            ),
            close(
                "SOLUSDT",
                PaperPositionSide::Short,
                1_000,
                200.0,
                2_500,
                180.0,
                3.0,
                0.5,
            ),
        ];
        let groups = group_closed_trades(&closes);
        let review = TradeReview::from_group(&groups[0], 9_999);
        assert_eq!(review.closes, 2);
        assert_eq!(review.quantity, 4.0);
        assert_eq!(review.outcome, TradeOutcome::Win);
        assert_eq!(review.exit_timestamp, 2_500);
        assert_eq!(review.exit_reason, ExitReason::Unknown);
        assert_eq!(review.created_at, 9_999);
        assert!(review.tags.is_empty() && review.note.is_empty());
    }

    #[test]
    fn another_entry_side_or_market_is_another_trade() {
        let closes = vec![
            close(
                "BTCUSDT",
                PaperPositionSide::Long,
                1_000,
                100.0,
                2_000,
                110.0,
                1.0,
                0.0,
            ),
            // A later entry after a flat position is its own trade.
            close(
                "BTCUSDT",
                PaperPositionSide::Long,
                2_500,
                105.0,
                3_000,
                108.0,
                1.0,
                0.0,
            ),
            // The other side, and another market.
            close(
                "BTCUSDT",
                PaperPositionSide::Short,
                1_000,
                100.0,
                2_000,
                99.0,
                1.0,
                0.0,
            ),
            close(
                "ETHUSDT",
                PaperPositionSide::Long,
                1_000,
                100.0,
                2_000,
                101.0,
                1.0,
                0.0,
            ),
        ];
        let groups = group_closed_trades(&closes);
        assert_eq!(groups.len(), 4);
        // Newest close first.
        assert_eq!(groups[0].exit_timestamp, 3_000);
    }

    #[test]
    fn refreshing_a_review_keeps_what_the_person_wrote() {
        let one = vec![close(
            "BTCUSDT",
            PaperPositionSide::Long,
            1_000,
            100.0,
            2_000,
            110.0,
            1.0,
            0.0,
        )];
        let mut review = TradeReview::from_group(&group_closed_trades(&one)[0], 100);
        review.note = "Waited for the retest.".to_owned();
        review.tags = vec!["range".to_owned()];
        review.shots = vec!["journal/1/a.png".to_owned()];
        review.exit_reason = ExitReason::TakeProfit;

        let two = vec![
            one[0].clone(),
            close(
                "BTCUSDT",
                PaperPositionSide::Long,
                1_000,
                100.0,
                3_000,
                120.0,
                1.0,
                0.0,
            ),
        ];
        review.refresh_from(&group_closed_trades(&two)[0], 200);

        assert_eq!(review.closes, 2);
        assert_eq!(review.exit_timestamp, 3_000);
        assert!((review.exit_price - 115.0).abs() < 1e-9);
        assert_eq!(review.note, "Waited for the retest.");
        assert_eq!(review.tags, vec!["range".to_owned()]);
        assert_eq!(review.shots, vec!["journal/1/a.png".to_owned()]);
        assert_eq!(review.exit_reason, ExitReason::TakeProfit);
        assert_eq!(review.created_at, 100);
        assert_eq!(review.updated_at, 200);
    }

    #[test]
    fn nothing_closed_makes_no_trades() {
        assert!(group_closed_trades(&[]).is_empty());
    }

    fn bar(open_time: i64, close: f64, range: f64, volume: f64) -> Kline {
        Kline {
            open_time,
            close_time: open_time + 1_000,
            open: close,
            high: close + range,
            low: close - range,
            close,
            volume,
        }
    }

    fn series(closes: &[f64]) -> Vec<Kline> {
        closes
            .iter()
            .enumerate()
            .map(|(i, close)| bar(i as i64 * 1_000, *close, 0.5, 10.0))
            .collect()
    }

    #[test]
    fn the_context_reads_only_bars_up_to_the_entry() {
        let rising: Vec<f64> = (0..120).map(|i| 100.0 + i as f64 * 0.2).collect();
        let candles = series(&rising);
        let entry = 79_500;
        let context = EntryContext::read(&candles, entry).expect("a reading");
        assert!(context.rsi14.is_some());
        assert!(context.ema20.is_some() && context.ema50.is_some());
        assert!(context.atr14.is_some());
        assert!(context.adx14.is_some());
        assert!(context.chop14.is_some());
        assert!(context.bollinger_upper.is_some() && context.bollinger_lower.is_some());
        assert!(context.bbw_percentile.is_some());
        assert!(context.volume_ratio.is_some());
        assert!(context.range_score.is_some());
        // A later bar changes nothing: the reading is the same as on the truncated series.
        let truncated = EntryContext::read(&candles[..=79], entry).expect("a reading");
        assert_eq!(context, truncated);
    }

    #[test]
    fn a_flat_market_scores_as_a_range() {
        let flat = vec![100.0; 120];
        let mut candles = series(&flat);
        // Alternate the high and low sides so the true range and CHOP are defined.
        for (i, candle) in candles.iter_mut().enumerate() {
            if i % 2 == 0 {
                candle.high = 100.5;
                candle.low = 99.5;
            } else {
                candle.high = 100.4;
                candle.low = 99.6;
            }
        }
        let context = EntryContext::read(&candles, 119_000).expect("a reading");
        assert!(context.adx14.expect("adx") < 25.0);
        assert!(context.chop14.expect("chop") > 55.0);
        assert!(context.range_score.expect("score") >= 2);
    }

    #[test]
    fn a_strong_trend_is_not_a_range() {
        let climbing: Vec<f64> = (0..120).map(|i| 100.0 + i as f64).collect();
        let context = EntryContext::read(&series(&climbing), 119_000).expect("a reading");
        assert!(context.adx14.expect("adx") >= 25.0);
        assert!(context.chop14.expect("chop") <= 55.0);
        assert!(context.ema_slope.expect("slope") > 0.0);
        // The band-width percentile can still be low as a share of price on a steep climb.
        assert!(context.range_score.expect("score") <= 1);
    }

    #[test]
    fn no_bar_at_or_before_the_entry_reads_nothing() {
        assert!(EntryContext::read(&series(&[100.0, 101.0]), -1).is_none());
        assert!(EntryContext::read(&[], 0).is_none());
    }

    fn trade_review() -> TradeReview {
        let closes = vec![close(
            "BTCUSDT",
            PaperPositionSide::Long,
            1_000,
            100.0,
            2_000,
            110.0,
            1.0,
            0.0,
        )];
        let group = group_closed_trades(&closes).pop().expect("one group");
        TradeReview::from_group(&group, 10)
    }

    fn fill(order_id: u64, side: PaperOrderSide, timestamp: i64) -> PaperFill {
        PaperFill {
            id: order_id + 100,
            order_id,
            account_id: 7,
            instrument: instrument("BTCUSDT"),
            side,
            quantity: 1.0,
            price: 100.0,
            commission: 0.0,
            price_source: Default::default(),
            timestamp,
        }
    }

    fn order(id: u64, role: PaperOrderRole) -> PaperOrder {
        serde_json::from_value(serde_json::json!({
            "id": id,
            "account_id": 7,
            "instrument": {
                "key": "Binance:BTCUSDT",
                "symbol": "BTCUSDT",
                "display_name": "BTCUSDT",
                "source": "binance",
            },
            "side": "sell",
            "kind": "market",
            "original_quantity": 1.0,
            "role": match role {
                PaperOrderRole::Entry => "entry",
                PaperOrderRole::TakeProfit => "take_profit",
                PaperOrderRole::StopLoss => "stop_loss",
            },
        }))
        .expect("an order")
    }

    #[test]
    fn an_exit_is_read_from_the_order_that_filled_at_it() {
        let review = trade_review();
        let stop = order(7, PaperOrderRole::StopLoss);
        let at_exit = fill(7, PaperOrderSide::Sell, review.exit_timestamp);
        assert_eq!(
            infer_exit_reason(&review, &[stop], &[at_exit]),
            ExitReason::StopLoss
        );
        let target = order(8, PaperOrderRole::TakeProfit);
        let at_exit = fill(8, PaperOrderSide::Sell, review.exit_timestamp);
        assert_eq!(
            infer_exit_reason(&review, &[target], &[at_exit]),
            ExitReason::TakeProfit
        );
        let manual = fill(9, PaperOrderSide::Sell, review.exit_timestamp);
        assert_eq!(
            infer_exit_reason(&review, &[], &[manual]),
            ExitReason::Manual
        );
        assert_eq!(infer_exit_reason(&review, &[], &[]), ExitReason::Unknown);
    }

    #[test]
    fn a_chosen_reason_is_never_replaced_and_the_entry_side_does_not_count() {
        let mut review = trade_review();
        review.exit_reason = ExitReason::Manual;
        let stop = order(7, PaperOrderRole::StopLoss);
        let at_exit = fill(7, PaperOrderSide::Sell, review.exit_timestamp);
        assert_eq!(
            infer_exit_reason(&review, &[stop], &[at_exit]),
            ExitReason::Manual
        );
        review.exit_reason = ExitReason::Unknown;
        let entry_side = fill(9, PaperOrderSide::Buy, review.exit_timestamp);
        assert_eq!(
            infer_exit_reason(&review, &[], &[entry_side]),
            ExitReason::Unknown
        );
    }
}
