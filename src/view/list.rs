//! The rows of the list. Only those on screen are drawn, so thousands of downloads are fine.

use std::ops::Range;

use gpui_kit::{
    assets::IconName,
    component::{
        ActiveTheme as _, Icon, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        menu::{ContextMenuExt as _, PopupMenu, PopupMenuItem},
        scroll::ScrollableElement as _,
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};

use super::{
    menus::{
        AddDownload, ConnectBrowser, CopyAddress, LIST_CONTEXT, OpenFile, PasteAddress, PauseOrResume,
        RemoveSelected, SelectEverything, SelectNext, SelectPrevious, ShowInFolder,
    },
    parts::{category_icon, message, state_color, state_text},
    sidebar::Filter,
    workspace::Workspace,
};
use crate::{
    engine::{Shown, State},
    format,
    language::{say, t, tf},
    theme,
};

const ROW: f32 = 44.;

/// The widths of everything beside the name, which takes the rest.
const STATE: f32 = 150.;
const SIZE: f32 = 90.;
const SPEED: f32 = 90.;
const LEFT: f32 = 90.;
const ADDED: f32 = 90.;
const BUTTON: f32 = 32.;

/// Below this width of the window the least important columns go.
const NARROW: f32 = 1000.;

pub fn render(workspace: &Workspace, window: &Window, cx: &mut Context<Workspace>) -> AnyElement {
    let is_wide = window.viewport_size().width >= px(NARROW);
    if workspace.shown().is_empty() {
        return div().flex_1().min_h_0().child(render_nothing(workspace, cx)).into_any_element();
    }
    let muted = cx.theme().muted_foreground;
    let title = |text: &'static str, width: f32| div().flex_shrink_0().w(px(width)).child(t(text));
    let head = h_flex()
        .flex_shrink_0()
        .h_8()
        .px_3()
        .gap_3()
        .border_b_1()
        .border_color(cx.theme().border)
        .text_xs()
        .text_color(muted)
        .child(div().flex_1().min_w_0().pl_7().child(t("Name")))
        .child(title("Progress", STATE))
        .child(title("Size", SIZE).text_right())
        .child(title("Speed", SPEED).text_right())
        .child(title("Time left", LEFT).text_right())
        .when(is_wide, |this| this.child(title("Added", ADDED).text_right()))
        .child(div().w(px(BUTTON)));
    let rows = uniform_list(
        "downloads",
        workspace.shown().len(),
        cx.processor(move |workspace, range, _, cx| render_rows(workspace, range, is_wide, cx)),
    )
    .track_scroll(workspace.scroll())
    .size_full();
    let menu = cx.weak_entity();
    let rows = div()
        .id("download-list")
        .key_context(LIST_CONTEXT)
        .track_focus(workspace.list_focus())
        .flex_1()
        .min_h_0()
        .relative()
        .on_action(cx.listener(|workspace, _: &PauseOrResume, _, cx| workspace.pause_or_resume(cx)))
        .on_action(cx.listener(|workspace, _: &OpenFile, window, cx| workspace.open_file(window, cx)))
        .on_action(cx.listener(|workspace, _: &ShowInFolder, _, cx| workspace.show_in_folder(cx)))
        .on_action(cx.listener(|workspace, _: &CopyAddress, _, cx| workspace.copy_address(cx)))
        .on_action(
            cx.listener(|workspace, _: &RemoveSelected, window, cx| workspace.ask_to_remove(window, cx)),
        )
        .on_action(cx.listener(|workspace, _: &SelectEverything, _, cx| workspace.select_everything(cx)))
        .on_action(cx.listener(|workspace, _: &SelectNext, _, cx| workspace.select_step(1, cx)))
        .on_action(cx.listener(|workspace, _: &SelectPrevious, _, cx| workspace.select_step(-1, cx)))
        .on_action(cx.listener(|workspace, _: &PasteAddress, window, cx| workspace.open_form(window, cx)))
        .child(rows)
        .vertical_scrollbar(workspace.scroll())
        .context_menu(move |menu_content, window, cx| match menu.upgrade() {
            Some(workspace) => fill_menu(menu_content, &workspace, window, cx),
            None => menu_content,
        });
    v_flex().flex_1().min_h_0().child(head).child(rows).into_any_element()
}

fn render_nothing(workspace: &Workspace, cx: &App) -> AnyElement {
    if workspace.is_searching() {
        return message(t("Nothing found"), t("No name or address has this text."), cx).into_any_element();
    }
    match workspace.filter() {
        Filter::All => message(
            t("No downloads yet"),
            t("Paste an address, or connect your browser so that its downloads come here."),
            cx,
        )
        .child(
            h_flex()
                .mt_2()
                .gap_2()
                .child(
                    Button::new("add-first")
                        .primary()
                        .label(t("Add download"))
                        .on_click(|_, window, cx| window.dispatch_action(Box::new(AddDownload), cx)),
                )
                .child(
                    Button::new("connect-first")
                        .outline()
                        .label(t("Connect the browser"))
                        .on_click(|_, window, cx| window.dispatch_action(Box::new(ConnectBrowser), cx)),
                ),
        )
        .into_any_element(),
        filter => message(t("Nothing here"), tf("No download is in “{}”.", &[&t(filter.label())]), cx)
            .into_any_element(),
    }
}

fn render_rows(
    workspace: &mut Workspace,
    range: Range<usize>,
    is_wide: bool,
    cx: &mut Context<Workspace>,
) -> Vec<AnyElement> {
    let rows = range.filter_map(|row| {
        let shown = workspace.shown().get(row)?.clone();
        Some(render_row(workspace, row, &shown, is_wide, cx).into_any_element())
    });
    rows.collect()
}

fn render_row(
    workspace: &Workspace,
    row: usize,
    shown: &Shown,
    is_wide: bool,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let download = &shown.download;
    let (id, state, muted) = (download.id, download.state, theme.muted_foreground);
    let (selected, hovered) = (theme.list_active, theme.list_hover);
    let is_selected = workspace.is_selected(id);
    let is_running = state == State::Downloading;
    let cell = |text: String, width: f32| {
        div().flex_shrink_0().w(px(width)).text_right().text_sm().text_color(muted).child(text)
    };
    let size = match (download.size, shown.received) {
        (Some(size), _) => format::bytes(size),
        (None, 1..) => format::bytes(shown.received),
        (None, 0) => String::new(),
    };
    let speed = if is_running { format::speed(shown.speed) } else { String::new() };
    let left = shown.seconds_left().filter(|_| is_running).map(format::duration).unwrap_or_default();
    let color = state_color(state, cx);
    let text = state_text(shown, workspace.waits_for_hours());
    let line = shown.progress().filter(|_| state != State::Finished).map(|progress| {
        div().w_full().h(px(3.)).bg(theme.border).child(div().h_full().w(relative(progress)).bg(color))
    });
    let progress = v_flex()
        .flex_shrink_0()
        .w(px(STATE))
        .gap_1()
        .child(div().text_xs().text_color(if is_running { theme.foreground } else { color }).child(text))
        .children(line);
    let from = download.url.split('/').nth(2).unwrap_or_default().to_owned();
    // The reason stands in the row, because a failed download needs a decision.
    let (below, below_color) = match &download.error {
        Some(error) => (say(error), theme.danger),
        None => (from, theme::faint()),
    };
    let name = v_flex()
        .flex_1()
        .min_w_0()
        .child(div().text_sm().truncate().child(download.name.clone()))
        .child(div().text_xs().truncate().text_color(below_color).child(below));
    h_flex()
        .id(("download", id))
        .test_support()
        .role(Role::ListItem)
        .aria_label(download.name.clone())
        .aria_selected(is_selected)
        .h(px(ROW))
        .w_full()
        .px_3()
        .gap_3()
        .border_b_1()
        .border_color(theme.table_row_border)
        .map(|this| if is_selected { this.bg(selected) } else { this.hover(move |this| this.bg(hovered)) })
        .child(Icon::new(category_icon(download.category())).small().text_color(muted))
        .child(name)
        .child(progress)
        .child(cell(size, SIZE))
        .child(cell(speed, SPEED))
        .child(cell(left, LEFT))
        .when(is_wide, |this| this.child(cell(format::moment(download.added), ADDED)))
        .child(div().flex_shrink_0().w(px(BUTTON)).child(row_button(
            id,
            state,
            download.waits_until().is_some(),
            cx,
        )))
        // The menu is about the row under the pointer.
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |workspace, _, window, cx| {
                if !workspace.is_selected(id) {
                    workspace.click_row(row, Modifiers::default(), window, cx);
                }
            }),
        )
        .on_click(cx.listener(move |workspace, event: &ClickEvent, window, cx| {
            workspace.click_row(row, event.modifiers(), window, cx);
            if event.click_count() == 2 {
                workspace.open_file(window, cx);
            }
        }))
}

