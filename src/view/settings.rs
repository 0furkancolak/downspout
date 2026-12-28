//! The settings, in one dialog with its pages at the left. The list of shortcuts is one of them.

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
    engine::{Engine, video::youtube},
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

struct SettingsView {
    page: Page,
    /// What connecting the browsers gave.
    connected: Option<Result<Vec<&'static str>, String>>,
    helpers: Helpers,
    is_installing: bool,
    install_error: Option<String>,
}

/// The programs that YouTube needs. Looked for when the settings open, and not each time they are drawn.
struct Helpers {
    found: [(&'static str, bool); 2],
    can_install: bool,
}

impl Helpers {
    fn look() -> Self {
        let found = ["yt-dlp", "deno"].map(|program| (program, youtube::find(program).is_some()));
        Self { found, can_install: youtube::installer().is_some() }
    }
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
        helpers: Helpers::look(),
        is_installing: false,
        install_error: None,
    });
    window.open_dialog(cx, move |dialog, _, _| dialog.title(t("Settings")).w(px(700.)).child(view.clone()));
}

impl SettingsView {
    /// Everything that can be done without the browser: only its own page can add an extension that is not from a store.
    fn connect_browsers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let work = runtime::spawn_blocking(cx, || {
            let folder = platform::data_folder();
            Ok((browser::unpack_extension(&folder)?, browser::connect(&folder)?))
        });
        cx.spawn_in(window, async move |view, cx| {
            let connected = work.await.map_err(|error| format!("{error:#}"));
            _ = view.update_in(cx, |view, window, cx| {
                if let Ok((folder, names)) = &connected
                    && !names.is_empty()
                {
                    cx.write_to_clipboard(ClipboardItem::new_string("chrome://extensions".into()));
                    cx.reveal_path(folder);
                    change(|settings| settings.is_connected = true, window, cx);
                }
                view.connected = Some(connected.map(|(_, names)| names));
                cx.notify();
            });
        })
        .detach();
    }

    fn install_helpers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        (self.is_installing, self.install_error) = (true, None);
        cx.notify();
        let work = runtime::spawn_blocking(cx, youtube::install);
        cx.spawn_in(window, async move |view, cx| {
            let result = work.await;
            _ = view.update(cx, |view, cx| {
                view.is_installing = false;
                view.install_error = result.err().map(|error| format!("{error:#}"));
                view.helpers = Helpers::look();
                cx.notify();
            });
        })
        .detach();
    }

    fn render_videos(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let muted = cx.theme().muted_foreground;
        let is_whole = self.helpers.found.iter().all(|(_, is_there)| *is_there);
        let does = ["yt-dlp", "deno"]
            .into_iter()
            .zip([t("Finds the files of a video on YouTube"), t("Runs the script of YouTube for it")]);
        let rows = does.zip(self.helpers.found).map(|((name, does), (_, is_there))| {
            h_flex()
                .gap_3()
                .text_sm()
                .child(div().w(px(64.)).flex_shrink_0().child(name))
                .child(div().flex_1().min_w_0().text_color(muted).child(does))
                .child(if is_there { t("Found") } else { t("Missing") })
        });
        let install = Button::new("install-helpers")
            .primary()
            .small()
            .loading(self.is_installing)
            .label(if self.is_installing {
                t("Installing…")
            } else {
                if is_whole { t("Look for a newer version") } else { t("Install what is missing") }
            })
            .on_click(cx.listener(|view, _, window, cx| view.install_helpers(window, cx)));
        let copy =
            Button::new("copy-command").outline().small().label(t("Copy the command")).on_click(
                |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(youtube::BY_HAND.into())),
            );
        let error = self
            .install_error
            .as_ref()
            .map(|error| div().text_sm().text_color(cx.theme().danger).child(say(error)));
        v_flex()
            .gap_4()
            .py_2()
            .pr_3()
            .child(div().text_sm().child(
                t("Downspout loads videos by itself. Only YouTube needs help: it changes how its videos are found again and again, and the free program yt-dlp follows that."),
            ))
            .children(rows)
            .child(
                    h_flex()
                        .gap_2()
                        .when(self.helpers.can_install, |buttons| buttons.child(install))
                        .child(copy),
                )
            .child(div().text_xs().text_color(muted).child(youtube::BY_HAND))
            .children(error)
            .child(div().text_xs().text_color(muted).child(
                t("Load only what you may: your own videos, free ones, or those whose owner and page allow it. The terms of YouTube forbid downloads that it does not offer itself."),
            ))
    }

    fn render_browsers(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let muted = cx.theme().muted_foreground;
        let step = |number: &'static str, text: &'static str| {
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
        let result = self.connected.as_ref().map(|connected| {
            let (text, color) = match connected {
                Ok(names) if names.is_empty() => {
                    (t("No browser that Downspout knows was found.").into(), cx.theme().danger)
                }
                Ok(names) => (
                    tf(
                        "Connected: {}. The folder of the extension is open, and its address is copied.",
                        &[&names.join(", ")],
                    ),
                    muted,
                ),
                Err(error) => (say(error), cx.theme().danger),
            };
            div().id("connected").test_support().text_sm().text_color(color).child(text)
        });
        v_flex()
            .gap_4()
            .py_2()
            .pr_3()
            .child(h_flex().child(connect))
            .children(result)
            .child(step(
                "1",
                t("One time only: paste the copied address chrome://extensions into the browser and turn on developer mode there."),
            ))
            .child(step("2", t("Drag the folder “extension” onto that page.")))
            .child(step(
                "3",
                t("From then on every download of the browser comes here by itself, and its downloads page opens this window. The button of the extension turns that off."),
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
