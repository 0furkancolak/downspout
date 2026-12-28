//! The window without a screen: what clicks and keys do to the list.

use std::{path::PathBuf, time::Duration};

use gpui_kit::{
    AnyWindowHandle, AppContext as _, ClipboardItem, ElementId, Entity, TestAppContext, VisualTestContext,
    component::{Root, WindowExt as _},
    px, size,
    test::TestWindowExt as _,
};

use super::{Workspace, ending::Ending, sidebar::Filter};
use crate::{
    engine::{Engine, State, Wish, next_time},
    platform::Power,
    runtime::Runtime,
    settings::Settings,
};

struct Trial {
    folder: PathBuf,
    engine: Engine,
    window: AnyWindowHandle,
    workspace: Entity<Workspace>,
    _runtime: Runtime,
}

impl Drop for Trial {
    fn drop(&mut self) {
        _ = std::fs::remove_dir_all(&self.folder);
    }
}

/// Paused downloads with these names, the first at the top. Nothing goes out to the network.
fn open(test: &str, names: &[&str], cx: &mut TestAppContext) -> Trial {
    let folder = std::env::temp_dir().join(format!("downspout-view-{test}-{}", std::process::id()));
    let runtime = crate::runtime::build().unwrap();
    let settings = Settings { folder: Some(folder.join("files")), ..Settings::default() };
    let engine = Engine::start(folder.join("data"), settings.rules(), runtime.handle()).unwrap();
    for name in names.iter().rev() {
        add(&engine, name);
    }
    let mut workspace = None;
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::theme::init(cx);
        super::init(cx);
        cx.set_global(settings);
    });
    let (shared, data_folder) = (engine.clone(), folder.join("data"));
    let window = cx.add_window(|window, cx| {
        let view = cx.new(|cx| Workspace::new(shared, data_folder, window, cx));
        workspace = Some(view.clone());
        Root::new(view, window, cx)
    });
    let window = AnyWindowHandle::from(window);
    VisualTestContext::from_window(window, cx).simulate_resize(size(px(1200.), px(800.)));
    Trial { folder, engine, window, workspace: workspace.unwrap(), _runtime: runtime }
}

fn add(engine: &Engine, name: &str) -> u64 {
    let url = format!("http://127.0.0.1:9/{name}");
    engine.add(Wish { url, waits: true, ..Wish::default() }).unwrap()
}

impl Trial {
    fn press(&self, key: &str, cx: &mut TestAppContext) {
        self.window.update(cx, |_, window, cx| window.press(key, cx)).unwrap();
        cx.run_until_parked();
        self.draw(cx);
    }

    fn click(&self, id: impl Into<ElementId>, cx: &mut TestAppContext) {
        self.window.update(cx, |_, window, cx| window.click(id, cx)).unwrap();
        cx.run_until_parked();
        self.draw(cx);
    }

    fn draw(&self, cx: &mut TestAppContext) {
        self.window.update(cx, |_, window, cx| window.render_frame(cx)).unwrap();
    }

    fn selected(&self, cx: &mut TestAppContext) -> Vec<String> {
        let selected = self.workspace.read_with(cx, |workspace, _| workspace.selected_items());
        selected.into_iter().map(|shown| shown.download.name).collect()
    }

    fn on_screen(&self, cx: &mut TestAppContext) -> usize {
        self.workspace.read_with(cx, |workspace, _| workspace.shown().len())
    }
}

/// `secondary-` as the keyboard of this system has it.
fn secondary(key: &str) -> String {
    format!("{}-{key}", if cfg!(target_os = "macos") { "cmd" } else { "ctrl" })
}

#[gpui_kit::test]
fn keys_move_the_selection_and_copy_addresses(cx: &mut TestAppContext) {
    let trial = open("keys", &["a.zip", "b.mp4", "c.pdf"], cx);
    trial.draw(cx);
    trial.press("down", cx);
    assert_eq!(trial.selected(cx), ["a.zip"]);
    trial.press("down", cx);
    trial.press("down", cx);
    trial.press("down", cx);
    assert_eq!(trial.selected(cx), ["c.pdf"], "the end of the list is the end");
    trial.press("up", cx);
    assert_eq!(trial.selected(cx), ["b.mp4"]);
    trial.press(&secondary("a"), cx);
    assert_eq!(trial.selected(cx).len(), 3);
    trial.press(&secondary("c"), cx);
    let copied = cx.read_from_clipboard().and_then(|item| item.text()).unwrap();
    assert_eq!(copied.lines().next(), Some("http://127.0.0.1:9/a.zip"));
}

