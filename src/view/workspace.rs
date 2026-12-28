//! The window: which downloads are on screen, which are selected, and what is done with them.

use std::{collections::BTreeSet, path::PathBuf, time::Duration};

use gpui_kit::{
    assets::IconName,
    component::{
        ActiveTheme as _, Icon, Sizable as _, WindowExt as _,
        button::{Button, ButtonVariant, ButtonVariants as _},
        checkbox::Checkbox,
        h_flex,
        input::{Input, InputEvent, InputState},
        notification::Notification,
        v_flex,
    },
    *,
};

use super::{
    add_form, details,
    ending::{self, Ending},
    frame::frame,
    list,
    menus::{AddDownload, FindDownload, PauseAll, Quit, ResumeAll, ToggleSidebar},
    settings::Running,
    sidebar::{self, Filter},
};
use crate::{
    engine::{Engine, Shown, State},
    inbox::{self, Letter},
    language::{say, t, tf},
    platform::StaysAwake,
    remote, runtime,
    settings::Settings,
};

/// More often would only cost power: nobody reads numbers that fast.
const REDRAW: Duration = Duration::from_millis(100);

/// A person who sends a link from the browser should not wait for it.
const LOOK_INTO_INBOX: Duration = Duration::from_millis(400);

pub struct Workspace {
    engine: Engine,
    data_folder: PathBuf,
    items: Vec<Shown>,
    /// The items on screen: those that the filter and the search let through.
    shown: Vec<Shown>,
    filter: Filter,
    search: Entity<InputState>,
    selected: BTreeSet<u64>,
    /// Where a selection with Shift begins, and where the arrow keys are.
    anchor: Option<u64>,
    cursor: Option<u64>,
    list_focus: FocusHandle,
    scroll: UniformListScrollHandle,
    hides_sidebar: bool,
    is_outside_hours: bool,
    /// While something downloads or waits for its time.
    awake: Option<StaysAwake>,
    /// The seconds until what is chosen for the end happens, once everything is finished.
    ends_in: Option<u32>,
    countdown: Task<()>,
    _searched: Subscription,
    _tasks: [Task<()>; 2],
}

