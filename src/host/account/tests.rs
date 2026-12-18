use super::*;
use crate::model::account::{DEMO_BALANCE, DEMO_NAME};
use crate::model::paper::{PaperAccountSettings, PaperCurrency};
use crate::store::Store;
use std::sync::{Arc, Mutex};

fn fixture() -> (SharedStore, PaperHost, AccountHost) {
    let store: SharedStore = Arc::new(Mutex::new(Store::open_in_memory().unwrap()));
    let paper = PaperHost::load(store.clone());
    let account = AccountHost::load(store.clone());
    (store, paper, account)
}

fn first_account(paper: &mut PaperHost) -> u64 {
    paper
        .create_account(
            "Paper Trading",
            PaperCurrency::Usd,
            100_000.0,
            PaperAccountSettings::default(),
        )
        .unwrap()
}

#[test]
fn making_the_demo_keeps_the_account_that_was_selected() {
    let (_store, mut paper, mut account) = fixture();
    let first = first_account(&mut paper);
    assert_eq!(paper.snapshot().selected_account_id, Some(first));

    let demo = account.ensure_demo(&mut paper).unwrap();
    assert_ne!(demo, first);
    assert_eq!(
        paper.snapshot().selected_account_id,
        Some(first),
        "the working account stays selected"
    );
    let made = paper
        .snapshot()
        .accounts
        .iter()
        .find(|candidate| candidate.id == demo)
        .unwrap();
    assert_eq!(made.name, DEMO_NAME);
    assert_eq!(made.base_currency, PaperCurrency::Usd);
    assert_eq!(made.initial_balance, DEMO_BALANCE);
}

#[test]
fn the_demo_is_made_once_and_found_again() {
    let (_store, mut paper, mut account) = fixture();
    first_account(&mut paper);
    let demo = account.ensure_demo(&mut paper).unwrap();
    assert_eq!(account.ensure_demo(&mut paper).unwrap(), demo);
    assert_eq!(
        paper
            .snapshot()
            .accounts
            .iter()
            .filter(|candidate| candidate.name == DEMO_NAME)
            .count(),
        1
    );
}

#[test]
fn a_demo_that_already_exists_is_adopted() {
    let (_store, mut paper, mut account) = fixture();
    first_account(&mut paper);
    let existing = paper
        .create_account(
            DEMO_NAME,
            PaperCurrency::Usd,
            DEMO_BALANCE,
            PaperAccountSettings::default(),
        )
        .unwrap();
    let found = account.ensure_demo(&mut paper).unwrap();
    assert_eq!(found, existing);
    assert_eq!(account.demo_account_id, Some(existing));
}

#[test]
fn a_profile_is_written_and_read_back() {
    let (store, mut paper, mut account) = fixture();
    let first = first_account(&mut paper);
    let selected = paper
        .snapshot()
        .accounts
        .iter()
        .find(|candidate| candidate.id == first)
        .unwrap()
        .clone();
    let mut profile = account.profile(&selected);
    profile.display_name = "Night desk".to_owned();
    profile.handle = "@night.desk".to_owned();
    profile.accent = Some("#17c972".to_owned());
    account.set_profile(profile).unwrap();

    let again = AccountHost::load(store);
    let saved = again.profile(&selected);
    assert_eq!(saved.display_name, "Night desk");
    assert_eq!(saved.handle_text(), "night.desk");
    assert_eq!(saved.accent_rgb(), Some([0x17, 0xc9, 0x72]));
}

#[test]
fn the_overlay_opens_and_closes() {
    let (_store, _paper, mut account) = fixture();
    assert!(!account.overlay_open());
    account.toggle_overlay();
    assert!(account.overlay_open());
    account.set_overlay_open(false);
    assert!(!account.overlay_open());
}
