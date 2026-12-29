//! The settings, in one dialog with its pages at the left. The list of shortcuts is one of them.

use std::time::Duration;

use gpui_kit::{
    component::{
        ActiveTheme as _, Selectable as _, Sizable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        kbd::Kbd,
        notification::Notification,
        scroll::ScrollableElement as _,
        switch::Switch,
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};

use super::{
    ending,
    menus::{LIST_CONTEXT, SHORTCUTS},
    parts,
};
use crate::{
    browser,
    engine::{Engine, video::helpers},
    format,
    language::{self, LANGUAGES, say, t, tf},
    platform, runtime,
    settings::{self, Settings},
};

/// The settings reach the running downloads through this.
pub struct Running(pub Engine);

impl Global for Running {}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Downloads,
    Speed,
    Browsers,
    Videos,
    Shortcuts,
}

impl Page {
    const ALL: [Self; 5] = [Self::Downloads, Self::Speed, Self::Browsers, Self::Videos, Self::Shortcuts];

    fn label(self) -> &'static str {
        match self {
            Self::Downloads => "Downloads",
            Self::Speed => "Speed and hours",
            Self::Browsers => "Browsers",
            Self::Videos => "Videos",
            Self::Shortcuts => "Shortcuts",
        }
    }
}

struct Connected {
    names: Vec<&'static str>,
    /// Those whose page for extensions a click can open.
    with_page: Vec<&'static str>,
    opened: Option<&'static str>,
    is_greeted: bool,
}

struct SettingsView {
    page: Page,
    /// What connecting the browsers gave.
    connected: Option<Result<Connected, String>>,
    helpers: [bool; 2],
    is_looking: bool,
    /// What looking for new versions gave.
    looked: Option<Result<bool, String>>,
}

/// Whether the programs for YouTube are there. Looked for when the settings open, and not each time they are drawn.
fn look_for_helpers() -> [bool; 2] {
    helpers::NAMES.map(|name| helpers::find(name).is_some())
}

pub fn open_settings(window: &mut Window, cx: &mut App) {
    open_page(Page::Downloads, window, cx);
}

pub fn open_browsers(window: &mut Window, cx: &mut App) {
    open_page(Page::Browsers, window, cx);
}

pub fn open_shortcuts(window: &mut Window, cx: &mut App) {
    open_page(Page::Shortcuts, window, cx);
}

fn open_page(page: Page, window: &mut Window, cx: &mut App) {
    // A second one would lie on top of the first.
    if window.has_active_dialog(cx) {
        return;
    }
    let view = cx.new(|_| SettingsView {
        page,
        connected: None,
        helpers: look_for_helpers(),
        is_looking: false,
        looked: None,
    });
    window.open_dialog(cx, move |dialog, _, _| dialog.title(t("Settings")).w(px(700.)).child(view.clone()));
}

