//! What a file is called. Servers and addresses are not trusted: a name never leaves the folder it is meant for.

use std::path::{Path, PathBuf};

use percent_encoding::percent_decode_str;
use serde::{Deserialize, Serialize};
use url::Url;

const FALLBACK: &str = "download";

/// Most file systems allow 255 bytes. The rest is for " (12)" and ".part".
const LONGEST: usize = 230;

/// What the file is until it is whole.
const PARTIAL: &str = "part";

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

/// The last part of the address that says something.
pub fn from_url(url: &Url) -> String {
    let last = url.path_segments().and_then(|mut parts| parts.rfind(|part| !part.is_empty()));
    let last = last.map(|part| percent_decode_str(part).decode_utf8_lossy().into_owned());
    sanitize(&last.unwrap_or_default())
}

/// From `Content-Disposition`. The form with `*` says its encoding and wins.
pub fn from_header(header: &str) -> Option<String> {
    let mut plain = None;
    for part in split_outside_quotes(header).into_iter().skip(1) {
        let Some((key, value)) = part.split_once('=') else { continue };
        let value = value.trim();
        match key.trim().to_ascii_lowercase().as_str() {
            "filename*" => {
                let mut pieces = value.splitn(3, '\'');
                let (Some(encoding), Some(_), Some(text)) = (pieces.next(), pieces.next(), pieces.next())
                else {
                    continue;
                };
                let bytes: Vec<u8> = percent_decode_str(text).collect();
                let name = match encoding.to_ascii_lowercase().as_str() {
                    // Every byte of Latin-1 is the character with the same number.
                    "iso-8859-1" => bytes.iter().map(|byte| char::from(*byte)).collect(),
                    _ => String::from_utf8_lossy(&bytes).into_owned(),
                };
                if !name.trim().is_empty() {
                    return Some(sanitize(&name));
                }
            }
            "filename" => plain = Some(unquote(value)).filter(|name| !name.trim().is_empty()),
            _ => {}
        }
    }
    // Browsers read escapes here too, although no standard says so.
    plain.map(|name| sanitize(&percent_decode_str(&name).decode_utf8().map_or(name.clone(), Into::into)))
}

fn split_outside_quotes(text: &str) -> Vec<&str> {
    let (mut parts, mut start) = (Vec::new(), 0);
    let (mut is_quoted, mut is_escaped) = (false, false);
    for (place, character) in text.char_indices() {
        match character {
            _ if is_escaped => is_escaped = false,
            '\\' if is_quoted => is_escaped = true,
            '"' => is_quoted = !is_quoted,
            ';' if !is_quoted => {
                parts.push(&text[start..place]);
                start = place + 1;
            }
            _ => {}
        }
    }
    parts.push(&text[start..]);
    parts
}

fn unquote(value: &str) -> String {
    let Some(inside) = value.strip_prefix('"').and_then(|rest| rest.strip_suffix('"')) else {
        return value.to_owned();
    };
    let mut name = String::new();
    let mut is_escaped = false;
    for character in inside.chars() {
        if character == '\\' && !is_escaped {
            is_escaped = true;
        } else {
            name.push(character);
            is_escaped = false;
        }
    }
    name
}

/// A name that every system can keep, and that is a name only, never a path.
pub fn sanitize(name: &str) -> String {
    let name = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let clean: String = name
        .chars()
        .filter(|character| !is_invisible(*character))
        .map(
            |character| {
                if matches!(character, ':' | '*' | '?' | '"' | '<' | '>' | '|') { '_' } else { character }
            },
        )
        .collect();
    // A dot at the start hides the file, and Windows drops dots and spaces at the end.
    let clean = clean.trim().trim_start_matches('.').trim_end_matches(['.', ' ']).trim_start();
    if clean.is_empty() {
        return FALLBACK.into();
    }
    let stem = clean.split('.').next().unwrap_or_default().trim_end().to_ascii_uppercase();
    let is_device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.ends_with(|last: char| last.is_ascii_digit());
    let clean = if is_device { format!("_{clean}") } else { clean.to_owned() };
    shorten(&clean, LONGEST)
}

