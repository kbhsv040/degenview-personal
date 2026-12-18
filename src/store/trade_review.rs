//! Trade-review storage. Local to this Mac: no sync record is written for it, so the notes and
//! tags never leave the machine. The paper engine does not write these rows; the host derives
//! them from closed trades and keeps what the person wrote.

use crate::model::paper::PaperClosedTrade;
use crate::model::trade_review::{TradeReview, group_closed_trades};
use crate::store::{Store, undecodable};
use rusqlite::params;
use serde::Serialize;

impl Store {
    /// Every review, newest close first. Used by the review tools of the next phase.
    #[allow(dead_code)]
    pub fn trade_reviews(&self) -> rusqlite::Result<Vec<TradeReview>> {
        self.payloads_strict("SELECT payload FROM trade_review ORDER BY exit_timestamp DESC")
    }

    /// The reviews of one account, newest close first.
    pub fn trade_reviews_for(&self, account_id: u64) -> rusqlite::Result<Vec<TradeReview>> {
        let mut statement = self.connection.prepare(
            "SELECT payload FROM trade_review WHERE account_id = ?1 ORDER BY exit_timestamp DESC",
        )?;
        let payloads: Vec<String> = statement
            .query_map(params![account_id.to_string()], |row| {
                row.get::<_, String>(0)
            })?
            .collect::<Result<Vec<_>, _>>()?;
        payloads
            .into_iter()
            .map(|payload| serde_json::from_str(&payload).map_err(undecodable))
            .collect()
    }

    /// Writes a review as it stands. What the person wrote is kept; the derived numbers must
    /// already be up to date (see [`TradeReview::refresh_from`]).
    pub fn save_trade_review(&self, review: &TradeReview) -> rusqlite::Result<()> {
        self.connection.execute(
            "INSERT INTO trade_review (id, account_id, entry_timestamp, exit_timestamp, payload)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(id) DO UPDATE SET
                account_id = excluded.account_id,
                entry_timestamp = excluded.entry_timestamp,
                exit_timestamp = excluded.exit_timestamp,
                payload = excluded.payload",
            params![
                review.id,
                review.account_id.to_string(),
                review.entry_timestamp,
                review.exit_timestamp,
                json(review)?,
            ],
        )?;
        Ok(())
    }

    /// Removes one review. The trade itself is the paper engine's and is not touched.
    #[allow(dead_code)]
    pub fn delete_trade_review(&self, id: &str) -> rusqlite::Result<()> {
        self.connection
            .execute("DELETE FROM trade_review WHERE id = ?1", params![id])?;
        Ok(())
    }

    /// Makes the account's reviews agree with its closed trades: one review per
    /// (account, instrument, side, entry time), the part-closes folded together. A review that
    /// already exists keeps its note, tags, pictures, exit reason and created time; its numbers
    /// and `updated_at` are refreshed. A review whose trade the engine no longer lists is left
    /// alone: a person's notes are not dropped by a reconciliation.
    pub fn sync_trade_reviews(
        &self,
        account_id: u64,
        trades: &[PaperClosedTrade],
        now_ms: i64,
    ) -> rusqlite::Result<Vec<TradeReview>> {
        let owned: Vec<PaperClosedTrade> = trades
            .iter()
            .filter(|trade| trade.account_id == account_id)
            .cloned()
            .collect();
        let groups = group_closed_trades(&owned);
        let existing = self.trade_reviews_for(account_id)?;
        self.in_transaction(|| -> rusqlite::Result<()> {
            for group in &groups {
                match existing.iter().find(|review| review.id == group.id) {
                    Some(review) => {
                        let mut refreshed = review.clone();
                        refreshed.refresh_from(group, now_ms);
                        self.save_trade_review(&refreshed)?;
                    }
                    None => {
                        self.save_trade_review(&TradeReview::from_group(group, now_ms))?;
                    }
                }
            }
            Ok(())
        })?;
        self.trade_reviews_for(account_id)
    }
}

fn json<T: Serialize>(value: &T) -> rusqlite::Result<String> {
    serde_json::to_string(value)
        .map_err(|error| rusqlite::Error::ToSqlConversionFailure(Box::new(error)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::paper::{PaperInstrument, PaperPositionSide};
    use degenview_market_core::DataSource;

    fn close(entry_timestamp: i64, exit_timestamp: i64, exit_price: f64) -> PaperClosedTrade {
        PaperClosedTrade {
            id: 0,
            account_id: 1,
            instrument: PaperInstrument::chart("BTCUSDT", "Bitcoin", DataSource::Binance),
            side: PaperPositionSide::Long,
            entry_timestamp,
            exit_timestamp,
            entry_price: 100.0,
            exit_price,
            quantity: 1.0,
            gross_pnl: exit_price - 100.0,
            commission: 0.1,
        }
    }

    #[test]
    fn reviews_round_trip_and_are_ordered_by_close() {
        let store = Store::open_in_memory().expect("open");
        let trades = vec![close(1_000, 2_000, 110.0), close(500, 3_500, 90.0)];
        let reviews = store.sync_trade_reviews(1, &trades, 50).expect("sync");
        assert_eq!(reviews.len(), 2);
        assert_eq!(reviews[0].exit_timestamp, 3_500);
        assert_eq!(reviews[1].exit_timestamp, 2_000);

        let loaded = store.trade_reviews().expect("load");
        assert_eq!(loaded, reviews);
    }

    #[test]
    fn syncing_again_adds_a_part_close_and_keeps_the_notes() {
        let store = Store::open_in_memory().expect("open");
        let first = vec![close(1_000, 2_000, 110.0)];
        let mut review = store.sync_trade_reviews(1, &first, 50).expect("sync")[0].clone();
        review.note = "Entry from the range low.".to_owned();
        review.tags = vec!["range".to_owned()];
        review.shots = vec!["journal/1/entry.png".to_owned()];
        store.save_trade_review(&review).expect("save");

        let second = vec![close(1_000, 2_000, 110.0), close(1_000, 4_000, 120.0)];
        let reviews = store.sync_trade_reviews(1, &second, 60).expect("sync");
        assert_eq!(reviews.len(), 1);
        let review = &reviews[0];
        assert_eq!(review.closes, 2);
        assert_eq!(review.exit_timestamp, 4_000);
        assert!((review.exit_price - 115.0).abs() < 1e-9);
        assert_eq!(review.note, "Entry from the range low.");
        assert_eq!(review.tags, vec!["range".to_owned()]);
        assert_eq!(review.shots, vec!["journal/1/entry.png".to_owned()]);
    }

    #[test]
    fn a_trade_the_engine_forgot_keeps_its_review() {
        let store = Store::open_in_memory().expect("open");
        store
            .sync_trade_reviews(1, &[close(1_000, 2_000, 110.0)], 50)
            .expect("sync");
        let reviews = store.sync_trade_reviews(1, &[], 60).expect("sync");
        assert_eq!(reviews.len(), 1);
    }

    #[test]
    fn another_account_is_not_in_this_account_s_reviews() {
        let store = Store::open_in_memory().expect("open");
        let mut other = close(1_000, 2_000, 110.0);
        other.account_id = 2;
        store
            .sync_trade_reviews(1, &[close(1_000, 2_000, 110.0), other], 50)
            .expect("sync");
        let reviews = store.sync_trade_reviews(1, &[], 60).expect("sync");
        assert_eq!(reviews.len(), 1);
        assert_eq!(reviews[0].account_id, 1);
    }
}
