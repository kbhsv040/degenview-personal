//! The Account tab's state: each paper account's profile, the demo account's identity, and
//! whether the overlay is open. Trading itself stays in `PaperHost`; this host never touches an
//! order, a position or a balance.

use crate::host::paper::{PaperHost, PaperHostError};
use crate::i18n::tr;
use crate::model::account::{AccountProfile, DEMO_BALANCE, DEMO_NAME};
use crate::model::paper::{
    PaperAccount, PaperAccountSettings, PaperClosedTrade, PaperCurrency, PaperFill, PaperOrder,
};
use crate::model::trade_review::{ExitReason, TradeReview, infer_exit_reason};
use crate::store::SharedStore;

/// Every profile as one local setting. It is not in the sync policy, so another Mac does not
/// receive this Mac's pictures and names.
pub const PROFILES_KEY: &str = "account.profiles";
/// The id of the demo account this Mac made, so the button never makes a second one.
pub const DEMO_KEY: &str = "account.demo_id";

pub struct AccountHost {
    store: SharedStore,
    profiles: Vec<AccountProfile>,
    demo_account_id: Option<u64>,
    overlay_open: bool,
    notice: Option<String>,
    notice_is_error: bool,
    load_error: Option<String>,
}

impl AccountHost {
    pub fn load(store: SharedStore) -> Self {
        let loaded = store
            .lock()
            .map_err(|error| error.to_string())
            .and_then(|store| {
                let profiles = store.setting::<Vec<AccountProfile>>(PROFILES_KEY);
                let demo_account_id = store.setting::<u64>(DEMO_KEY);
                Ok((profiles.unwrap_or_default(), demo_account_id))
            });
        match loaded {
            Ok((mut profiles, demo_account_id)) => {
                for profile in &mut profiles {
                    profile.normalize_handle();
                }
                Self {
                    store,
                    profiles,
                    demo_account_id,
                    overlay_open: false,
                    notice: None,
                    notice_is_error: false,
                    load_error: None,
                }
            }
            Err(error) => Self {
                store,
                profiles: Vec::new(),
                demo_account_id: None,
                overlay_open: false,
                notice: None,
                notice_is_error: false,
                load_error: Some(error),
            },
        }
    }

    pub fn load_error(&self) -> Option<&str> {
        self.load_error.as_deref()
    }

    pub fn profile(&self, account: &PaperAccount) -> AccountProfile {
        self.profiles
            .iter()
            .find(|profile| profile.account_id == account.id)
            .cloned()
            .unwrap_or_else(|| AccountProfile::for_account(account.id, &account.name))
    }

    /// Saves the profile even when the store cannot be written; the frame shows the memory's
    /// version, as the app does for other choices.
    pub fn set_profile(&mut self, mut profile: AccountProfile) -> Result<(), String> {
        profile.normalize_handle();
        match self
            .profiles
            .iter_mut()
            .find(|stored| stored.account_id == profile.account_id)
        {
            Some(stored) => *stored = profile,
            None => self.profiles.push(profile),
        }
        self.profiles.sort_by_key(|profile| profile.account_id);
        self.save_profiles()
    }

    fn save_profiles(&self) -> Result<(), String> {
        self.store
            .lock()
            .map_err(|error| error.to_string())?
            .set_setting(PROFILES_KEY, &self.profiles)
            .map_err(|error| error.to_string())
    }

    /// Brings the account's trade reviews up to date with the paper engine: one review per
    /// closed trade, part-closes folded together, and the person's notes kept. The store is the
    /// only place that writes them; the paper tables are never touched.
    pub fn sync_reviews(
        &mut self,
        account_id: u64,
        trades: &[PaperClosedTrade],
        orders: &[PaperOrder],
        fills: &[PaperFill],
    ) -> Result<Vec<TradeReview>, String> {
        let now = crate::clock::now_ms();
        let store = self.store.lock().map_err(|error| error.to_string())?;
        let mut reviews = store
            .sync_trade_reviews(account_id, trades, now)
            .map_err(|error| error.to_string())?;
        // A stop or a take-profit that filled says more than "unknown", and the person's own
        // choice is never replaced.
        let mut learned = Vec::new();
        for review in &mut reviews {
            if review.exit_reason == ExitReason::Unknown {
                let inferred = infer_exit_reason(review, orders, fills);
                if inferred != ExitReason::Unknown {
                    review.exit_reason = inferred;
                    learned.push(review.id.clone());
                }
            }
        }
        for review in &reviews {
            if learned.contains(&review.id) {
                store
                    .save_trade_review(review)
                    .map_err(|error| error.to_string())?;
            }
        }
        Ok(reviews)
    }