impl Workspace {
    pub fn new(engine: Engine, data_folder: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.set_global(Running(engine.clone()));
        let closing = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            // It closes by itself, after everything is saved.
            closing.update(cx, |workspace, cx| workspace.ask_to_quit(window, cx)).is_err()
        });
        on_key::<AddDownload>(window, cx, Self::open_form);
        on_key::<PauseAll>(window, cx, |workspace, _, cx| workspace.pause_all(cx));
        on_key::<ResumeAll>(window, cx, |workspace, _, cx| workspace.resume_all(cx));
        on_key::<Quit>(window, cx, Self::ask_to_quit);
        on_key::<FindDownload>(window, cx, |workspace, window, cx| {
            workspace.search.focus_handle(cx).focus(window, cx);
        });
        on_key::<ToggleSidebar>(window, cx, |workspace, _, cx| {
            workspace.hides_sidebar = !workspace.hides_sidebar;
            cx.notify();
        });
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(t("Search")));
        // The field keeps its words, so a new language has to reach it.
        cx.observe_global_in::<Settings>(window, |workspace, window, cx| {
            workspace.search.update(cx, |search, cx| search.set_placeholder(t("Search"), window, cx));
        })
        .detach();
        let searched = cx.subscribe(&search, |workspace: &mut Self, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                workspace.narrow(cx);
            }
        });
        let list_focus = cx.focus_handle();
        list_focus.focus(window, cx);
        let mut changes = engine.changes();
        let redraw = cx.spawn_in(window, async move |workspace, cx| {
            while changes.changed().await.is_ok() {
                let updated = workspace.update_in(cx, |workspace, window, cx| workspace.refresh(window, cx));
                if updated.is_err() {
                    return;
                }
                cx.background_executor().timer(REDRAW).await;
            }
        });
        let letters = cx.spawn_in(window, async move |workspace, cx| {
            loop {
                let updated =
                    workspace.update_in(cx, |workspace, window, cx| workspace.read_letters(window, cx));
                if updated.is_err() {
                    return;
                }
                cx.background_executor().timer(LOOK_INTO_INBOX).await;
            }
        });
        let mut workspace = Self {
            items: engine.shown(),
            is_outside_hours: engine.is_outside_hours(),
            engine,
            data_folder,
            shown: Vec::new(),
            filter: Filter::All,
            search,
            selected: BTreeSet::new(),
            anchor: None,
            cursor: None,
            list_focus,
            scroll: UniformListScrollHandle::new(),
            hides_sidebar: false,
            awake: None,
            ends_in: None,
            countdown: Task::ready(()),
            _searched: searched,
            _tasks: [redraw, letters],
        };
        workspace.narrow(cx);
        workspace
    }

    // What is on screen

    pub fn engine(&self) -> &Engine {
        &self.engine
    }

    pub fn items(&self) -> &[Shown] {
        &self.items
    }

    pub(super) fn shown(&self) -> &[Shown] {
        &self.shown
    }

    pub(super) fn filter(&self) -> Filter {
        self.filter
    }

    pub(super) fn count(&self, filter: Filter) -> usize {
        self.items.iter().filter(|shown| filter.takes(shown)).count()
    }

    pub(super) fn is_searching(&self) -> bool {
        // Asked when nothing is on screen: then the search hides what the filter lets through.
        self.count(self.filter) > 0
    }

    pub(super) fn waits_for_hours(&self) -> bool {
        self.is_outside_hours
    }

    pub(super) fn list_focus(&self) -> &FocusHandle {
        &self.list_focus
    }

    pub(super) fn scroll(&self) -> &UniformListScrollHandle {
        &self.scroll
    }

    fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let before = std::mem::replace(&mut self.items, self.engine.shown());
        self.is_outside_hours = self.engine.is_outside_hours();
        // Also while they wait for the night: a computer that sleeps would miss it.
        let is_going = self.is_going();
        match (is_going, &self.awake) {
            (true, None) => self.awake = Some(StaysAwake::new()),
            (false, Some(_)) => self.awake = None,
            _ => {}
        }
        let mut has_ended = false;
        for shown in &self.items {
            let download = &shown.download;
            let old = before.iter().find(|old| old.download.id == download.id);
            if old.is_none_or(|old| old.download.state == download.state) {
                continue;
            }
            has_ended |= matches!(download.state, State::Finished | State::Failed);
            let note = match download.state {
                State::Finished => Notification::success(tf("{} is finished", &[&download.name])),
                State::Failed => Notification::error(tf("{} failed", &[&download.name])),
                _ => continue,
            };
            // Whoever looks at the window sees it there. Everybody else hears it from the system.
            window.push_notification(if window.is_window_active() { note } else { note.system() }, cx);
        }
        // Not when the last one was paused or removed: then somebody is there.
        if is_going {
            self.stop_countdown(cx);
        } else if has_ended && *cx.global::<Ending>() != Ending::Nothing {
            self.start_countdown(window, cx);
        }
        self.narrow(cx);
    }

    fn is_going(&self) -> bool {
        let is_going = |state| matches!(state, State::Queued | State::Downloading | State::Checking);
        self.items.iter().any(|shown| is_going(shown.download.state))
    }

    // The end of everything

    pub(super) fn start_countdown(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ends_in = Some(ending::SECONDS);
        window.activate_window();
        cx.activate(true);
        self.countdown = cx.spawn_in(window, async move |workspace, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let goes_on = workspace.update_in(cx, |workspace, window, cx| {
                    let left = workspace.ends_in.unwrap_or_default().saturating_sub(1);
                    workspace.ends_in = Some(left);
                    cx.notify();
                    if left == 0 {
                        workspace.end(window, cx);
                    }
                    left > 0
                });
                if !goes_on.unwrap_or(false) {
                    return;
                }
            }
        });
    }

    fn stop_countdown(&mut self, cx: &mut Context<Self>) {
        if self.ends_in.take().is_some() {
            self.countdown = Task::ready(());
            cx.notify();
        }
    }

    fn end(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ends_in = None;
        // Once only: after a night of sleep the next download must not end the same way.
        let chosen = std::mem::take(cx.global_mut::<Ending>());
        let power = match chosen {
            Ending::Nothing => return,
            Ending::Quit => return self.quit(cx),
            Ending::Power(power) => power,
        };
        let asked = runtime::spawn_blocking(cx, move || power.run());
        cx.spawn_in(window, async move |workspace, cx| {
            if let Err(error) = asked.await {
                _ = workspace.update_in(cx, |_, window, cx| {
                    window.push_notification(Notification::error(say(&format!("{error:#}"))), cx);
                });
            }
        })
        .detach();
    }

    fn render_countdown(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let left = self.ends_in?;
        let cancel = Button::new("cancel-ending").primary().small().label(t("Cancel")).on_click(cx.listener(
            |workspace, _, _, cx| {
                cx.set_global(Ending::Nothing);
                workspace.stop_countdown(cx);
            },
        ));
        let bar = h_flex()
            .id("countdown")
            .test_support()
            .flex_shrink_0()
            .px_3()
            .py_2()
            .gap_3()
            .border_b_1()
            .border_color(cx.theme().border)
            .text_sm()
            .child(div().flex_1().min_w_0().child(tf(cx.global::<Ending>().warning(), &[&left])))
            .child(cancel);
        Some(bar)
    }

    fn narrow(&mut self, cx: &mut Context<Self>) {
        let text = self.search.read(cx).value().trim().to_lowercase();
        let has_text = |shown: &&Shown| {
            text.is_empty()
                || shown.download.name.to_lowercase().contains(&text)
                || shown.download.url.to_lowercase().contains(&text)
        };
        let shown = self.items.iter().filter(|shown| self.filter.takes(shown)).filter(has_text);
        self.shown = shown.cloned().collect();
        // What nobody sees must not be deleted by a key.
        let shown = &self.shown;
        self.selected.retain(|id| shown.iter().any(|one| one.download.id == *id));
        cx.notify();
    }

    pub(super) fn set_filter(&mut self, filter: Filter, cx: &mut Context<Self>) {
        self.filter = filter;
        self.narrow(cx);
    }

    /// Selects a download that was just added.
    pub(super) fn show_new(&mut self, id: u64, cx: &mut Context<Self>) {
        self.filter = Filter::All;
        self.items = self.engine.shown();
        self.narrow(cx);
        self.select_only(id);
        if let Some(row) = self.row_of(id) {
            self.scroll.scroll_to_item(row, ScrollStrategy::Center);
        }
    }

    // Letters from the browser and the command line

    fn read_letters(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for letter in inbox::take(&self.data_folder) {
            if let Letter::Ask { token, request } = letter {
                remote::respond(&self.engine, &self.data_folder, &token, request);
                continue;
            }
            let is_show = letter == Letter::Show;
            if let Some(wish) = letter.into_wish() {
                match self.engine.add(wish) {
                    Ok(id) => self.show_new(id, cx),
                    Err(error) => {
                        window.push_notification(Notification::error(say(&format!("{error:#}"))), cx)
                    }
                }
            }
            // A link from the browser stays quiet: whoever reads a page wants to go on reading.
            if is_show {
                window.activate_window();
                cx.activate(true);
            }
        }
    }

    // Selection

    fn row_of(&self, id: u64) -> Option<usize> {
        self.shown.iter().position(|shown| shown.download.id == id)
    }

    fn select_only(&mut self, id: u64) {
        self.selected = BTreeSet::from([id]);
        (self.anchor, self.cursor) = (Some(id), Some(id));
    }

    pub(super) fn is_selected(&self, id: u64) -> bool {
        self.selected.contains(&id)
    }

    /// In the order of the list.
    pub(super) fn selected_items(&self) -> Vec<Shown> {
        self.shown.iter().filter(|shown| self.is_selected(shown.download.id)).cloned().collect()
    }

    pub(super) fn click_row(
        &mut self,
        row: usize,
        modifiers: Modifiers,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.list_focus.focus(window, cx);
        let Some(id) = self.shown.get(row).map(|shown| shown.download.id) else { return };
        if modifiers.shift {
            let anchor = self.anchor.and_then(|anchor| self.row_of(anchor)).unwrap_or(row);
            let rows = &self.shown[anchor.min(row)..=anchor.max(row)];
            self.selected = rows.iter().map(|shown| shown.download.id).collect();
            self.cursor = Some(id);
        } else if modifiers.secondary(cx) {
            if !self.selected.remove(&id) {
                self.selected.insert(id);
            }
            (self.anchor, self.cursor) = (Some(id), Some(id));
        } else {
            self.select_only(id);
        }
        cx.notify();
    }

    pub(super) fn select_step(&mut self, step: isize, cx: &mut Context<Self>) {
        let row = match self.cursor.and_then(|cursor| self.row_of(cursor)) {
            Some(row) => row.saturating_add_signed(step).min(self.shown.len().saturating_sub(1)),
            None => 0,
        };
        let Some(id) = self.shown.get(row).map(|shown| shown.download.id) else { return };
        self.select_only(id);
        self.scroll.scroll_to_item(row, ScrollStrategy::Center);
        cx.notify();
    }

    pub(super) fn select_everything(&mut self, cx: &mut Context<Self>) {
        self.selected = self.shown.iter().map(|shown| shown.download.id).collect();
        cx.notify();
    }

    // What is done with downloads

    pub fn open_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        add_form::open(self.engine.clone(), window, cx);
    }

    fn ids(&self, takes: impl Fn(State) -> bool) -> Vec<u64> {
        let items = self.items.iter().filter(|shown| takes(shown.download.state));
        items.map(|shown| shown.download.id).collect()
    }

    fn pause_all(&mut self, _: &mut Context<Self>) {
        self.engine.pause(&self.ids(|state| matches!(state, State::Queued | State::Downloading)));
    }

    fn resume_all(&mut self, _: &mut Context<Self>) {
        // The oldest first, as they were added.
        let mut ids = self.ids(|state| state == State::Paused);
        ids.reverse();
        self.engine.resume(&ids);
    }

    /// Pauses the selected ones when any of them runs or waits, and resumes them otherwise.
    pub(super) fn pause_or_resume(&mut self, _: &mut Context<Self>) {
        let selected: Vec<u64> = self.selected.iter().copied().collect();
        let is_going = |shown: &Shown| matches!(shown.download.state, State::Queued | State::Downloading);
        match self.selected_items().iter().any(is_going) {
            true => self.engine.pause(&selected),
            false => self.engine.resume(&selected),
        }
    }

    pub(super) fn begin_at(&mut self, minute: u16, _: &mut Context<Self>) {
        let selected: Vec<u64> = self.selected.iter().copied().collect();
        self.engine.begin_at(&selected, crate::engine::next_time(minute));
    }

    pub(super) fn begin_now(&mut self, _: &mut Context<Self>) {
        let selected: Vec<u64> = self.selected.iter().copied().collect();
        self.engine.resume(&selected);
    }

    pub(super) fn next_step(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(shown) = self.items.iter().find(|shown| shown.download.id == id) else { return };
        match shown.download.state {
            State::Queued if shown.download.waits_until().is_some() => self.engine.resume(&[id]),
            State::Queued | State::Downloading | State::Checking => self.engine.pause(&[id]),
            State::Paused | State::Failed => self.engine.resume(&[id]),
            State::Finished => reveal(shown, cx),
        }
    }

    pub(super) fn restart(&mut self, _: &mut Context<Self>) {
        if let [shown] = self.selected_items().as_slice() {
            self.engine.restart(shown.download.id);
        }
    }

    pub(super) fn open_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let selected = self.selected_items();
        let [shown] = selected.as_slice() else { return };
        if shown.download.state != State::Finished {
            return;
        }
        match shown.download.file().filter(|file| file.exists()) {
            Some(file) => cx.open_with_system(&file),
            None => {
                let text = tf("{} is not there any more. It was moved or deleted.", &[&shown.download.name]);
                window.push_notification(Notification::warning(text), cx);
            }
        }
    }

    pub(super) fn show_in_folder(&mut self, cx: &mut Context<Self>) {
        if let [shown] = self.selected_items().as_slice() {
            reveal(shown, cx);
        }
    }

    pub(super) fn copy_address(&mut self, cx: &mut Context<Self>) {
        let addresses: Vec<String> =
            self.selected_items().into_iter().map(|shown| shown.download.url).collect();
        if !addresses.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(addresses.join("\n")));
        }
    }

    pub(super) fn ask_to_remove(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let selected = self.selected_items();
        let title = match selected.as_slice() {
            [] => return,
            [one] => tf("Remove {}?", &[&one.download.name]),
            several => tf("Remove {} downloads?", &[&several.len()]),
        };
        let ids: Vec<u64> = selected.iter().map(|shown| shown.download.id).collect();
        let has = |is_finished: bool| {
            selected.iter().any(|shown| (shown.download.state == State::Finished) == is_finished)
        };
        let (has_finished, has_unfinished) = (has(true), has(false));
        let text = match (has_finished, has_unfinished) {
            (true, false) => "It leaves the list. The file stays unless you choose otherwise.",
            (false, _) => "It leaves the list, and what was loaded so far is deleted.",
            (true, true) => {
                "They leave the list. Finished files stay unless you choose otherwise, and what is \
                             unfinished is deleted."
            }
        };
        let moves_files = cx.new(|_| false);
        let workspace = cx.weak_entity();
        window.open_alert_dialog(cx, move |alert, _, cx| {
            let (workspace, ids, chosen) = (workspace.clone(), ids.clone(), moves_files.clone());
            let toggled = moves_files.clone();
            let files = has_finished.then(|| {
                Checkbox::new("move-files")
                    .label(match cfg!(windows) {
                        true => t("Also move the files to the Recycle Bin"),
                        false => t("Also move the files to the Trash"),
                    })
                    .checked(*moves_files.read(cx))
                    .on_change(move |checked: &bool, window, cx| {
                        toggled.write(cx, *checked);
                        window.refresh();
                    })
            });
            alert
                .title(title.clone())
                .description(t(text))
                .children(files)
                .show_cancel(true)
                .ok_text(t("Remove"))
                .cancel_text(t("Cancel"))
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    let moves_files = *chosen.read(cx);
                    _ = workspace
                        .update(cx, |workspace, cx| workspace.remove(ids.clone(), moves_files, window, cx));
                    true
                })
        });
    }

    fn remove(&mut self, ids: Vec<u64>, moves_files: bool, window: &mut Window, cx: &mut Context<Self>) {
        let engine = self.engine.clone();
        let removed = runtime::spawn_blocking(cx, move || engine.remove(&ids, moves_files));
        cx.spawn_in(window, async move |workspace, cx| {
            if let Err(error) = removed.await {
                _ = workspace.update_in(cx, |_, window, cx| {
                    window.push_notification(Notification::error(say(&format!("{error:#}"))), cx);
                });
            }
        })
        .detach();
    }

    // The end

    fn ask_to_quit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let running = self.items.iter().filter(|shown| shown.download.state == State::Downloading);
        let (all, resumable) = running.fold((0, 0), |(all, resumable), shown| {
            (all + 1, resumable + usize::from(shown.download.is_resumable == Some(true)))
        });
        if all == 0 {
            return self.quit(cx);
        }
        if window.has_active_dialog(cx) {
            window.close_all_dialogs(cx);
        }
        let title = if all == 1 {
            t("A download is running").into()
        } else {
            tf("{} downloads are running", &[&all])
        };
        let text = match resumable == all {
            true => "They stop now and go on from the same place when you open Downspout again.",
            false => {
                "They stop now and go on when you open Downspout again. Those whose server cannot continue \
                      a file start from the beginning."
            }
        };
        let workspace = cx.weak_entity();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let workspace = workspace.clone();
            alert
                .title(title.clone())
                .description(t(text))
                .show_cancel(true)
                .cancel_text(t("Keep downloading"))
                .ok_text(t("Quit"))
                .on_ok(move |_, _, cx| {
                    _ = workspace.update(cx, |workspace, cx| workspace.quit(cx));
                    true
                })
        });
    }

    /// Saves everything first. The system would not wait for that.
    fn quit(&mut self, cx: &mut Context<Self>) {
        let engine = self.engine.clone();
        let closed = cx.global::<runtime::Runtime>().handle().spawn(async move { engine.close().await });
        cx.spawn(async move |_, cx| {
            _ = closed.await;
            cx.update(|cx| cx.quit());
        })
        .detach();
    }

    // Rendering

    fn render_top(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let muted = cx.theme().muted_foreground;
        let has = |state: State| self.items.iter().any(|shown| shown.download.state == state);
        // One button, for what is possible now.
        let all = match (has(State::Downloading) || has(State::Queued), has(State::Paused)) {
            (true, _) => Some((IconName::Pause, t("Pause all"), Box::new(PauseAll) as Box<dyn Action>)),
            (false, true) => Some((IconName::Play, t("Resume all"), Box::new(ResumeAll) as Box<dyn Action>)),
            _ => None,
        };
        let all = all.map(|(icon, label, action)| {
            let sent = action.boxed_clone();
            Button::new("all")
                .ghost()
                .small()
                .icon(icon)
                .label(label)
                .tooltip_with_action(label, &*action, None)
                .on_click(move |_, window, cx| window.dispatch_action(sent.boxed_clone(), cx))
        });
        let add = Button::new("add-download")
            .primary()
            .small()
            .icon(IconName::Plus)
            .label(t("Add"))
            .tooltip_with_action(t("Add a download"), &AddDownload, None)
            .on_click(cx.listener(|workspace, _, window, cx| workspace.open_form(window, cx)));
        let search = Input::new(&self.search)
            .id("search")
            .aria_label(t("Search"))
            .small()
            .cleanable(true)
            .prefix(Icon::new(IconName::Search).small().text_color(muted));
        h_flex()
            .flex_1()
            .min_w_0()
            .gap_2()
            .pr_1()
            .child(div().flex_1().min_w_0().text_sm().truncate().child(t(self.filter.label())))
            .child(div().w(px(220.)).child(search))
            .children(all)
            .child(add)
    }
}

