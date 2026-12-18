//! The account's own room: a live preview of the card the overlay shows, then the name, handle,
//! accent and pictures that fill it. Pictures are chosen through the platform's file panel on a
//! worker; the fields save when they are left, as Settings pages do.

use super::art;
use crate::host::account::AccountHost;
use crate::i18n::tr;
use crate::model::account::AccountProfile;
use crate::model::paper::PaperAccount;
use crate::service::work_queue::{self, Pending};
use crate::ui::icons::Icon;
use crate::ui::kit;
use crate::ui::theme;
use eframe::egui::{self, Align, Color32, Rect, Sense, Ui, Vec2, pos2, vec2};
use std::path::{Path, PathBuf};

type Picture = Result<Option<PathBuf>, String>;

/// From this width the preview sits beside the fields instead of above them.
const TWO_COLUMNS_AT: f32 = 940.0;
const PREVIEW_RATIO: f32 = 16.0 / 9.0;

/// The accents offered beside the colour field: green, blue, violet, amber and red.
const ACCENTS: [&str; 5] = ["#17C972", "#3B82F6", "#A855F7", "#F59E0B", "#EF4444"];

#[derive(Default)]
pub struct ProfileState {
    loaded_account: Option<u64>,
    draft: Option<AccountProfile>,
    avatar_job: Option<Pending<Picture>>,
    wallpaper_job: Option<Pending<Picture>>,
    status: Option<(String, bool)>,
}

pub fn show(
    ui: &mut Ui,
    state: &mut ProfileState,
    current: &AccountProfile,
    host: &mut AccountHost,
    account: &PaperAccount,
) {
    if state.loaded_account != Some(account.id) || state.draft.is_none() {
        state.loaded_account = Some(account.id);
        state.draft = Some(current.clone());
        state.status = None;
    }
    poll_picture(ui, state, host, account, PictureKind::Avatar);
    poll_picture(ui, state, host, account, PictureKind::Wallpaper);

    if state.draft.is_none() {
        return;
    }
    let mut save = false;
    let wide = ui.available_width() >= TWO_COLUMNS_AT;
    if wide {
        let available = ui.available_width();
        let gap = 16.0;
        let preview_width = (available * 0.44).clamp(340.0, 560.0);
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(
                vec2(preview_width, ui.available_height()),
                egui::Layout::top_down(Align::Min),
                |ui| preview_card(ui, state, account),
            );
            ui.add_space(gap);
            ui.allocate_ui_with_layout(
                vec2(available - preview_width - gap, ui.available_height()),
                egui::Layout::top_down(Align::Min),
                |ui| identity_card(ui, state, account, &mut save),
            );
        });
    } else {
        preview_card(ui, state, account);
        ui.add_space(12.0);
        identity_card(ui, state, account, &mut save);
    }

    ui.add_space(12.0);
    pictures_card(ui, state);

    if save {
        save_profile(state, host);
    }
    if let Some((message, is_error)) = &state.status {
        ui.add_space(10.0);
        ui.label(kit::text(
            message,
            kit::size::CAPTION + 0.5,
            kit::REGULAR,
            if *is_error {
                theme::DOWN
            } else {
                theme::text_secondary()
            },
        ));
    }
}

