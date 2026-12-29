//! What a file is called, and what kind it is.

pub use downspout_engine::name::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Category {
    Video,
    Music,
    Pictures,
    Documents,
    Programs,
    Archives,
    Other,
}

impl Category {
    pub const ALL: [Self; 7] = [
        Self::Video,
        Self::Music,
        Self::Pictures,
        Self::Documents,
        Self::Programs,
        Self::Archives,
        Self::Other,
    ];

    /// Also the name of its folder, when downloads are sorted into folders.
    pub fn label(self) -> &'static str {
        match self {
            Self::Video => "Video",
            Self::Music => "Music",
            Self::Pictures => "Pictures",
            Self::Documents => "Documents",
            Self::Programs => "Programs",
            Self::Archives => "Archives",
            Self::Other => "Other",
        }
    }

    pub fn of(name: &str) -> Self {
        let ending = name.rsplit_once('.').map(|(_, ending)| ending.to_ascii_lowercase()).unwrap_or_default();
        match ending.as_str() {
            "mp4" | "mkv" | "mov" | "avi" | "webm" | "m4v" | "wmv" | "flv" | "mpg" | "mpeg" | "ts"
            | "3gp" => Self::Video,
            "mp3" | "flac" | "wav" | "m4a" | "aac" | "ogg" | "opus" | "wma" | "aiff" => Self::Music,
            "jpg" | "jpeg" | "png" | "gif" | "webp" | "svg" | "heic" | "avif" | "tif" | "tiff" | "bmp"
            | "raw" | "psd" => Self::Pictures,
            "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "odt" | "ods" | "odp" | "txt"
            | "md" | "rtf" | "csv" | "epub" | "mobi" | "json" | "xml" | "html" => Self::Documents,
            "dmg" | "pkg" | "exe" | "msi" | "msix" | "deb" | "rpm" | "appimage" | "apk" | "flatpak"
            | "snap" | "iso" | "img" => Self::Programs,
            "zip" | "tar" | "gz" | "tgz" | "bz2" | "xz" | "zst" | "7z" | "rar" | "jar" => Self::Archives,
            _ => Self::Other,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn categories_follow_the_ending() {
        assert_eq!(Category::of("Film.MKV"), Category::Video);
        assert_eq!(Category::of("a.tar.gz"), Category::Archives);
        assert_eq!(Category::of("README"), Category::Other);
    }
}
