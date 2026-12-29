//! The dialog that adds downloads. One pasted address is enough, and several are fine.

use std::path::PathBuf;

use gpui_kit::{
    component::{
        ActiveTheme as _, Sizable as _, WindowExt as _,
        button::Button,
        form::{field, v_form},
        h_flex,
        input::{Input, InputEvent, InputState, Textarea, TextareaState},
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};

use super::{
    parts::{choice_menu, dialog_button},
    workspace::Workspace,
};
use crate::{
    engine::{
        Engine, Wish, addresses,
        name::{self, Category},
        next_time, parse_address,
        video::{self, Quality},
    },
    language::{say, t, tf},
    settings::Settings,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Start {
    Now,
    AtTime,
    ByHand,
}

pub struct AddForm {
    addresses: Entity<TextareaState>,
    found: Vec<String>,
    name: Entity<InputState>,
    sha256: Entity<InputState>,
    /// None follows the settings.
    folder: Option<PathBuf>,
    /// For addresses of pages that play videos.
    quality: Quality,
    start: Start,
    /// Minutes since midnight.
    minute: u16,
    error: Option<SharedString>,
    _typed: Subscription,
}

/// Longer texts in the clipboard are something else, and nobody wants to see them in the form.
const LONGEST_CLIPBOARD: usize = 20_000;

pub fn open(engine: Engine, window: &mut Window, cx: &mut Context<Workspace>) {
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    let copied = copied.filter(|text| is_for_downspout(text)).map(|text| addresses(&text).join("\n"));
    let copied = copied.unwrap_or_default();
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
            quality: Quality::Best,
            start: Start::Now,
            // When lines are empty and power is cheap.
            minute: 2 * 60,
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
                video: is_video(url).then_some(self.quality),
                name: name.clone(),
                sha256: sha256.clone(),
                folder: self.folder.clone(),
                waits: self.start == Start::ByHand,
                begins: (self.start == Start::AtTime).then(|| next_time(self.minute)),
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

/// Whether somebody copied this to download it: nothing but addresses, and each leads to a file or a video. All else
/// that lies in the clipboard, such as a text or the address of a page, would only have to be deleted.
fn is_for_downspout(copied: &str) -> bool {
    let is_file = |address: &str| {
        let name = parse_address(address).map(|url| name::from_url(&url)).unwrap_or_default();
        // They are pages far more often than files.
        let is_page = [".html", ".md"].iter().any(|ending| name.to_ascii_lowercase().ends_with(ending));
        Category::of(&name) != Category::Other && !is_page
    };
    let is_wanted = |word: &str| {
        let is_address = word.starts_with("http://") || word.starts_with("https://");
        is_address && (is_file(word) || is_video(word))
    };
    copied.len() <= LONGEST_CLIPBOARD && copied.split_whitespace().all(is_wanted)
}

fn is_video(address: &str) -> bool {
    parse_address(address).is_ok_and(|url| video::is_video_page(&url))
}

/// What a menu of the form does with the choice.
fn set<T: 'static>(
    cx: &Context<AddForm>,
    set: fn(&mut AddForm, T),
) -> impl Fn(T, &mut Window, &mut App) + Clone + use<T> {
    let form = cx.weak_entity();
    move |value, _, cx| {
        _ = form.update(cx, |form, cx| {
            set(form, value);
            cx.notify();
        });
    }
}

impl AddForm {
    fn render_start(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let choices =
            [(Start::Now, t("Now")), (Start::AtTime, t("At a time")), (Start::ByHand, t("By hand"))];
        let choices = choices.map(|(start, label)| (start, label.to_owned())).to_vec();
        choice_menu("start", choices, self.start, set(cx, |form, start| form.start = start))
    }
}

impl Render for AddForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let folder = self.folder.clone().unwrap_or_else(|| cx.global::<Settings>().folder());
        let hint = match self.found.as_slice() {
            [] => t("One address in a line. [01-12] stands for all numbers from 01 to 12.").to_owned(),
            [one] => {
                let url = parse_address(one).ok();
                url.map(|url| match video::is_video_page(&url) {
                    true => tf("1 video from {}", &[&url.host_str().unwrap_or_default()]),
                    false => tf("1 file: {}", &[&name::from_url(&url)]),
                })
                .unwrap_or_default()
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
            })
            // Nobody has one for a video that is put together here.
            .when(is_one && !self.found.iter().any(|address| is_video(address)), |this| {
                this.child(
                    field()
                        .label("SHA-256")
                        .child(Input::new(&self.sha256).id("sha256").aria_label("SHA-256")),
                )
            });
        let form = form.when(self.found.iter().any(|address| is_video(address)), |form| {
            let mut choices = vec![(Quality::Best, t("Best").to_owned())];
            choices.extend(
                [2160, 1440, 1080, 720, 480, 360]
                    .map(|height| (Quality::Height(height), format!("{height}p"))),
            );
            choices.push((Quality::Audio, t("Only the sound").to_owned()));
            let choose = set(cx, |form: &mut Self, quality| form.quality = quality);
            form.child(field().label(t("Quality")).child(h_flex().child(choice_menu(
                "quality",
                choices,
                self.quality,
                choose,
            ))))
        });
        let start = h_flex().gap_2().child(self.render_start(cx)).when(self.start == Start::AtTime, |this| {
            let hours = (0..24).map(|hour| (hour, format!("{hour:02}"))).collect();
            let minutes = (0..60).step_by(5).map(|minute| (minute, format!("{minute:02}"))).collect();
            let (hour, minute) = (self.minute / 60, self.minute % 60);
            this.child(choice_menu(
                "hour",
                hours,
                hour,
                set(cx, |form, hour| {
                    form.minute = hour * 60 + form.minute % 60;
                }),
            ))
            .child(":")
            .child(choice_menu(
                "minute",
                minutes,
                minute,
                set(cx, |form, minute| {
                    form.minute = form.minute / 60 * 60 + minute;
                }),
            ))
        });
        let form = form.child(field().label(t("Start")).child(start));
        let error = self.error.clone();
        let error = error.map(|error| {
            div().id("add-error").test_support().text_sm().text_color(cx.theme().danger).child(error)
        });
        v_flex().gap_4().child(form).children(error)
    }
}

#[cfg(test)]
mod tests {
    use super::is_for_downspout;

    #[test]
    fn only_what_can_be_downloaded_is_taken_from_the_clipboard() {
        for wanted in [
            "https://a.example/film.mkv",
            " https://a.example/part[01-12].rar\nhttps://a.example/a.zip?token=1 ",
            "https://www.youtube.com/watch?v=aqz-KE-bpKQ",
            "https://a.example/live/master.m3u8",
        ] {
            assert!(is_for_downspout(wanted), "{wanted}");
        }
        for other in [
            "https://a.example",
            "https://a.example/news/today",
            "https://a.example/index.html",
            "https://code.example/blob/main/README.md",
            "chrome://extensions",
            "main.rs",
            "a.example/a.zip",
            "look at https://a.example/a.zip",
            "https://a.example/a.zip https://a.example/news",
        ] {
            assert!(!is_for_downspout(other), "{other}");
        }
    }
}
