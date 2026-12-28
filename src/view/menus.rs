//! The menu bar of macOS, the keys, and the one list of shortcuts that the settings show.

use gpui_kit::{
    component::input::{Copy, Cut, Paste, Redo, SelectAll, Undo},
    *,
};

use super::settings::{open_browsers, open_settings, open_shortcuts};
use crate::language::t;

actions!(
    downspout,
    [
        AddDownload,
        PauseOrResume,
        PauseAll,
        ResumeAll,
        OpenFile,
        ShowInFolder,
        CopyAddress,
        RemoveSelected,
        SelectEverything,
        SelectNext,
        SelectPrevious,
        FindDownload,
        PasteAddress,
        ToggleSidebar,
        ConnectBrowser,
        OpenSettings,
        ShowShortcuts,
        HideDownspout,
        HideOthers,
        ShowAll,
        Minimize,
        Zoom,
        Quit
    ]
);

/// Around the list of downloads.
pub const LIST_CONTEXT: &str = "Downloads";

pub struct Shortcut {
    pub name: &'static str,
    pub action: fn() -> Box<dyn Action>,
}

macro_rules! shortcuts {
    ($($name:literal => $action:expr),* $(,)?) => {
        &[$(Shortcut { name: $name, action: || Box::new($action) }),*]
    };
}

pub const SHORTCUTS: &[Shortcut] = shortcuts![
    "Add a download" => AddDownload,
    "Find a download" => FindDownload,
    "Pause or resume the selected" => PauseOrResume,
    "Pause all" => PauseAll,
    "Resume all" => ResumeAll,
    "Open the file" => OpenFile,
    "Show in folder" => ShowInFolder,
    "Copy the address" => CopyAddress,
    "Add the copied address" => PasteAddress,
    "Remove from the list" => RemoveSelected,
    "Select all" => SelectEverything,
    "Show or hide the sidebar" => ToggleSidebar,
    "Settings" => OpenSettings,
    "Keyboard shortcuts" => ShowShortcuts,
    "Quit" => Quit,
];

/// Binds a key. `secondary-` in it is Cmd on a Mac and Ctrl elsewhere, which `KeyBinding::new` does not know.
fn key(keys: &str, action: impl Action, context: Option<&str>, cx: &App) -> KeyBinding {
    let context =
        context.map(|context| KeyBindingContextPredicate::parse(context).expect("a valid context").into());
    KeyBinding::load(keys, Box::new(action), context, false, None, cx).expect("a valid key")
}

pub fn init(cx: &mut App) {
    let list = Some(LIST_CONTEXT);
    let keys = [
        key("secondary-n", AddDownload, None, cx),
        key("secondary-f", FindDownload, None, cx),
        key("secondary-b", ToggleSidebar, None, cx),
        key("secondary-shift-p", PauseAll, None, cx),
        key("secondary-shift-r", ResumeAll, None, cx),
        key("secondary-,", OpenSettings, None, cx),
        key("f1", ShowShortcuts, None, cx),
        key("secondary-q", Quit, None, cx),
        key("space", PauseOrResume, list, cx),
        key("enter", OpenFile, list, cx),
        key("secondary-enter", ShowInFolder, list, cx),
        key("secondary-c", CopyAddress, list, cx),
        key("secondary-v", PasteAddress, list, cx),
        key("backspace", RemoveSelected, list, cx),
        key("delete", RemoveSelected, list, cx),
        key("secondary-a", SelectEverything, list, cx),
        key("down", SelectNext, list, cx),
        key("up", SelectPrevious, list, cx),
    ];
    cx.bind_keys(keys);
    // Only a Mac hides apps, and gpui stops the app when it is asked for that on Windows.
    if cfg!(target_os = "macos") {
        cx.bind_keys([
            key("secondary-h", HideDownspout, None, cx),
            key("secondary-alt-h", HideOthers, None, cx),
            key("secondary-m", Minimize, None, cx),
        ]);
        cx.on_action(|_: &HideDownspout, cx| cx.hide());
        cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
        cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
    }
    cx.on_action(|_: &OpenSettings, cx| in_front_window(cx, open_settings));
    cx.on_action(|_: &ConnectBrowser, cx| in_front_window(cx, open_browsers));
    cx.on_action(|_: &ShowShortcuts, cx| in_front_window(cx, open_shortcuts));
    cx.on_action(|_: &Minimize, cx| in_front_window(cx, |window, _| window.minimize_window()));
    cx.on_action(|_: &Zoom, cx| in_front_window(cx, |window, _| window.zoom_window()));
    cx.set_menus(menus());
}

