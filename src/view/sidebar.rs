//! What narrows the list: the state of a download, or the kind of its file.

use gpui_kit::{
    assets::IconName,
    component::{
        ActiveTheme as _, Icon, Sizable as _, StyledExt as _,
        button::{Button, ButtonVariants as _},
        h_flex, v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};

use super::{
    ending::Ending, frame::window_buttons_space, menus::OpenSettings, parts::category_icon,
    settings::open_settings, workspace::Workspace,
};
use crate::{
    assets::MARK,
    engine::{Shown, State, name::Category},
    format,
    language::{t, tf},
    theme, usage,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
    All,
    Unfinished,
    Finished,
    Failed,
    Kind(Category),
}

impl Filter {
    const STATES: [Self; 4] = [Self::All, Self::Unfinished, Self::Finished, Self::Failed];

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All downloads",
            Self::Unfinished => "Unfinished",
            Self::Finished => "Finished",
            Self::Failed => "Failed",
            Self::Kind(category) => category.label(),
        }
    }

    fn icon(self) -> IconName {
        match self {
            Self::All => IconName::Download,
            Self::Unfinished => IconName::Clock,
            Self::Finished => IconName::CircleCheck,
            Self::Failed => IconName::CircleAlert,
            Self::Kind(category) => category_icon(category),
        }
    }

    pub fn takes(self, shown: &Shown) -> bool {
        match self {
            Self::All => true,
            Self::Unfinished => !matches!(shown.download.state, State::Finished | State::Failed),
            Self::Finished => shown.download.state == State::Finished,
            Self::Failed => shown.download.state == State::Failed,
            Self::Kind(category) => shown.download.category() == category,
        }
    }
}

pub fn render(workspace: &Workspace, window: &Window, cx: &mut Context<Workspace>) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let heading = |text: &'static str| div().px_2().pt_4().pb_1().text_xs().text_color(muted).child(text);
    let states: Vec<_> = Filter::STATES.iter().map(|filter| row(*filter, workspace, cx)).collect();
    // A kind without a download is only in the way.
    let kinds: Vec<_> = Category::ALL
        .into_iter()
        .map(Filter::Kind)
        .filter(|filter| workspace.count(*filter) > 0 || workspace.filter() == *filter)
        .map(|filter| row(filter, workspace, cx))
        .collect();
    let mark = h_flex()
        .h_11()
        .px_2()
        .gap_2()
        .child(svg().path(MARK).size_5().text_color(cx.theme().foreground))
        .child(div().font_medium().child("Downspout"));
    let speed: u64 = workspace.items().iter().map(|shown| shown.speed).sum();
    let is_running = workspace.items().iter().any(|shown| shown.download.state == State::Downloading);
    let begins = workspace.items().iter().filter_map(|shown| shown.download.waits_until()).min();
    let state = match (workspace.engine().problem(), is_running) {
        (Some(_), _) => t("The list has a problem").to_owned(),
        (None, true) => format::speed(speed),
        (None, false) if let Some(begins) = begins => tf("Starts at {}", &[&format::clock(begins)]),
        (None, false) if workspace.waits_for_hours() => t("Waits for its hours").to_owned(),
        (None, false) => t("Idle").to_owned(),
    };
    let dot = if is_running { cx.theme().ring } else { theme::faint() };
    let settings = Button::new("open-settings")
        .ghost()
        .small()
        .icon(IconName::Settings)
        .tooltip_with_action(t("Settings"), &OpenSettings, None)
        .on_click(|_, window, cx| open_settings(window, cx));
    // In sight until it happens, because it is a surprise for whoever forgot it.
    let ending = *cx.global::<Ending>();
    let ending = (ending != Ending::Nothing).then(|| {
        div()
            .flex_shrink_0()
            .px_2()
            .pb_1()
            .text_xs()
            .text_color(muted)
            .child(tf("Then: {}", &[&t(ending.label())]))
    });
    let foot = h_flex()
        .flex_shrink_0()
        .h_10()
        .px_2()
        .gap_2()
        .text_sm()
        .text_color(muted)
        .child(div().size_1p5().rounded_full().bg(dot))
        .child(div().flex_1().min_w_0().truncate().child(state))
        .child(settings);
    // Only while it works: then somebody may wonder why the computer is slow.
    let usage = usage::now().filter(|_| is_running).map(|usage| {
        let processor = format!("{:.0}", usage.processor_percent);
        let text = tf("Processor {} %, memory {}", &[&processor, &format::bytes(usage.memory)]);
        div().id("usage").test_support().flex_shrink_0().px_2().text_xs().text_color(muted).child(text)
    });
    v_flex()
        .size_full()
        .px_2()
        .child(window_buttons_space(window))
        .child(mark)
        .child(
            v_flex()
                .id("filters")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .children(states)
                .when(!kinds.is_empty(), |this| this.child(heading(t("Kinds"))))
                .children(kinds),
        )
        .children(ending)
        .children(usage)
        .child(foot)
        .into_any_element()
}

fn row(filter: Filter, workspace: &Workspace, cx: &mut Context<Workspace>) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let (active, hovered) = (theme.list_active, theme.list_hover);
    let count = workspace.count(filter);
    h_flex()
        .id(filter.label())
        .test_support()
        .role(Role::Button)
        .aria_label(t(filter.label()))
        .h_7()
        .px_2()
        .gap_2()
        .text_sm()
        .map(|this| match workspace.filter() == filter {
            true => this.bg(active),
            false => this.hover(move |this| this.bg(hovered)),
        })
        .child(Icon::new(filter.icon()).small().text_color(theme.muted_foreground))
        .child(div().flex_1().min_w_0().truncate().child(t(filter.label())))
        .when(count > 0, |this| {
            this.child(div().text_xs().text_color(theme::faint()).child(count.to_string()))
        })
        .on_click(cx.listener(move |workspace, _, _, cx| workspace.set_filter(filter, cx)))
}
