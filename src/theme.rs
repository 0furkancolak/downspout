//! One calm, neutral black theme. The names on the left are the kit's.

use std::rc::Rc;

use gpui_kit::{
    App, Hsla,
    component::{Theme, ThemeMode, ThemeRegistry},
    rgb,
};

const THEME: &str = r##"{
  "name": "Downspout",
  "themes": [
    {
      "name": "Downspout",
      "mode": "dark",
      "font.size": 14,
      "radius": 0,
      "radius.lg": 0,
      "shadow": false,
      "colors": {
        "background": "#121212", "foreground": "#F2F2F2",
        "border": "#262626", "input.border": "#2E2E2E", "ring": "#8AB8F5",
        "muted.background": "#1A1A1A", "muted.foreground": "#9A9A9A",
        "primary.background": "#EDEDED", "primary.foreground": "#121212",
        "primary.hover.background": "#FFFFFF", "primary.active.background": "#D6D6D6",
        "secondary.background": "#1A1A1A", "secondary.foreground": "#F2F2F2",
        "secondary.hover.background": "#222222", "secondary.active.background": "#2A2A2A",
        "accent.background": "#242424", "accent.foreground": "#F2F2F2",
        "overlay": "#000000A6", "popover.background": "#181818", "popover.foreground": "#F2F2F2",
        "sidebar.background": "#121212", "sidebar.border": "#262626", "sidebar.foreground": "#F2F2F2",
        "title_bar.background": "#121212", "title_bar.border": "#262626",
        "list.active.background": "#242424", "list.active.border": "#242424", "list.hover.background": "#1B1B1B",
        "table.background": "#0C0C0C", "table.head.background": "#0C0C0C", "table.head.foreground": "#9A9A9A",
        "table.row.border": "#1A1A1A", "table.hover.background": "#151515",
        "table.active.background": "#242424", "table.active.border": "#8AB8F5",
        "selection.background": "#8AB8F540", "link": "#8AB8F5",
        "scrollbar.background": "#00000000",
        "scrollbar.thumb.background": "#FFFFFF26", "scrollbar.thumb.hover.background": "#FFFFFF40",
        "danger.background": "#F08C8C"
      }
    }
  ]
}"##;

pub fn init(cx: &mut App) {
    let registry = ThemeRegistry::global_mut(cx);
    registry.load_themes_from_str(THEME).expect("the bundled theme is valid");
    let downspout = Rc::clone(&registry.themes()["Downspout"]);
    Theme::update(cx, |theme| {
        theme.dark_theme = downspout;
        // The kit fades the usual highlight until it disappears on this background.
        theme.list.active_highlight = false;
    });
    Theme::change(ThemeMode::Dark, None, cx);
}

/// Behind the data, a step darker than the window.
pub fn well() -> Hsla {
    rgb(0x0C0C0C).into()
}

/// What waits or needs a look.
pub fn waiting() -> Hsla {
    rgb(0xDDBB82).into()
}

/// Counts, hints and headings that should not compete with names.
pub fn faint() -> Hsla {
    rgb(0x6E6E6E).into()
}
