//! What happens once everything is finished: nothing, or Downspout quits, or the computer sleeps or shuts down.
//!
//! It is not in the settings file. Whoever wants the computer off tonight does not want that every day.

use gpui_kit::{
    component::{WindowExt as _, notification::Notification},
    *,
};

use super::parts::choice_menu;
use crate::{
    language::{say, t},
    platform::Power,
    runtime,
};

/// Long enough to reach the mouse.
pub const SECONDS: u32 = 60;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Ending {
    #[default]
    Nothing,
    Quit,
    Power(Power),
}

impl Global for Ending {}

impl Ending {
    const ALL: [Self; 4] =
        [Self::Nothing, Self::Quit, Self::Power(Power::Sleep), Self::Power(Power::ShutDown)];

    pub fn label(self) -> &'static str {
        match self {
            Self::Nothing => "Do nothing",
            Self::Quit => "Quit Downspout",
            Self::Power(Power::Sleep) => "Put the computer to sleep",
            Self::Power(Power::ShutDown) => "Shut the computer down",
        }
    }

    /// With the seconds that are left.
    pub fn warning(self) -> &'static str {
        match self {
            Self::Nothing => "",
            Self::Quit => "Everything is finished. Downspout quits in {} s.",
            Self::Power(Power::Sleep) => "Everything is finished. The computer goes to sleep in {} s.",
            Self::Power(Power::ShutDown) => "Everything is finished. The computer shuts down in {} s.",
        }
    }
}

pub fn menu(cx: &App) -> impl IntoElement + use<> {
    let choices = Ending::ALL.map(|ending| (ending, t(ending.label()).to_owned())).to_vec();
    choice_menu("ending", choices, *cx.global::<Ending>(), choose)
}

pub fn choose(ending: Ending, window: &mut Window, cx: &mut App) {
    cx.set_global(ending);
    cx.refresh_windows();
    let Ending::Power(power) = ending else { return };
    let prepared = runtime::spawn_blocking(cx, move || power.prepare());
    window
        .spawn(cx, async move |cx| {
            if let Err(error) = prepared.await {
                _ = cx.update(|window, cx| {
                    cx.set_global(Ending::Nothing);
                    cx.refresh_windows();
                    window.push_notification(Notification::error(say(&format!("{error:#}"))), cx);
                });
            }
        })
        .detach();
}