/// The card as the overlay draws it, with the draft's name, handle, accent and pictures.
fn preview_card(ui: &mut Ui, state: &ProfileState, account: &PaperAccount) {
    let Some(draft) = state.draft.as_ref() else {
        return;
    };
    let name = draft.name(&account.name).to_owned();
    let handle = draft.handle_text();
    ui.label(kit::text(
        tr!("Preview"),
        kit::size::HEADLINE,
        kit::BOLD,
        theme::text_primary(),
    ));
    ui.label(kit::text(
        tr!("This is how the overlay opens."),
        kit::size::CAPTION + 0.5,
        kit::REGULAR,
        theme::text_secondary(),
    ));
    ui.add_space(8.0);

    let width = ui.available_width().min(520.0);
    let (rect, _) = ui.allocate_exact_size(vec2(width, width / PREVIEW_RATIO), Sense::hover());
    let clip = ui.clip_rect();
    ui.set_clip_rect(clip.intersect(rect));
    art::wallpaper(ui, rect, draft);
    let painter = ui.painter().clone();
    painter.rect_filled(rect, 14.0, Color32::from_black_alpha(96));
    painter.rect_stroke(
        rect,
        14.0,
        egui::Stroke::new(1.0, Color32::from_white_alpha(26)),
        egui::StrokeKind::Inside,
    );

    let h = rect.height();
    let w = rect.width();
    let at = |x: f32, y: f32| rect.min + vec2(w * x, h * y);
    let brand = kit::galley(
        ui,
        "DEGENVIEW",
        h * 0.09,
        kit::REGULAR,
        Color32::from_white_alpha(235),
        w * 0.5,
    );
    painter.galley(
        pos2(
            rect.right() - w * 0.06 - brand.size().x,
            rect.top() + h * 0.08,
        ),
        brand,
        Color32::from_white_alpha(235),
    );
    let title = kit::galley(ui, &name, h * 0.105, kit::REGULAR, Color32::WHITE, w * 0.8);
    painter.galley(at(0.07, 0.40), title, Color32::WHITE);
    let handle_galley = kit::galley(
        ui,
        &format!("@{handle}"),
        h * 0.075,
        kit::MEDIUM,
        Color32::from_white_alpha(225),
        w * 0.8,
    );

    let avatar = Rect::from_min_size(at(0.07, 0.72), Vec2::splat(h * 0.14));
    art::avatar(ui, avatar, draft, &handle);
    ui.set_clip_rect(clip);
    painter.galley(
        pos2(
            avatar.right() + w * 0.03,
            avatar.center().y - handle_galley.size().y / 2.0,
        ),
        handle_galley,
        Color32::from_white_alpha(235),
    );
}

fn identity_card(ui: &mut Ui, state: &mut ProfileState, account: &PaperAccount, save: &mut bool) {
    let id = account.id;
    let Some(draft) = state.draft.as_mut() else {
        return;
    };
    kit::card_frame(false).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(kit::text(
            tr!("Identity"),
            kit::size::HEADLINE,
            kit::BOLD,
            theme::text_primary(),
        ));
        ui.add_space(12.0);

        let name = kit::field(
            ui,
            ("account-profile-name", id),
            tr!("Profile name"),
            Some(tr!("The paper account's name when this is empty.")),
            account.name.as_str(),
            &mut draft.display_name,
            false,
        );
        *save |= name.lost_focus();
        ui.add_space(12.0);

        let handle = kit::field(
            ui,
            ("account-profile-handle", id),
            tr!("Profile handle"),
            Some(tr!("Letters, digits, dots, dashes and underscores.")),
            "kbhsv",
            &mut draft.handle,
            false,
        );
        *save |= handle.lost_focus();
        ui.add_space(16.0);

        ui.label(kit::text(
            tr!("Profile accent colour"),
            kit::size::CAPTION + 0.5,
            kit::MEDIUM,
            theme::text_secondary(),
        ));
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let current = draft.accent_rgb();
            for hex in ACCENTS {
                let selected = current == hex_rgb(hex);
                if swatch(ui, hex, selected).clicked() {
                    draft.accent = Some(hex.to_owned());
                    *save = true;
                }
            }
        });
        ui.add_space(10.0);
        let accent = kit::field(
            ui,
            ("account-profile-accent", id),
            tr!("Custom accent"),
            Some(tr!("#17C972 or leave it empty for the app's green.")),
            "#17C972",
            &mut draft.accent.get_or_insert_with(String::new),
            false,
        );
        *save |= accent.lost_focus();
        if draft.accent.as_deref().is_some_and(str::is_empty) {
            draft.accent = None;
        }
    });
}