    /// Writes a review the person changed. Its derived numbers come from the paper engine and
    /// are not recomputed here.
    pub fn save_review(&self, review: &TradeReview) -> Result<(), String> {
        self.store
            .lock()
            .map_err(|error| error.to_string())?
            .save_trade_review(review)
            .map_err(|error| error.to_string())
    }

    pub fn has_demo(&self, paper: &PaperHost) -> bool {
        self.demo_account_id.is_some_and(|id| {
            paper
                .snapshot()
                .accounts
                .iter()
                .any(|account| account.id == id)
        }) || self.demo_in(paper).is_some()
    }

    fn demo_in(&self, paper: &PaperHost) -> Option<u64> {
        paper
            .snapshot()
            .accounts
            .iter()
            .find(|account| {
                account.name == DEMO_NAME
                    && account.base_currency == PaperCurrency::Usd
                    && (account.initial_balance - DEMO_BALANCE).abs() < f64::EPSILON
            })
            .map(|account| account.id)
    }

    /// Makes the 10k USD demo account once and returns its id. The account selected before the
    /// click is selected again afterwards: opening a dashboard must not take the chart's account
    /// away from under a working trade.
    pub fn ensure_demo(&mut self, paper: &mut PaperHost) -> Result<u64, String> {
        if let Some(id) = self.demo_account_id
            && paper
                .snapshot()
                .accounts
                .iter()
                .any(|account| account.id == id)
        {
            return Ok(id);
        }
        if let Some(id) = self.demo_in(paper) {
            self.remember_demo(id);
            return Ok(id);
        }

        let previous = paper.snapshot().selected_account_id;
        let id = paper
            .create_account(
                DEMO_NAME,
                PaperCurrency::Usd,
                DEMO_BALANCE,
                PaperAccountSettings::default(),
            )
            .map_err(|error| self.paper_error(error))?;
        if let Some(previous) = previous
            && previous != id
        {
            paper
                .select_account(previous)
                .map_err(|error| self.paper_error(error))?;
        }
        self.remember_demo(id);
        if !self.profiles.iter().any(|profile| profile.account_id == id) {
            let profile = AccountProfile::for_account(id, DEMO_NAME);
            self.profiles.push(profile);
            let _ = self.save_profiles();
        }
        self.notice = Some(
            tr!("Demo account created with 10,000 USD. Account 1 was left untouched.").to_owned(),
        );
        self.notice_is_error = false;
        Ok(id)
    }

    fn remember_demo(&mut self, id: u64) {
        self.demo_account_id = Some(id);
        if let Ok(store) = self.store.lock() {
            let _ = store.set_setting(DEMO_KEY, &id);
        }
    }

    fn paper_error(&self, error: PaperHostError) -> String {
        match error {
            PaperHostError::StoreUnavailable => tr!("Paper trading is unavailable.").to_owned(),
            other => other.to_string(),
        }
    }

    pub fn overlay_open(&self) -> bool {
        self.overlay_open
    }

    pub fn set_overlay_open(&mut self, open: bool) {
        self.overlay_open = open;
    }

    pub fn toggle_overlay(&mut self) {
        self.overlay_open = !self.overlay_open;
    }

    pub fn notice(&self) -> Option<(String, bool)> {
        self.notice.clone().map(|text| (text, self.notice_is_error))
    }

    pub fn set_notice(&mut self, text: impl Into<String>, is_error: bool) {
        self.notice = Some(text.into());
        self.notice_is_error = is_error;
    }

    pub fn clear_notice(&mut self) {
        self.notice = None;
    }
}

#[cfg(test)]
mod tests;
