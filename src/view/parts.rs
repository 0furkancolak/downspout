//! Small pieces that more than one place draws.

use gpui_kit::{
    assets::IconName,
    component::{
        ActiveTheme as _, StyledExt as _,
        button::{Button, ButtonVariants as _},
        dialog::{DialogAction, DialogFooter},
        v_flex,
    },
    *,
};

use crate::{
    engine::{Shown, State, name::Category},
    format,
    language::{t, tf},
    theme,
};

pub fn message(title: impl Into<SharedString>, detail: impl Into<SharedString>, cx: &App) -> Div {
    v_flex()
        .size_full()
        .items_center()
        .justify_center()
        .gap_2()
        .p_8()
        .child(div().font_medium().child(title.into()))
        .child(
            div()
                .max_w(px(440.))
                .text_center()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(detail.into()),
        )
}

pub fn dialog_button(id: &'static str, label: &'static str) -> DialogFooter {
    let button = Button::new(id).primary().label(t(label));
    // The action fills what is around it, and that is only as wide as the button.
    DialogFooter::new().child(div().flex_none().child(DialogAction::new().child(button)))
}

pub fn category_icon(category: Category) -> IconName {
    match category {
        Category::Video => IconName::Film,
        Category::Music => IconName::Music,
        Category::Pictures => IconName::Image,
        Category::Documents => IconName::FileText,
        Category::Programs => IconName::Package,
        Category::Archives => IconName::Archive,
        Category::Other => IconName::File,
    }
}

/// What a row says about its state, in as few words as possible.
pub fn state_text(shown: &Shown, is_outside_hours: bool) -> String {
    match shown.download.state {
        State::Queued if is_outside_hours => t("Waits for its hours").into(),
        State::Queued => t("Waiting").into(),
        State::Downloading => match shown.progress() {
            Some(progress) => percent(progress),
            None if shown.received > 0 => format::bytes(shown.received),
            None => t("Connecting").into(),
        },
        State::Checking => t("Checking").into(),
        State::Paused => match shown.progress().filter(|_| shown.received > 0) {
            Some(progress) => tf("Paused, {}", &[&percent(progress)]),
            None => t("Paused").into(),
        },
        State::Finished => t("Finished").into(),
        State::Failed => t("Failed").into(),
    }
}

/// Never 100 % while something is missing.
fn percent(progress: f32) -> String {
    tf("{} %", &[&((progress * 100.) as u32)])
}

pub fn state_color(state: State, cx: &App) -> Hsla {
    match state {
        State::Downloading | State::Checking => cx.theme().ring,
        State::Queued | State::Paused => theme::waiting(),
        State::Finished => cx.theme().muted_foreground,
        State::Failed => cx.theme().danger,
    }
}
