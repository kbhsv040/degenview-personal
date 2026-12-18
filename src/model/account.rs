//! The person's own presentation of a paper account: the name and handle the Account tab and its
//! overlay show, the pictures behind them, and the accent colour. Trading data stays in
//! `model::paper`; this is only what makes an account feel like a room rather than a table.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// The handle a new profile starts with.
pub const DEFAULT_HANDLE: &str = "kbhsv";
/// The balance a demo account starts with.
pub const DEMO_BALANCE: f64 = 10_000.0;
/// The demo account's name when the person has not renamed it.
pub const DEMO_NAME: &str = "Demo 10k";

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct AccountProfile {
    pub account_id: u64,
    /// Empty until the person names the account; the paper account's name is shown then.
    #[serde(default)]
    pub display_name: String,
    #[serde(default = "default_handle")]
    pub handle: String,
    #[serde(default)]
    pub avatar: Option<PathBuf>,
    #[serde(default)]
    pub wallpaper: Option<PathBuf>,
    /// `#RRGGBB`; `None` uses the app's green.
    #[serde(default)]
    pub accent: Option<String>,
}

impl AccountProfile {
    pub fn new(account_id: u64, display_name: impl Into<String>) -> Self {
        Self {
            account_id,
            display_name: display_name.into(),
            handle: DEFAULT_HANDLE.to_owned(),
            avatar: None,
            wallpaper: None,
            accent: None,
        }
    }

    pub fn for_account(account_id: u64, account_name: &str) -> Self {
        Self::new(account_id, account_name)
    }

    /// The name to draw: the person's name, else the paper account's own.
    pub fn name<'a>(&'a self, account_name: &'a str) -> &'a str {
        if self.display_name.is_empty() {
            account_name
        } else {
            self.display_name.as_str()
        }
    }

    /// The handle without a leading `@`, ready to show as `@handle`.
    pub fn handle_text(&self) -> String {
        self.handle.trim().trim_start_matches('@').to_owned()
    }

    /// A handle made only of letters, digits, `_`, `.` and `-`; empty becomes the default.
    pub fn normalize_handle(&mut self) {
        let cleaned: String = self
            .handle
            .trim()
            .trim_start_matches('@')
            .chars()
            .filter(|character| character.is_alphanumeric() || matches!(character, '_' | '.' | '-'))
            .collect();
        self.handle = if cleaned.is_empty() {
            DEFAULT_HANDLE.to_owned()
        } else {
            cleaned
        };
    }

    /// The accent as RGB, when it is a valid `#RRGGBB`.
    pub fn accent_rgb(&self) -> Option<[u8; 3]> {
        let value = self.accent.as_deref()?.trim();
        let value = value.strip_prefix('#').unwrap_or(value);
        if value.len() != 6 || !value.chars().all(|character| character.is_ascii_hexdigit()) {
            return None;
        }
        Some([
            u8::from_str_radix(&value[0..2], 16).ok()?,
            u8::from_str_radix(&value[2..4], 16).ok()?,
            u8::from_str_radix(&value[4..6], 16).ok()?,
        ])
    }
}

fn default_handle() -> String {
    DEFAULT_HANDLE.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_profile_starts_with_the_house_handle_and_the_accounts_name() {
        let profile = AccountProfile::for_account(7, "Paper Trading");
        assert_eq!(profile.name("Paper Trading"), "Paper Trading");
        assert_eq!(profile.handle_text(), "kbhsv");
    }

    #[test]
    fn a_handle_is_cleaned_and_an_empty_one_falls_back() {
        let mut profile = AccountProfile::new(1, "Demo");
        profile.handle = "  @kbh.sv-1  ".to_owned();
        profile.normalize_handle();
        assert_eq!(profile.handle_text(), "kbh.sv-1");

        profile.handle = " @ ".to_owned();
        profile.normalize_handle();
        assert_eq!(profile.handle_text(), "kbhsv");
    }

    #[test]
    fn an_accent_is_read_only_when_it_is_six_hex_digits() {
        let mut profile = AccountProfile::new(1, "Demo");
        profile.accent = Some("#17c972".to_owned());
        assert_eq!(profile.accent_rgb(), Some([0x17, 0xc9, 0x72]));
        profile.accent = Some("17c972".to_owned());
        assert_eq!(profile.accent_rgb(), Some([0x17, 0xc9, 0x72]));
        for bad in ["#fff", "#gggggg", "red", "#1234567"] {
            profile.accent = Some(bad.to_owned());
            assert_eq!(profile.accent_rgb(), None, "{bad}");
        }
    }
}