impl SettingsView {
    /// Everything that can be done without the browser: only its own page can add an extension that is not from a store.
    fn connect_browsers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let work = runtime::spawn_blocking(cx, || {
            let folder = platform::data_folder();
            browser::forget_greeting(&folder);
            Ok((browser::unpack_extension(&folder)?, browser::connect(&folder)?, browser::with_page()))
        });
        cx.spawn_in(window, async move |view, cx| {
            let connected = work.await.map_err(|error| format!("{error:#}"));
            let is_waiting = view.update_in(cx, |view, window, cx| {
                cx.notify();
                let (folder, names, with_page) = match connected {
                    Ok(connected) => connected,
                    Err(error) => {
                        view.connected = Some(Err(error));
                        return false;
                    }
                };
                let is_waiting = !names.is_empty();
                let only = if let [only] = with_page[..] { Some(only) } else { None };
                view.connected = Some(Ok(Connected { names, with_page, opened: None, is_greeted: false }));
                if is_waiting {
                    change(|settings| settings.is_connected = true, window, cx);
                    match only {
                        Some(name) => view.open_page(name, cx),
                        None => {
                            cx.write_to_clipboard(ClipboardItem::new_string(browser::EXTENSIONS_PAGE.into()));
                            cx.reveal_path(&folder);
                        }
                    }
                }
                is_waiting
            });
            if !is_waiting.unwrap_or(false) {
                return;
            }
            // Ends with the settings, or when the extension is there.
            while !browser::was_greeted(&platform::data_folder()) {
                cx.background_executor().timer(Duration::from_millis(500)).await;
                if view.upgrade().is_none() {
                    return;
                }
            }
            _ = view.update(cx, |view, cx| {
                if let Some(Ok(connected)) = &mut view.connected {
                    connected.is_greeted = true;
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The page of the browser, and the folder that belongs on it in front.
    fn open_page(&mut self, name: &'static str, cx: &mut Context<Self>) {
        let work = runtime::spawn_blocking(cx, move || browser::open_page(name));
        cx.spawn(async move |view, cx| {
            let opened = work.await.map_err(|error| format!("{error:#}"));
            _ = view.update(cx, |view, cx| {
                match (opened, &mut view.connected) {
                    (Ok(()), Some(Ok(connected))) => {
                        connected.opened = Some(name);
                        cx.reveal_path(&platform::data_folder().join("extension"));
                    }
                    (Err(error), _) => view.connected = Some(Err(error)),
                    _ => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn renew_helpers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        (self.is_looking, self.looked) = (true, None);
        cx.notify();
        let handle = cx.global::<runtime::Runtime>().handle();
        let work = runtime::spawn_blocking(cx, move || handle.block_on(helpers::bring()));
        cx.spawn_in(window, async move |view, cx| {
            let looked = work.await.map_err(|error| format!("{error:#}"));
            _ = view.update(cx, |view, cx| {
                (view.is_looking, view.looked) = (false, Some(looked));
                view.helpers = look_for_helpers();
                cx.notify();
            });
        })
        .detach();
    }

    fn render_videos(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let muted = cx.theme().muted_foreground;
        let does = [t("Finds the files of a video on YouTube"), t("Runs the script of YouTube for it")];
        let rows = helpers::NAMES.into_iter().zip(does).zip(self.helpers).map(|((name, does), is_there)| {
            h_flex()
                .gap_3()
                .text_sm()
                .child(div().w(px(64.)).flex_shrink_0().child(name))
                .child(div().flex_1().min_w_0().text_color(muted).child(does))
                .child(if is_there { t("Found") } else { t("Missing") })
        });
        let renew = Button::new("renew-helpers")
            .outline()
            .small()
            .loading(self.is_looking)
            .label(t("Look for new versions"))
            .on_click(cx.listener(|view, _, window, cx| view.renew_helpers(window, cx)));
        let (color, text) = match &self.looked {
            None => (muted, "".into()),
            Some(Ok(true)) => (cx.theme().success, t("New versions are here").into()),
            Some(Ok(false)) => (muted, t("Everything is new").into()),
            Some(Err(error)) => (cx.theme().danger, say(error)),
        };
        v_flex()
            .gap_4()
            .py_2()
            .pr_3()
            .child(div().text_sm().child(
                t("Downspout loads videos by itself. Only YouTube needs help from two free programs of others. Downspout brings them from their makers and keeps them new."),
            ))
            .children(rows)
            .child(h_flex().gap_3().child(renew).child(div().flex_1().min_w_0().text_sm().text_color(color).child(text)))
            .child(div().text_xs().text_color(muted).child(
                t("Load only what you may: your own videos, free ones, or those whose owner and page allow it. The terms of YouTube forbid downloads that it does not offer itself."),
            ))
    }

    fn render_browsers(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let muted = cx.theme().muted_foreground;
        let step = |number: &'static str, text: String| {
            h_flex()
                .items_start()
                .gap_3()
                .text_sm()
                .child(div().flex_shrink_0().text_color(muted).child(number))
                .child(div().flex_1().min_w_0().child(text))
        };
        let connect = Button::new("connect-browsers")
            .primary()
            .small()
            .label(t("Connect my browsers"))
            .on_click(cx.listener(|view, _, window, cx| view.connect_browsers(window, cx)));
        let (text, color) = match &self.connected {
            None => (String::new(), muted),
            Some(Ok(connected)) if connected.names.is_empty() => {
                (t("No browser that Downspout knows was found.").into(), cx.theme().danger)
            }
            Some(Ok(connected)) if connected.is_greeted => (
                t("The extension is there. Downloads of the browser come here now.").into(),
                cx.theme().success,
            ),
            Some(Ok(_)) => (t("Waiting for the extension").into(), muted),
            Some(Err(error)) => (say(error), cx.theme().danger),
        };
        let result = div().id("connected").test_support().flex_1().text_sm().text_color(color).child(text);
        let known = self.connected.as_ref().and_then(|connected| connected.as_ref().ok());
        let pages = known.filter(|known| known.with_page.len() > 1).map(|known| {
            h_flex().gap_2().flex_wrap().children(known.with_page.iter().map(|&name| {
                Button::new(name)
                    .outline()
                    .small()
                    .label(tf("Open {}", &[&name]))
                    .on_click(cx.listener(move |view, _, _, cx| view.open_page(name, cx)))
            }))
        });
        let first = match known {
            Some(Connected { opened: Some(name), .. }) => {
                tf("Turn on developer mode at the top right of the page that is open in {}.", &[name])
            }
            Some(known) if known.with_page.len() > 1 => {
                t("Choose the browser above. On its page, turn on developer mode at the top right.").into()
            }
            _ if cfg!(target_os = "macos") => {
                t("The button opens the page for extensions. Turn on developer mode there, at the top right.").into()
            }
            _ => t("One time only: paste the copied address chrome://extensions into the browser and turn on developer mode there.").into(),
        };
        v_flex()
            .gap_4()
            .py_2()
            .pr_3()
            .child(h_flex().gap_3().child(connect).child(result))
            .children(pages)
            .child(step("1", first))
            .child(step("2", t("Drag the folder “extension” onto that page.").into()))
            .child(step(
                "3",
                t("From then on every download of the browser comes here by itself, and its downloads page opens this window. The button of the extension turns that off.").into(),
            ))
            .child(div().text_xs().text_color(muted).child(
                t("The extension passes on the address, the page and the cookies of the server, so that downloads behind a login work. Cookies stay in memory and are never saved in the list."),
            ))
    }
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let names = Page::ALL.map(|page| {
            Button::new(page.label())
                .ghost()
                .small()
                .w_full()
                .accessibility_label(t(page.label()))
                // A label of the button would stand in its middle.
                .child(div().w_full().child(t(page.label())))
                .selected(page == self.page)
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.page = page;
                    cx.notify();
                }))
        });
        let settings = cx.global::<Settings>().clone();
        let page = v_flex().flex_1().min_w_0().h_full().overflow_y_scrollbar().id(self.page.label());
        let page = match self.page {
            Page::Downloads => {
                let folder = settings.folder().display().to_string();
                let folder = h_flex()
                    .min_w_0()
                    .gap_2()
                    .child(
                        div()
                            .max_w(px(250.))
                            .truncate()
                            .text_color(cx.theme().muted_foreground)
                            .child(folder),
                    )
                    .child(
                        Button::new("settings-folder")
                            .outline()
                            .small()
                            .label(t("Choose…"))
                            .on_click(choose_folder),
                    );
                let sorts = switch("sorts", settings.sorts_into_folders, |settings, is_on| {
                    settings.sorts_into_folders = is_on;
                });
                page.child(row("Language", language_menu(&settings), cx))
                    .child(row("Folder", folder, cx))
                    .child(row("Sort into folders by kind", sorts, cx))
                    .child(row("Downloads at the same time", running_menu(&settings), cx))
                    .child(row("Connections for each", connections_menu(&settings), cx))
                    .child(div().py_2().text_xs().text_color(cx.theme().muted_foreground).child(
                        t("Automatic adds connections for as long as that makes a download faster. Some servers allow only a few, and Downspout then uses those."),
                    ))
            }
            Page::Speed => {
                let keeps = switch("keeps-hours", settings.keeps_hours, |settings, is_on| {
                    settings.keeps_hours = is_on;
                });
                let from = hour_menu("from", settings.from, |settings, minute| settings.from = minute);
                let until = hour_menu("until", settings.until, |settings, minute| settings.until = minute);
                page.child(row("Speed limit for all together", limit_menu(&settings), cx))
                    .child(row("Download only in some hours", keeps, cx))
                    .when(settings.keeps_hours, |page| {
                        page.child(row("From", from, cx)).child(row("Until", until, cx))
                    })
                    .child(row("When everything is finished", ending::menu(cx), cx))
                    .child(
                        div()
                            .py_2()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(t("This counts once and is not kept. You have a minute to stop it.")),
                    )
            }
            Page::Browsers => page.child(self.render_browsers(cx)),
            Page::Videos => page.child(self.render_videos(cx)),
            Page::Shortcuts => page.child(shortcuts(window)),
        };
        h_flex()
            .h(px(380.))
            .items_start()
            .gap_6()
            .child(v_flex().w(px(150.)).flex_shrink_0().gap_1().children(names))
            .child(page)
    }
}

fn row(name: &'static str, field: impl IntoElement, cx: &App) -> impl IntoElement {
    h_flex()
        .h_11()
        .justify_between()
        .border_b_1()
        .border_color(cx.theme().border)
        .text_sm()
        .child(t(name))
        .child(field)
}

/// Shows the change at once, tells the running downloads and writes it down.
pub(super) fn change(change: impl FnOnce(&mut Settings), window: &mut Window, cx: &mut App) {
    let mut settings = cx.global::<Settings>().clone();
    change(&mut settings);
    let saved = settings::save(&platform::data_folder(), &settings);
    cx.global::<Running>().0.set_rules(settings.rules());
    cx.set_global(settings);
    // They hold their words themselves.
    cx.set_menus(super::menus::menus());
    cx.refresh_windows();
    if let Err(error) = saved {
        window.push_notification(Notification::error(say(&format!("{error:#}"))), cx);
    }
}

fn choose_folder(_: &ClickEvent, window: &mut Window, cx: &mut App) {
    let options = PathPromptOptions { files: false, directories: true, multiple: false, prompt: None };
    let chosen = cx.prompt_for_paths(options);
    window
        .spawn(cx, async move |cx| {
            if let Ok(Ok(Some(paths))) = chosen.await {
                _ = cx.update(|window, cx| {
                    change(|settings| settings.folder = paths.into_iter().next(), window, cx);
                });
            }
        })
        .detach();
}

fn choice_menu<T: Copy + PartialEq + 'static>(
    id: &'static str,
    choices: Vec<(T, String)>,
    chosen: T,
    choose: fn(&mut Settings, T),
) -> impl IntoElement + use<T> {
    parts::choice_menu(id, choices, chosen, move |value, window, cx| {
        change(|settings| choose(settings, value), window, cx);
    })
}

fn language_menu(settings: &Settings) -> impl IntoElement + use<> {
    let known = LANGUAGES.iter().map(|(code, name)| (Some(*code), (*name).to_owned()));
    let choices = std::iter::once((None, t("Language of the system").to_owned())).chain(known).collect();
    let chosen =
        LANGUAGES.iter().map(|(code, _)| *code).find(|code| settings.language.as_deref() == Some(code));
    choice_menu("language", choices, chosen, |settings, code| {
        settings.language = code.map(str::to_owned);
        language::choose(code);
    })
}

fn running_menu(settings: &Settings) -> impl IntoElement + use<> {
    let choices = Settings::RUNNING.map(|count| (count, count.to_string())).to_vec();
    choice_menu("running", choices, settings.running, |settings, count| settings.running = count)
}

fn connections_menu(settings: &Settings) -> impl IntoElement + use<> {
    let choices = Settings::CONNECTIONS
        .map(|count| (count, count.map_or(t("Automatic").to_owned(), |count| count.to_string())))
        .to_vec();
    choice_menu("connections", choices, settings.connections, |settings, count| settings.connections = count)
}

fn limit_menu(settings: &Settings) -> impl IntoElement + use<> {
    let label = |tenths: u64| match tenths {
        0 => t("None").to_owned(),
        tenths => format::speed(tenths * 100_000),
    };
    let choices = Settings::LIMITS.map(|tenths| (tenths, label(tenths))).to_vec();
    choice_menu("limit", choices, settings.tenths_of_megabyte, |settings, tenths| {
        settings.tenths_of_megabyte = tenths;
    })
}

fn hour_menu(id: &'static str, minute: u16, choose: fn(&mut Settings, u16)) -> impl IntoElement + use<> {
    let choices = (0..24).map(|hour| (hour * 60, format!("{hour:02}:00"))).collect();
    choice_menu(id, choices, minute, choose)
}

fn switch(id: &'static str, is_on: bool, turn: fn(&mut Settings, bool)) -> impl IntoElement {
    Switch::new(id).small().checked(is_on).on_click(move |is_on, window, cx| {
        let is_on = *is_on;
        change(|settings| turn(settings, is_on), window, cx);
    })
}

/// Every shortcut as it is bound, so the list cannot be wrong.
fn shortcuts(window: &Window) -> impl IntoElement + use<> {
    let rows = SHORTCUTS.iter().map(|shortcut| {
        let action = (shortcut.action)();
        let find = |context| Kbd::binding_for_action(&*action, context, window);
        let keys = find(None).or_else(|| find(Some(LIST_CONTEXT)));
        h_flex().h_8().justify_between().text_sm().child(t(shortcut.name)).children(keys)
    });
    v_flex().pr_3().children(rows.collect::<Vec<_>>())
}
