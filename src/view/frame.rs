//! How the window is divided: the sidebar and the top row lie on the window colour, and the page is one sheet on top.
//! There is no bar across the window, so both rows at the top move it.

use gpui_kit::{
    assets::IconName,
    component::{
        ActiveTheme as _, Sizable as _, TitleBar,
        button::{Button, ButtonVariants as _},
        h_flex, v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};

use super::menus::ToggleSidebar;
use crate::{language::t, theme};

/// The space for the window buttons, and the row beside it.
pub const TOP_ROW: f32 = 44.;

const SIDEBAR: f32 = 220.;

/// Where the buttons that close and hide the window end.
const WINDOW_BUTTONS: f32 = 80.;

/// A Mac draws its buttons over the sidebar, except in full screen.
fn buttons_lie_on_window(window: &Window) -> bool {
    cfg!(target_os = "macos") && !window.is_fullscreen()
}

/// Windows draws its buttons at the end of the row, and so does a Linux desktop that leaves the frame to its apps.
fn buttons_lie_in_row(window: &Window) -> bool {
    cfg!(windows)
        || cfg!(target_os = "linux") && matches!(window.window_decorations(), Decorations::Client { .. })
}

pub fn frame(
    sidebar: Option<AnyElement>,
    top: AnyElement,
    page: AnyElement,
    window: &Window,
    cx: &App,
) -> Div {
    let is_hidden = sidebar.is_none();
    let before = if is_hidden && buttons_lie_on_window(window) { WINDOW_BUTTONS } else { 0. };
    let in_row = h_flex().flex_1().min_w_0().h_full().gap_2().child(toggle()).child(top);
    let row = TitleBar::new().h(px(TOP_ROW)).border_b_0().pl(px(before)).child(in_row);
    let sheet = v_flex()
        .flex_1()
        .min_h_0()
        .bg(theme::well())
        .border_1()
        .border_color(cx.theme().border)
        .overflow_hidden()
        .child(page);
    let row = div().flex_shrink_0().child(row);
    let right = v_flex()
        .flex_1()
        .min_w_0()
        .h_full()
        .pr_2()
        .pb_2()
        .when(is_hidden, |this| this.pl_2())
        // Window buttons in this row reach the corner of the window.
        .child(row.when(buttons_lie_in_row(window), |row| row.mr(px(-8.))))
        .child(sheet);
    let sidebar = sidebar.map(|sidebar| div().flex_shrink_0().w(px(SIDEBAR)).h_full().child(sidebar));
    h_flex().size_full().items_start().children(sidebar).child(right)
}

/// Keeps the top of the sidebar free for the window buttons, where there are any. It moves the window.
pub fn window_buttons_space(window: &Window) -> Div {
    match buttons_lie_on_window(window) {
        true => {
            let row = TitleBar::new().window_controls(false).h(px(TOP_ROW)).border_b_0();
            div().flex_shrink_0().child(row)
        }
        false => div().flex_shrink_0().h_2(),
    }
}

fn toggle() -> Button {
    Button::new("toggle-sidebar")
        .ghost()
        .small()
        .icon(IconName::PanelLeft)
        .tooltip_with_action(t("Show or hide the sidebar"), &ToggleSidebar, None)
        .on_click(|_, window, cx| window.dispatch_action(Box::new(ToggleSidebar), cx))
}