fn reveal(shown: &Shown, cx: &App) {
    let file = shown.download.file().filter(|file| file.exists());
    let partial = shown.download.file().map(|file| crate::engine::name::partial(&file));
    if let Some(file) = file.or(partial.filter(|file| file.exists())).or(shown.download.folder.clone()) {
        cx.reveal_path(&file);
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Read so that a changed setting draws the window anew.
        _ = cx.global::<Settings>();
        let sidebar = (!self.hides_sidebar).then(|| sidebar::render(self, window, cx));
        let top = self.render_top(cx).into_any_element();
        let selected = self.selected_items();
        let details = match selected.as_slice() {
            [one] => Some(details::render(one, self, cx).into_any_element()),
            _ => None,
        };
        let problem = self.engine.problem().map(|problem| {
            div()
                .flex_shrink_0()
                .px_3()
                .py_2()
                .border_b_1()
                .border_color(cx.theme().border)
                .text_sm()
                .text_color(cx.theme().danger)
                .child(say(&problem))
        });
        let list = list::render(self, window, cx);
        let countdown = self.render_countdown(cx);
        let page = v_flex().size_full().children(problem).children(countdown).child(list).children(details);
        let theme = cx.theme();
        div().size_full().bg(theme.background).text_color(theme.foreground).child(frame(
            sidebar,
            top,
            page.into_any_element(),
            window,
            cx,
        ))
    }
}

/// Does `run` for a key wherever the focus is, and also when nothing has it. An open dialog comes first.
fn on_key<A: Action>(
    window: &Window,
    cx: &mut Context<Workspace>,
    run: fn(&mut Workspace, &mut Window, &mut Context<Workspace>),
) {
    let (window, workspace) = (window.window_handle(), cx.entity().downgrade());
    App::on_action(cx, move |_: &A, cx| {
        let workspace = workspace.clone();
        let is_quit = std::any::TypeId::of::<A>() == std::any::TypeId::of::<Quit>();
        // The window is busy with the key press until this returns.
        cx.defer(move |cx| {
            _ = window.update(cx, |_, window, cx| {
                if is_quit || !window.has_active_dialog(cx) {
                    _ = workspace.update(cx, |workspace, cx| run(workspace, window, cx));
                }
            });
        });
    });
}
