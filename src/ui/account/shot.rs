//! Trade screenshots are the person's own: they take the picture from the chart and paste it
//! into the review sheet with Ctrl+V. The clipboard picture is written beside the database under
//! `journal/<account>/<review>/trade.png`; nothing is drawn from market data.

use crate::i18n::tr;
use crate::model::trade_review::TradeReview;
use crate::service::snapshot::export;
use std::path::{Path, PathBuf};

/// The absolute file a stored path points at, when the app has a data directory.
pub fn absolute(relative: &str) -> Option<PathBuf> {
    crate::paths::data_dir().map(|dir| dir.join(relative))
}

/// Reads a picture from the clipboard and stores it as the review's screenshot.
pub fn paste(review: &TradeReview) -> Result<String, String> {
    let bytes = crate::native_bridge::clipboard_picture()
        .ok_or_else(|| tr!("There is no picture on the clipboard.").to_owned())?;
    store(review, &bytes)
}

/// Stores `bytes` (PNG or JPEG) as the review's `trade.png`, replacing an earlier picture.
pub fn store(review: &TradeReview, bytes: &[u8]) -> Result<String, String> {
    let base = crate::paths::data_dir()
        .ok_or_else(|| tr!("The screenshots have no folder to live in.").to_owned())?;
    store_in(&base, review, bytes)
}

fn store_in(base: &Path, review: &TradeReview, bytes: &[u8]) -> Result<String, String> {
    let picture = image::load_from_memory(bytes)
        .map_err(|_| tr!("The picture could not be read.").to_owned())?;
    let mut png = Vec::new();
    picture
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .map_err(|_| tr!("The screenshot could not be written.").to_owned())?;
    let relative = path_for(review);
    let path = base.join(&relative);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|_| tr!("The screenshot folder could not be made.").to_owned())?;
    }
    export::write_atomic(&path, &png)
        .map_err(|_| tr!("The screenshot could not be written.").to_owned())?;
    Ok(relative)
}

/// Where the review's picture lives, relative to the app's data directory.
pub fn path_for(review: &TradeReview) -> String {
    format!(
        "journal/{}/{}/trade.png",
        review.account_id,
        slug(&review.id)
    )
}

fn slug(id: &str) -> String {
    let mut text: String = id
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() {
                character.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    while text.contains("--") {
        text = text.replace("--", "-");
    }
    let text = text.trim_matches('-');
    if text.is_empty() {
        "review".to_owned()
    } else {
        text.chars().take(80).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::paper::{PaperClosedTrade, PaperInstrument, PaperPositionSide};
    use degenview_market_core::DataSource;

    fn review() -> TradeReview {
        let trade = PaperClosedTrade {
            id: 1,
            account_id: 7,
            instrument: PaperInstrument::chart("BTCUSDT", "BTCUSDT", DataSource::Binance),
            side: PaperPositionSide::Long,
            entry_timestamp: 1_700_144_000_000,
            exit_timestamp: 1_700_151_200_000,
            entry_price: 100.0,
            exit_price: 101.0,
            quantity: 1.0,
            gross_pnl: 1.0,
            commission: 0.2,
        };
        let group = crate::model::trade_review::group_closed_trades(&[trade])
            .into_iter()
            .next()
            .expect("one group");
        TradeReview::from_group(&group, 1)
    }

    #[test]
    fn the_trade_sits_in_a_folder_named_after_the_review() {
        let review = review();
        assert_eq!(
            path_for(&review),
            "journal/7/7-binance-btcusdt-long-1700144000000/trade.png"
        );
        assert_eq!(slug("|||"), "review");
    }

    #[test]
    fn a_stored_picture_is_written_as_png() {
        let review = review();
        let source = image::RgbaImage::from_pixel(2, 2, image::Rgba([10, 20, 30, 255]));
        let mut png = Vec::new();
        image::DynamicImage::ImageRgba8(source)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .expect("a png");
        let base = std::env::temp_dir().join(format!("degenview-shot-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let stored = store_in(&base, &review, &png).expect("stored");
        assert_eq!(stored, path_for(&review));
        let bytes = std::fs::read(base.join(&stored)).expect("the file");
        assert!(bytes.starts_with(b"\x89PNG"));
        let _ = std::fs::remove_dir_all(&base);
    }
}