#[gpui_kit::test]
fn a_filter_and_the_search_narrow_the_list_and_the_selection(cx: &mut TestAppContext) {
    let trial = open("filter", &["a.zip", "b.mp4", "c.mp4"], cx);
    trial.draw(cx);
    trial.press(&secondary("a"), cx);
    trial.click("Video", cx);
    assert_eq!(trial.workspace.read_with(cx, |workspace, _| workspace.filter()), {
        Filter::Kind(crate::engine::name::Category::Video)
    });
    assert_eq!(trial.selected(cx), ["b.mp4", "c.mp4"], "what is hidden is not selected");
    trial.press(&secondary("f"), cx);
    trial.window.update(cx, |_, window, cx| window.input("B.MP", cx)).unwrap();
    cx.run_until_parked();
    assert_eq!(trial.on_screen(cx), 1);
}

#[gpui_kit::test]
fn a_row_is_removed_only_after_the_question(cx: &mut TestAppContext) {
    let trial = open("remove", &["a.zip", "b.mp4"], cx);
    trial.draw(cx);
    trial.press("down", cx);
    trial.press("delete", cx);
    assert!(trial.window.update(cx, |_, window, cx| window.has_active_dialog(cx)).unwrap());
    assert_eq!(trial.engine.shown().len(), 2);
    trial.press("escape", cx);
    assert_eq!(trial.engine.shown().len(), 2, "Escape keeps it");
}

#[gpui_kit::test]
fn copied_addresses_are_in_the_form_and_enter_the_list(cx: &mut TestAppContext) {
    let trial = open("form", &[], cx);
    trial.draw(cx);
    cx.write_to_clipboard(ClipboardItem::new_string("see http://127.0.0.1:9/part[1-3].rar and more".into()));
    trial.press(&secondary("n"), cx);
    trial.click("start", cx);
    for _ in 0..3 {
        trial.press("down", cx);
    }
    trial.press("enter", cx);
    trial.click("add", cx);
    let shown = trial.engine.shown();
    let names: Vec<&str> = shown.iter().map(|shown| shown.download.name.as_str()).collect();
    assert_eq!(names, ["part3.rar", "part2.rar", "part1.rar"]);
    assert!(shown.iter().all(|shown| shown.download.state == State::Paused));
    assert!(!trial.window.update(cx, |_, window, cx| window.has_active_dialog(cx)).unwrap());
}

#[gpui_kit::test]
fn a_download_with_a_time_waits_for_it(cx: &mut TestAppContext) {
    let trial = open("time", &[], cx);
    trial.draw(cx);
    cx.write_to_clipboard(ClipboardItem::new_string("http://127.0.0.1:9/night.iso".into()));
    trial.press(&secondary("n"), cx);
    trial.click("start", cx);
    trial.press("down", cx);
    trial.press("down", cx);
    trial.press("enter", cx);
    trial.click("add", cx);
    let shown = trial.engine.shown().remove(0).download;
    assert_eq!((shown.state, shown.begins), (State::Queued, Some(next_time(2 * 60))));
}

#[gpui_kit::test]
fn the_countdown_to_the_end_can_be_stopped(cx: &mut TestAppContext) {
    let trial = open("ending", &["a.zip"], cx);
    let start = |cx: &mut TestAppContext| {
        cx.update(|cx| cx.set_global(Ending::Power(Power::ShutDown)));
        let workspace = trial.workspace.clone();
        trial
            .window
            .update(cx, |_, window, cx| {
                workspace.update(cx, |workspace, cx| workspace.start_countdown(window, cx));
            })
            .unwrap();
    };
    start(cx);
    cx.executor().advance_clock(Duration::from_secs(5));
    cx.run_until_parked();
    trial.draw(cx);
    trial.click("cancel-ending", cx);
    assert_eq!(cx.update(|cx| *cx.global::<Ending>()), Ending::Nothing);
    trial.window.update(cx, |_, window, _| assert!(window.try_find("countdown").is_none())).unwrap();
}

#[gpui_kit::test]
fn a_form_without_an_address_stays_open_and_says_why(cx: &mut TestAppContext) {
    let trial = open("empty", &[], cx);
    trial.draw(cx);
    trial.press(&secondary("n"), cx);
    trial.click("add", cx);
    trial.window.update(cx, |_, window, _| _ = window.find("add-error")).unwrap();
    assert!(trial.engine.shown().is_empty());
}