/// The window is busy while it hands out the action, so this waits until it is done.
fn in_front_window(cx: &mut App, act: fn(&mut Window, &mut App)) {
    // None is active while another app is in front.
    let Some(window) = cx.active_window().or_else(|| cx.windows().first().copied()) else { return };
    cx.defer(move |cx| _ = window.update(cx, |_, window, cx| act(window, cx)));
}

pub fn menus() -> [Menu; 5] {
    [
        Menu::new("Downspout").items([
            MenuItem::action(t("Settings…"), OpenSettings),
            MenuItem::separator(),
            MenuItem::os_submenu(t("Services"), SystemMenuType::Services),
            MenuItem::separator(),
            MenuItem::action(t("Hide Downspout"), HideDownspout),
            MenuItem::action(t("Hide Others"), HideOthers),
            MenuItem::action(t("Show All"), ShowAll),
            MenuItem::separator(),
            MenuItem::action(t("Quit Downspout"), Quit),
        ]),
        Menu::new(t("Downloads")).items([
            MenuItem::action(t("Add…"), AddDownload),
            MenuItem::separator(),
            MenuItem::action(t("Pause or Resume"), PauseOrResume),
            MenuItem::action(t("Pause All"), PauseAll),
            MenuItem::action(t("Resume All"), ResumeAll),
            MenuItem::separator(),
            MenuItem::action(t("Open File"), OpenFile),
            MenuItem::action(t("Show in Folder"), ShowInFolder),
            MenuItem::action(t("Copy Address"), CopyAddress),
            MenuItem::separator(),
            MenuItem::action(t("Remove from List…"), RemoveSelected),
        ]),
        Menu::new(t("Edit")).items([
            MenuItem::os_action(t("Undo"), Undo, OsAction::Undo),
            MenuItem::os_action(t("Redo"), Redo, OsAction::Redo),
            MenuItem::separator(),
            MenuItem::os_action(t("Cut"), Cut, OsAction::Cut),
            MenuItem::os_action(t("Copy"), Copy, OsAction::Copy),
            MenuItem::os_action(t("Paste"), Paste, OsAction::Paste),
            MenuItem::os_action(t("Select All"), SelectAll, OsAction::SelectAll),
            MenuItem::separator(),
            MenuItem::action(t("Find…"), FindDownload),
        ]),
        Menu::new(t("Window")).items([
            MenuItem::action(t("Show or Hide the Sidebar"), ToggleSidebar),
            MenuItem::separator(),
            MenuItem::action(t("Minimize"), Minimize),
            MenuItem::action(t("Zoom"), Zoom),
        ]),
        Menu::new(t("Help")).items([MenuItem::action(t("Keyboard Shortcuts"), ShowShortcuts)]),
    ]
}

#[cfg(test)]
mod tests {
    // Not everything, because gpui has a `test` of its own.
    use gpui_kit::{KeyBinding, TestAppContext};

    use super::SHORTCUTS;

    #[gpui_kit::test]
    fn no_key_does_two_things_and_every_listed_action_has_one(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(cx);
            super::init(cx);
            let keymap = cx.key_bindings();
            let keymap = keymap.borrow();
            let ours: Vec<&KeyBinding> = keymap
                .bindings()
                .filter(|binding| binding.action().name().starts_with("downspout::"))
                .collect();
            for (index, one) in ours.iter().enumerate() {
                for other in &ours[index + 1..] {
                    assert!(
                        one.keystrokes() != other.keystrokes(),
                        "{:?} and {:?} share {:?}",
                        one.action(),
                        other.action(),
                        one.keystrokes()
                    );
                }
            }
            for shortcut in SHORTCUTS {
                let action = (shortcut.action)();
                assert!(
                    keymap.bindings_for_action(&*action).next().is_some(),
                    "{} has no key",
                    shortcut.name
                );
            }
        });
    }
}
