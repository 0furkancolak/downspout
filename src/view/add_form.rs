//! The dialog that adds downloads. One pasted address is enough, and several are fine.

use std::path::PathBuf;

use gpui_kit::{
    component::{
        ActiveTheme as _, Sizable as _, WindowExt as _,
        button::Button,
        checkbox::Checkbox,
        form::{field, v_form},
        h_flex,
        input::{Input, InputEvent, InputState, Textarea, TextareaState},
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};

use super::{parts::dialog_button, workspace::Workspace};
use crate::{
    engine::{Engine, Wish, addresses, name},
    language::{say, t, tf},
    settings::Settings,
};

pub struct AddForm {
    addresses: Entity<TextareaState>,
    found: Vec<String>,
    name: Entity<InputState>,
    sha256: Entity<InputState>,
    /// None follows the settings.
    folder: Option<PathBuf>,
    starts_now: bool,
    error: Option<SharedString>,
    _typed: Subscription,
}

/// Longer texts in the clipboard are something else, and nobody wants to see them in the form.
const LONGEST_CLIPBOARD: usize = 20_000;

pub fn open(engine: Engine, window: &mut Window, cx: &mut Context<Workspace>) {
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    let copied = copied.filter(|text| text.len() <= LONGEST_CLIPBOARD && text.contains("://"));
    // Only the addresses, not what else was copied with them.
    let copied = copied.map(|text| addresses(&text).join("\n")).unwrap_or_default();
    let form = cx.new(|cx| AddForm::new(copied, window, cx));
    let workspace = cx.weak_entity();
    let needs_focus = std::cell::Cell::new(true);
    window.open_dialog(cx, move |dialog, window, cx| {
        if needs_focus.replace(false) {
            form.read(cx).addresses.focus_handle(cx).focus(window, cx);
        }
        let (submitted, engine, workspace) = (form.clone(), engine.clone(), workspace.clone());
        dialog
            .title(t("Add download"))
            .w(px(560.))
            .child(form.clone())
            .footer(dialog_button("add", "Add"))
            .on_ok(move |_, _, cx| {
                let added = submitted.update(cx, |form, cx| form.submit(&engine, cx));
                if let Some(id) = added {
                    _ = workspace.update(cx, |workspace, cx| workspace.show_new(id, cx));
                }
                added.is_some()
            })
    });
}

impl AddForm {
    fn new(text: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let found = addresses(&text);
        let typed = cx.new(|cx| {
            TextareaState::new(window, cx)
                .default_value(text)
                .placeholder("https://example.com/file.zip\nhttps://example.com/part[01-12].rar")
        });
        let changed = cx.subscribe(&typed, |form: &mut Self, typed, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                form.found = addresses(&typed.read(cx).value());
                form.error = None;
                cx.notify();
            }
        });
        Self {
            addresses: typed,
            found,
            name: cx.new(|cx| InputState::new(window, cx).placeholder(t("As the server calls it"))),
            sha256: cx
                .new(|cx| InputState::new(window, cx).placeholder(t("Checked at the end, if you have one"))),
            folder: None,
            starts_now: true,
            error: None,
            _typed: changed,
        }
    }

    /// The last one that was added. None keeps the form open and says why.
    fn submit(&mut self, engine: &Engine, cx: &mut Context<Self>) -> Option<u64> {
        cx.notify();
        if self.found.is_empty() {
            self.error = Some(t("Paste an address that begins with http or https.").into());
            return None;
        }
        let is_one = self.found.len() == 1;
        let text = |field: &Entity<InputState>| is_one.then(|| field.read(cx).value().to_string());
        let (name, sha256) = (text(&self.name), text(&self.sha256));
        let mut last = None;
        for url in &self.found {
            let wish = Wish {
                url: url.clone(),
                name: name.clone(),
                sha256: sha256.clone(),
                folder: self.folder.clone(),
                waits: !self.starts_now,
                ..Wish::default()
            };
            match engine.add(wish) {
                Ok(id) => last = Some(id),
                Err(error) => {
                    self.error = Some(say(&format!("{error:#}")).into());
                    return None;
                }
            }
        }
        last
    }

    fn choose_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let options = PathPromptOptions { files: false, directories: true, multiple: false, prompt: None };
        let chosen = cx.prompt_for_paths(options);
        cx.spawn_in(window, async move |form, cx| {
            if let Ok(Ok(Some(paths))) = chosen.await {
                _ = form.update(cx, |form, cx| {
                    form.folder = paths.into_iter().next();
                    cx.notify();
                });
            }
        })
        .detach();
    }
}

impl Render for AddForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let folder = self.folder.clone().unwrap_or_else(|| cx.global::<Settings>().folder());
        let hint = match self.found.as_slice() {
            [] => t("One address in a line. [01-12] stands for all numbers from 01 to 12.").to_owned(),
            [one] => {
                let url = crate::engine::parse_address(one).ok();
                url.map(|url| tf("1 file: {}", &[&name::from_url(&url)])).unwrap_or_default()
            }
            several => tf("{} files", &[&several.len()]),
        };
        let typed = v_flex()
            .gap_1()
            .child(Textarea::new(&self.addresses).h(px(96.)).aria_label(t("Addresses")))
            .child(div().text_xs().text_color(muted).truncate().child(hint));
        let choose = Button::new("choose-folder")
            .outline()
            .small()
            .label(t("Choose…"))
            .on_click(cx.listener(|form, _, window, cx| form.choose_folder(window, cx)));
        let folder = h_flex()
            .gap_2()
            .child(div().flex_1().min_w_0().truncate().text_sm().child(folder.display().to_string()))
            .child(choose);
        // A name and a checksum belong to one file.
        let is_one = self.found.len() < 2;
        let form = v_form()
            .child(field().label(t("Addresses")).child(typed))
            .child(field().label(t("Folder")).child(folder))
            .when(is_one, |this| {
                this.child(
                    field().label(t("Name")).child(Input::new(&self.name).id("name").aria_label(t("Name"))),
                )
                .child(
                    field()
                        .label("SHA-256")
                        .child(Input::new(&self.sha256).id("sha256").aria_label("SHA-256")),
                )
            });
        let start = Checkbox::new("starts-now").label(t("Start now")).checked(self.starts_now).on_change(
            cx.listener(|form, checked: &bool, _, cx| {
                form.starts_now = *checked;
                cx.notify();
            }),
        );
        let error = self.error.clone();
        let error = error.map(|error| {
            div().id("add-error").test_support().text_sm().text_color(cx.theme().danger).child(error)
        });
        v_flex().gap_4().child(form).child(start).children(error)
    }
}
