//! The window: a sidebar that narrows the list, the list, and the details of the selected download.

mod add_form;
mod details;
mod frame;
mod list;
pub mod menus;
mod parts;
mod settings;
mod sidebar;
#[cfg(test)]
mod tests;
mod workspace;

pub use workspace::Workspace;

pub fn init(cx: &mut gpui_kit::App) {
    menus::init(cx);
}