fn pictures_card(ui: &mut Ui, state: &mut ProfileState) {
    kit::card_frame(false).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(kit::text(
            tr!("Pictures"),
            kit::size::HEADLINE,
            kit::BOLD,
            theme::text_primary(),
        ));
        ui.label(kit::text(
            tr!("Shown in the tab strip, the overview and the overlay."),
            kit::size::CAPTION + 0.5,
            kit::REGULAR,
            theme::text_secondary(),
        ));
        ui.add_space(12.0);
        let avatar = state.draft.as_ref().and_then(|draft| draft.avatar.clone());
        picture_row(
            ui,
            state,
            PictureKind::Avatar,
            avatar.as_deref(),
            tr!("Avatar"),
            tr!("Shown in the tab strip and at the top of the overview."),
        );
        ui.add_space(10.0);
        let wallpaper = state
            .draft
            .as_ref()
            .and_then(|draft| draft.wallpaper.clone());
        picture_row(
            ui,
            state,
            PictureKind::Wallpaper,
            wallpaper.as_deref(),
            tr!("Background picture"),
            tr!("The picture behind the account's name and equity."),
        );
    });
}

/// `#RRGGBB` as bytes, for the swatches.
fn hex_rgb(hex: &str) -> Option<[u8; 3]> {
    let value = hex.trim().strip_prefix('#').unwrap_or(hex.trim());
    if value.len() != 6 || !value.chars().all(|character| character.is_ascii_hexdigit()) {
        return None;
    }
    Some([
        u8::from_str_radix(&value[0..2], 16).ok()?,
        u8::from_str_radix(&value[2..4], 16).ok()?,
        u8::from_str_radix(&value[4..6], 16).ok()?,
    ])
}

fn swatch(ui: &mut Ui, hex: &str, selected: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::click());
    let color = hex_rgb(hex)
        .map(|[red, green, blue]| Color32::from_rgb(red, green, blue))
        .unwrap_or(theme::UP);
    ui.painter().circle_filled(rect.center(), 9.0, color);
    if selected {
        ui.painter().circle_stroke(
            rect.center(),
            11.5,
            egui::Stroke::new(2.0, theme::text_primary()),
        );
    } else if response.hovered() {
        ui.painter().circle_stroke(
            rect.center(),
            11.5,
            egui::Stroke::new(1.0, theme::text_secondary()),
        );
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn save_profile(state: &mut ProfileState, host: &mut AccountHost) {
    let Some(draft) = state.draft.as_mut() else {
        return;
    };
    if draft
        .accent
        .as_deref()
        .is_some_and(|accent| !accent.is_empty() && draft.accent_rgb().is_none())
    {
        state.status = Some((
            tr!("The accent must be a colour like #17C972.").to_owned(),
            true,
        ));
        return;
    }
    draft.normalize_handle();
    match host.set_profile(draft.clone()) {
        Ok(()) => state.status = Some((tr!("Profile saved.").to_owned(), false)),
        Err(error) => state.status = Some((error, true)),
    }
}

#[derive(Clone, Copy)]
enum PictureKind {
    Avatar,
    Wallpaper,
}

fn picture_row(
    ui: &mut Ui,
    state: &mut ProfileState,
    kind: PictureKind,
    path: Option<&Path>,
    title: &str,
    detail: &str,
) {
    let busy = match kind {
        PictureKind::Avatar => state.avatar_job.is_some(),
        PictureKind::Wallpaper => state.wallpaper_job.is_some(),
    };
    ui.horizontal(|ui| {
        let size = match kind {
            PictureKind::Avatar => vec2(56.0, 56.0),
            PictureKind::Wallpaper => vec2(96.0, 56.0),
        };
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        art::preview(
            ui,
            rect,
            path,
            if matches!(kind, PictureKind::Avatar) {
                28.0
            } else {
                8.0
            },
        );
        ui.add_space(10.0);
        ui.vertical(|ui| {
            ui.label(kit::text(
                title,
                kit::size::BODY,
                kit::MEDIUM,
                theme::text_primary(),
            ));
            ui.label(kit::text(
                path.and_then(Path::file_name).map_or_else(
                    || tr!("No picture selected.").to_owned(),
                    |name| name.to_string_lossy().into_owned(),
                ),
                kit::size::CAPTION + 0.5,
                kit::REGULAR,
                theme::text_secondary(),
            ));
            ui.label(kit::text(
                detail,
                kit::size::CAPTION,
                kit::REGULAR,
                theme::text_secondary(),
            ));
        });
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            if path.is_some()
                && kit::push_button(ui, Some(Icon::Trash), tr!("Remove"), !busy).clicked()
            {
                match kind {
                    PictureKind::Avatar => {
                        if let Some(draft) = state.draft.as_mut() {
                            draft.avatar = None;
                        }
                    }
                    PictureKind::Wallpaper => {
                        if let Some(draft) = state.draft.as_mut() {
                            draft.wallpaper = None;
                        }
                    }
                }
                state.status = None;
            }
            if kit::push_button(
                ui,
                Some(Icon::Folder),
                if busy {
                    tr!("Choosing Picture…")
                } else {
                    tr!("Choose Picture…")
                },
                !busy,
            )
            .clicked()
            {
                let ctx = ui.ctx().clone();
                let job = work_queue::SNAPSHOTS.start(Some((&ctx).into()), || {
                    crate::service::system::file_dialog::choose_image(tr!(
                        "Choose a picture for the account"
                    ))
                });
                match kind {
                    PictureKind::Avatar => state.avatar_job = Some(job),
                    PictureKind::Wallpaper => state.wallpaper_job = Some(job),
                }
            }
        });
    });
}

