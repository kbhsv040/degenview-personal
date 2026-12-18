//! The Account tab and its overlay: a person's paper account with a profile, a calendar of the
//! trades that closed each day, the trades and journal themselves, and the Axiom-like card that
//! the tab strip's avatar opens.

#[cfg(test)]
mod gallery_tests;

mod art;
mod calendar;
mod journal;
mod overlay;
mod overview;
mod profile;
mod review;
mod shot;
mod tab;
mod trades;

pub use overlay::show as show_overlay;
pub use tab::AccountTab;
