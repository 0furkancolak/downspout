//! The kit's default icons, the few others Downspout draws, and its mark.

use std::borrow::Cow;

use gpui_kit::{
    AssetSource, Result, SharedString,
    assets::{Assets, icon_assets},
};

pub const MARK: &str = "downspout/mark.svg";

icon_assets!(
    ExtraIcons,
    [
        Archive,
        CircleCheck,
        Clock,
        Download,
        Film,
        Image,
        Link,
        ListFilter,
        Music,
        Package,
        Pause,
        Play,
        Trash,
        X
    ]
);

pub struct DownspoutAssets;

impl AssetSource for DownspoutAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if path == MARK {
            return Ok(Some(Cow::Borrowed(include_bytes!("../brand/logo/mark.svg"))));
        }
        match ExtraIcons.load(path)? {
            Some(icon) => Ok(Some(icon)),
            None => Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        Assets.list(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A missing icon draws nothing and says nothing.
    #[test]
    fn every_icon_in_the_code_is_in_the_app() {
        let mut folders = vec![std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src")];
        let mut names = std::collections::BTreeSet::new();
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    folders.push(path);
                } else if path.extension().is_some_and(|extension| extension == "rs") {
                    let Ok(code) = std::fs::read_to_string(&path) else { continue };
                    for rest in code.split("IconName::").skip(1) {
                        let end = rest.find(|c: char| !c.is_ascii_alphanumeric()).unwrap_or(rest.len());
                        names.insert(rest[..end].to_owned());
                    }
                }
            }
        }
        names.retain(|name| name.starts_with(|c: char| c.is_ascii_uppercase()));
        assert!(names.contains("Pause"), "the search finds the icons");
        for name in names {
            let mut file = String::new();
            for c in name.chars() {
                if !file.is_empty() && (c.is_ascii_uppercase() || c.is_ascii_digit()) {
                    file.push('-');
                }
                file.push(c.to_ascii_lowercase());
            }
            let icon = DownspoutAssets.load(&format!("icons/{file}.svg"));
            assert!(matches!(icon, Ok(Some(_))), "add {name} to ExtraIcons");
        }
    }
}