fn poll_picture(
    ui: &mut Ui,
    state: &mut ProfileState,
    host: &mut AccountHost,
    account: &PaperAccount,
    kind: PictureKind,
) {
    let job = match kind {
        PictureKind::Avatar => state.avatar_job.as_mut(),
        PictureKind::Wallpaper => state.wallpaper_job.as_mut(),
    };
    let Some(job) = job else {
        return;
    };
    let answer = job.poll_or(|| Err(tr!("The picture panel ended without an answer.").to_owned()));
    if let Some(answer) = answer {
        match kind {
            PictureKind::Avatar => state.avatar_job = None,
            PictureKind::Wallpaper => state.wallpaper_job = None,
        }
        match answer {
            Ok(Some(path)) => {
                let (path, error) = match keep_picture(account.id, kind, &path) {
                    Ok(kept) => (kept, None),
                    Err(error) => (path, Some(error)),
                };
                if let Some(draft) = state.draft.as_mut() {
                    match kind {
                        PictureKind::Avatar => draft.avatar = Some(path),
                        PictureKind::Wallpaper => draft.wallpaper = Some(path),
                    }
                    save_profile(state, host);
                    if let Some(error) = error {
                        state.status = Some((error, true));
                    }
                    ui.ctx().request_repaint();
                }
            }
            Ok(None) => {}
            Err(error) => state.status = Some((error, true)),
        }
    }
}

/// Copies a chosen picture into the app's data folder, so the settings point at a file the app
/// owns: the file panel on Linux hands out a document-portal path that stops working when the
/// session (or the app) ends, and the picture would be gone after a restart.
fn keep_picture(account_id: u64, kind: PictureKind, source: &Path) -> Result<PathBuf, String> {
    let dir = crate::paths::data_dir()
        .ok_or_else(|| tr!("The application data folder could not be found.").to_owned())?
        .join("account")
        .join(account_id.to_string());
    std::fs::create_dir_all(&dir).map_err(|error| {
        tr!(
            "Could not create {path}: {error}",
            path = dir.display(),
            error = error
        )
    })?;
    let extension = match source
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("jpg") => "jpg",
        Some("jpeg") => "jpeg",
        _ => "png",
    };
    let name = match kind {
        PictureKind::Avatar => "avatar",
        PictureKind::Wallpaper => "wallpaper",
    };
    let target = dir.join(format!("{name}.{extension}"));
    if source == target {
        return Ok(target);
    }
    let temporary = dir.join(format!(".{name}.{extension}.tmp"));
    std::fs::copy(source, &temporary).map_err(|error| {
        tr!(
            "Could not save the picture {path}: {error}",
            path = source.display(),
            error = error
        )
    })?;
    std::fs::rename(&temporary, &target).map_err(|error| {
        tr!(
            "Could not save the picture {path}: {error}",
            path = target.display(),
            error = error
        )
    })?;
    Ok(target)
}