/// The one thing that is most often wanted next.
fn row_button(id: u64, state: State, waits_for_time: bool, cx: &mut Context<Workspace>) -> Button {
    let (icon, label) = match state {
        State::Queued if waits_for_time => (IconName::Play, "Start now"),
        State::Queued | State::Downloading | State::Checking => (IconName::Pause, "Pause"),
        State::Paused => (IconName::Play, "Resume"),
        State::Failed => (IconName::RotateCw, "Try again"),
        State::Finished => (IconName::FolderOpen, "Show in folder"),
    };
    Button::new(("next-step", id))
        .ghost()
        .small()
        .icon(icon)
        .tooltip(t(label))
        .accessibility_label(t(label))
        .on_click(cx.listener(move |workspace, _, _, cx| {
            cx.stop_propagation();
            workspace.next_step(id, cx);
        }))
}

fn fill_menu(
    menu: PopupMenu,
    workspace: &Entity<Workspace>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let selected = workspace.read(cx).selected_items();
    let Some(first) = selected.first() else { return menu };
    type Act = fn(&mut Workspace, &mut Window, &mut Context<Workspace>);
    let item = |label: &'static str, act: Act| {
        let workspace = workspace.downgrade();
        PopupMenuItem::new(t(label)).on_click(move |_, window, cx| {
            _ = workspace.update(cx, |workspace, cx| act(workspace, window, cx));
        })
    };
    let has = |states: &[State]| selected.iter().any(|shown| states.contains(&shown.download.state));
    let is_one = selected.len() == 1;
    let can_pause = has(&[State::Queued, State::Downloading]);
    let menu = match first.download.state {
        State::Finished if is_one => {
            menu.item(item("Open", |workspace, window, cx| workspace.open_file(window, cx)))
        }
        _ => menu.item(
            item(if can_pause { "Pause" } else { "Resume" }, |workspace, _, cx| {
                workspace.pause_or_resume(cx)
            })
            .disabled(!has(&[State::Queued, State::Downloading, State::Paused, State::Failed])),
        ),
    };
    let menu = if has(&[State::Queued, State::Downloading, State::Paused, State::Failed]) {
        let workspace = workspace.downgrade();
        let now = item("Start now", |workspace, _, cx| workspace.begin_now(cx));
        let menu = if selected.iter().any(|shown| shown.download.waits_until().is_some()) {
            menu.item(now)
        } else {
            menu
        };
        menu.submenu(t("Start at"), window, cx, move |menu, _, _| {
            let menu = menu.max_h(px(300.)).scrollable(true);
            (0..24).fold(menu, |menu, hour| {
                let workspace = workspace.clone();
                menu.item(PopupMenuItem::new(format!("{hour:02}:00")).on_click(move |_, _, cx| {
                    _ = workspace.update(cx, |workspace, cx| workspace.begin_at(hour * 60, cx));
                }))
            })
        })
    } else {
        menu
    };
    menu.item(
        item("Show in folder", |workspace, _, cx| workspace.show_in_folder(cx))
            .disabled(!is_one || first.download.folder.is_none()),
    )
    .item(item("Copy address", |workspace, _, cx| workspace.copy_address(cx)))
    .separator()
    .item(
        item("Download again", |workspace, _, cx| workspace.restart(cx))
            .disabled(!is_one || !has(&[State::Paused, State::Failed, State::Finished])),
    )
    .item(item("Remove…", |workspace, window, cx| workspace.ask_to_remove(window, cx)))
}