/// Control characters, and those that turn the direction of the text: with them "exe.pdf" can be a program.
fn is_invisible(character: char) -> bool {
    character.is_control()
        || matches!(character, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
}

/// Shortens the stem and keeps the ending.
fn shorten(name: &str, longest: usize) -> String {
    if name.len() <= longest {
        return name.to_owned();
    }
    let (stem, ending) = split_ending(name);
    let mut end = longest.saturating_sub(ending.len());
    while !stem.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{ending}", &stem[..end])
}

/// The ending has its dot. "a.tar.gz" ends with ".tar.gz".
fn split_ending(name: &str) -> (&str, &str) {
    let Some(mut place) = name.rfind('.').filter(|place| *place > 0 && name.len() - place <= 16) else {
        return (name, "");
    };
    if name[..place].ends_with(".tar") && place > 4 {
        place -= 4;
    }
    name.split_at(place)
}

pub fn partial(file: &Path) -> PathBuf {
    let mut name = file.file_name().unwrap_or_default().to_owned();
    name.push(".");
    name.push(PARTIAL);
    file.with_file_name(name)
}

/// The name itself, or with the first number that is free: neither a file nor an unfinished one has it.
pub fn free_name(folder: &Path, name: &str, is_taken: impl Fn(&Path) -> bool) -> String {
    let (stem, ending) = split_ending(name);
    let names =
        std::iter::once(name.to_owned()).chain((1..).map(|number| format!("{stem} ({number}){ending}")));
    let mut free = names.filter(|name| !is_taken(&folder.join(name)));
    free.next().expect("numbers do not run out")
}

pub fn exists(file: &Path) -> bool {
    // A link that leads nowhere is there too.
    file.symlink_metadata().is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_never_leaves_its_folder() {
        for (given, expected) in [
            ("../../etc/passwd", "passwd"),
            (r"..\..\autoexec.bat", "autoexec.bat"),
            ("..", "download"),
            ("", "download"),
            (".bashrc", "bashrc"),
            ("report?.pdf", "report_.pdf"),
            ("photo\u{202e}gpj.exe", "photogpj.exe"),
            ("line\nbreak.txt", "linebreak.txt"),
            ("con.txt", "_con.txt"),
            ("COM1", "_COM1"),
            ("notes. . ", "notes"),
            ("Çalışma şöyle.pdf", "Çalışma şöyle.pdf"),
        ] {
            assert_eq!(sanitize(given), expected, "{given:?}");
        }
    }

    #[test]
    fn a_long_name_keeps_its_ending() {
        let name = sanitize(&format!("{}.tar.gz", "ş".repeat(300)));
        assert!(name.len() <= LONGEST && name.ends_with("ş.tar.gz"));
    }

    #[test]
    fn names_from_headers() {
        for (header, expected) in [
            ("attachment; filename=a.zip", Some("a.zip")),
            (r#"attachment; filename="a; b.zip""#, Some("a; b.zip")),
            (r#"attachment; filename="say \"hi\".txt""#, Some("say _hi_.txt")),
            (r#"attachment; filename="x.pdf"; filename*=UTF-8''%C3%A7ay.pdf"#, Some("çay.pdf")),
            ("attachment; filename*=iso-8859-1'en'%A3.txt", Some("£.txt")),
            ("attachment; filename=%C3%A7ay.pdf", Some("çay.pdf")),
            (r#"attachment; filename="../../x.sh""#, Some("x.sh")),
            ("attachment; filename*=UTF-8''..%2F..%2Fx.sh", Some("x.sh")),
            ("inline", None),
            (r#"attachment; filename="""#, None),
        ] {
            assert_eq!(from_header(header).as_deref(), expected, "{header}");
        }
    }

    #[test]
    fn names_from_addresses() {
        for (url, expected) in [
            ("https://a.example/files/My%20File.zip?token=1", "My File.zip"),
            ("https://a.example/files/", "files"),
            ("https://a.example", "download"),
            ("https://a.example/a%2F..%2Fb.txt", "b.txt"),
        ] {
            assert_eq!(from_url(&Url::parse(url).unwrap()), expected);
        }
    }

    #[test]
    fn a_taken_name_gets_a_number() {
        let taken = ["/d/a.tar.gz", "/d/a (1).tar.gz", "/d/b"].map(PathBuf::from);
        let free = |name| free_name(Path::new("/d"), name, |path| taken.iter().any(|taken| taken == path));
        assert_eq!(free("a.tar.gz"), "a (2).tar.gz");
        assert_eq!(free("b"), "b (1)");
        assert_eq!(free("c.txt"), "c.txt");
    }

    #[test]
    fn categories_follow_the_ending() {
        assert_eq!(Category::of("Film.MKV"), Category::Video);
        assert_eq!(Category::of("a.tar.gz"), Category::Archives);
        assert_eq!(Category::of("README"), Category::Other);
    }
}
