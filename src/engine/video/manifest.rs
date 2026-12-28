//! The lists that say which pieces a video has: HLS (`.m3u8`) and DASH (`.mpd`). Only what is complete and not
//! protected is taken.

use anyhow::{Context as _, Result, bail, ensure};
use roxmltree::{Document, Node};
use url::Url;

pub const PROTECTED: &str = "The video has copy protection, so Downspout does not load it";
pub const LIVE: &str = "The stream is still running. Downspout loads it when it is over.";

/// A list with more is broken or made to do harm. At two seconds each this is more than two days.
const MOST_PIECES: usize = 100_000;

/// The code that makes AES-128 readable. The list names the address of its key for every player.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Key {
    pub url: Url,
    pub start: [u8; 16],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Piece {
    pub url: Url,
    /// The first and the last byte.
    pub range: Option<(u64, u64)>,
    pub key: Option<Key>,
    /// The clock starts anew here, as after an advertisement.
    pub breaks: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    /// Another list, which has the pieces.
    List(Url),
    Pieces(Vec<Piece>),
    /// One file, whose size nobody has said yet.
    File(Url),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    pub height: Option<u32>,
    /// Bits in a second, with the sound. Often the most that a list promises, so files get smaller.
    pub rate: u64,
    pub place: Place,
    /// None when the sound is in the same pieces, or when there is none.
    pub sound: Option<Place>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Manifest {
    /// The best first, and each height once.
    pub pictures: Vec<Picture>,
    pub sound: Option<Place>,
    pub seconds: Option<u64>,
    /// Set when the server wants to see this one again.
    pub user_agent: Option<String>,
}

pub fn rank(codecs: &str) -> u8 {
    // Every player knows the first. Without a word it usually is that.
    if codecs.is_empty() || codecs.contains("avc") { 1 } else { 0 }
}

/// Each height once: with the codec that most players know, and of those the best.
pub fn choose(mut found: Vec<(u8, Picture)>) -> Vec<Picture> {
    found.sort_by_key(|(rank, picture)| std::cmp::Reverse((picture.height, *rank, picture.rate)));
    let mut pictures: Vec<Picture> = found.into_iter().map(|(_, picture)| picture).collect();
    pictures.dedup_by_key(|picture| picture.height);
    pictures
}

// HLS

/// `NAME=value,OTHER="a, b"`
fn attribute<'a>(line: &'a str, wanted: &str) -> Option<&'a str> {
    let mut rest = line.split_once(':')?.1;
    while !rest.is_empty() {
        let (name, after) = rest.split_once('=')?;
        let (value, next) = match after.strip_prefix('"') {
            Some(quoted) => {
                let (value, next) = quoted.split_once('"')?;
                (value, next.trim_start_matches(','))
            }
            None => after.split_once(',').unwrap_or((after, "")),
        };
        if name.trim() == wanted {
            return Some(value);
        }
        rest = next;
    }
    None
}

pub fn is_hls(text: &str) -> bool {
    text.trim_start_matches('\u{feff}').trim_start().starts_with("#EXTM3U")
}

/// The list of qualities. A list of pieces stands for the only one.
pub fn read_hls(text: &str, base: &Url) -> Result<Manifest> {
    let lines = || text.lines().map(str::trim);
    if !lines().any(|line| line.starts_with("#EXT-X-STREAM-INF:")) {
        let (_, seconds) = read_hls_pieces(text, base)?;
        let picture = Picture { height: None, rate: 0, place: Place::List(base.clone()), sound: None };
        return Ok(Manifest {
            pictures: vec![picture],
            sound: None,
            seconds: Some(seconds as u64),
            user_agent: None,
        });
    }
    ensure!(!lines().any(|line| line.starts_with("#EXT-X-SESSION-KEY") && is_protected(line)), PROTECTED);
    // The first of a group unless another one is the default. Without an address the sound is in the pieces.
    let sound_of = |group: &str| -> Option<Place> {
        let is_mine = |line: &&str| {
            line.starts_with("#EXT-X-MEDIA:")
                && attribute(line, "TYPE") == Some("AUDIO")
                && attribute(line, "GROUP-ID") == Some(group)
        };
        let chosen = lines().filter(is_mine).find(|line| attribute(line, "DEFAULT") == Some("YES"));
        let line = chosen.or_else(|| lines().find(is_mine))?;
        Some(Place::List(base.join(attribute(line, "URI")?).ok()?))
    };
    let (mut found, mut sounds) = (Vec::new(), Vec::new());
    let mut all = lines();
    while let Some(line) = all.next() {
        if !line.starts_with("#EXT-X-STREAM-INF:") {
            continue;
        }
        let address = all.by_ref().find(|line| !line.is_empty() && !line.starts_with('#'));
        let Some(address) = address else { break };
        let place = Place::List(base.join(address).context("The list of the video cannot be read")?);
        let rate = attribute(line, "AVERAGE-BANDWIDTH").or_else(|| attribute(line, "BANDWIDTH"));
        let rate = rate.and_then(|rate| rate.parse().ok()).unwrap_or(0);
        let height = attribute(line, "RESOLUTION").and_then(|size| size.split_once('x')?.1.parse().ok());
        let codecs = attribute(line, "CODECS").unwrap_or_default();
        let sound = attribute(line, "AUDIO").and_then(sound_of);
        let has_picture = height.is_some()
            || codecs.is_empty()
            || ["avc", "hvc", "hev", "av01", "vp", "dvh"].iter().any(|codec| codecs.contains(codec));
        if has_picture {
            sounds.extend(sound.clone().map(|sound| (rate, sound)));
            found.push((rank(codecs), Picture { height, rate, place, sound }));
        } else {
            sounds.push((rate, place));
        }
    }
    let sound = sounds.into_iter().max_by_key(|(rate, _)| *rate).map(|(_, place)| place);
    Ok(Manifest { pictures: choose(found), sound, seconds: None, user_agent: None })
}

fn is_protected(line: &str) -> bool {
    let method = attribute(line, "METHOD").unwrap_or("NONE");
    let format = attribute(line, "KEYFORMAT").unwrap_or("identity");
    method != "NONE" && (method != "AES-128" || format != "identity")
}

/// `length@start`. Without a start it goes on where the last one ended.
fn byte_range(text: &str, last: &mut u64) -> Option<(u64, u64)> {
    let (length, start) = text.split_once('@').map_or((text, None), |(length, start)| (length, Some(start)));
    let start = start.map_or(Some(*last), |start| start.trim().parse().ok())?;
    let end = start.checked_add(length.trim().parse().ok()?)?;
    *last = end;
    (end > start).then(|| (start, end - 1))
}

/// The pieces in their order, those that explain the format included, and the seconds.
pub fn read_hls_pieces(text: &str, base: &Url) -> Result<(Vec<Piece>, f64)> {
    let broken = "The list of the video cannot be read";
    ensure!(is_hls(text), broken);
    let (mut pieces, mut seconds) = (Vec::new(), 0.);
    let (mut number, mut breaks, mut range, mut last) = (0_u128, false, None, 0);
    // The address, and the start if the list gives one. Otherwise it is the number of the piece.
    let mut key: Option<(Url, Option<[u8; 16]>)> = None;
    let mut is_over = false;
    for line in text.lines().map(str::trim) {
        let value = || line.split_once(':').map_or("", |(_, value)| value);
        if let Some(length) = line.strip_prefix("#EXTINF:") {
            let length: f64 = length.split(',').next().unwrap_or_default().trim().parse().unwrap_or(0.);
            seconds += if length.is_finite() { length.max(0.) } else { 0. };
        } else if line.starts_with("#EXT-X-MEDIA-SEQUENCE:") {
            number = value().trim().parse().unwrap_or(0);
        } else if line.starts_with("#EXT-X-BYTERANGE:") {
            range = Some(byte_range(value(), &mut last).context(broken)?);
        } else if line == "#EXT-X-DISCONTINUITY" {
            breaks = true;
        } else if line == "#EXT-X-ENDLIST" {
            is_over = true;
        } else if line.starts_with("#EXT-X-PLAYLIST-TYPE:") {
            is_over |= value().trim() == "VOD";
        } else if line.starts_with("#EXT-X-KEY:") {
            ensure!(!is_protected(line), PROTECTED);
            key = match attribute(line, "METHOD") {
                Some("AES-128") => {
                    let url = base.join(attribute(line, "URI").context(broken)?).context(broken)?;
                    let start = attribute(line, "IV").map(|start| {
                        let digits = start.trim_start_matches("0x").trim_start_matches("0X");
                        u128::from_str_radix(digits, 16).map(u128::to_be_bytes)
                    });
                    Some((url, start.transpose().context(broken)?))
                }
                _ => None,
            };
        } else if line.starts_with("#EXT-X-MAP:") {
            let url = base.join(attribute(line, "URI").context(broken)?).context(broken)?;
            let mut nothing = 0;
            let range =
                attribute(line, "BYTERANGE").map(|range| byte_range(range, &mut nothing).context(broken));
            let key = key.clone().map(|(url, start)| Key { url, start: start.unwrap_or_default() });
            pieces.push(Piece { url, range: range.transpose()?, key, breaks: false });
        } else if !line.is_empty() && !line.starts_with('#') {
            let key = key.clone();
            let key = key.map(|(url, start)| Key { url, start: start.unwrap_or(number.to_be_bytes()) });
            let url = base.join(line).context(broken)?;
            pieces.push(Piece { url, range: range.take(), key, breaks: std::mem::take(&mut breaks) });
            number += 1;
            ensure!(pieces.len() <= MOST_PIECES, broken);
        }
    }
    ensure!(is_over, LIVE);
    ensure!(!pieces.is_empty(), broken);
    Ok((pieces, seconds))
}

// DASH

pub fn is_dash(text: &str) -> bool {
    text.get(..2000.min(text.len())).unwrap_or(text).contains("<MPD")
}

fn child<'a, 'input>(node: Node<'a, 'input>, name: &str) -> Option<Node<'a, 'input>> {
    node.children().find(|child| child.tag_name().name() == name)
}

fn number(node: Node, name: &str) -> Option<u64> {
    node.attribute(name)?.parse().ok()
}

/// `PT1H2M3.5S`
fn duration(text: &str) -> Option<f64> {
    let mut seconds = 0.;
    let mut digits = String::new();
    let (days, time) = text.strip_prefix('P')?.split_once('T')?;
    if let Some(days) = days.strip_suffix('D') {
        seconds += days.parse::<f64>().ok()? * 86400.;
    }
    for character in time.chars() {
        let unit = match character {
            'H' => 3600.,
            'M' => 60.,
            'S' => 1.,
            _ => {
                digits.push(character);
                continue;
            }
        };
        seconds += digits.parse::<f64>().ok()? * unit;
        digits.clear();
    }
    seconds.is_finite().then_some(seconds)
}

/// `$Number%05d$` and the others that a template can have.
fn fill(template: &str, id: &str, rate: &str, number: u64, time: u64) -> Option<String> {
    let mut filled = String::new();
    for (index, part) in template.split('$').enumerate() {
        if index % 2 == 0 {
            filled += part;
            continue;
        }
        let (name, format) = part.split_once('%').unwrap_or((part, ""));
        let width: usize = format.trim_end_matches('d').parse().unwrap_or(0);
        ensure_width(width)?;
        match name {
            "" => filled.push('$'),
            "RepresentationID" => filled += id,
            "Bandwidth" => filled += &format!("{:0>width$}", rate),
            "Number" => filled += &format!("{number:0width$}"),
            "Time" => filled += &format!("{time:0width$}"),
            _ => return None,
        }
    }
    Some(filled)
}

fn ensure_width(width: usize) -> Option<()> {
    (width <= 32).then_some(())
}

pub fn read_dash(text: &str, base: &Url) -> Result<Manifest> {
    let broken = "The list of the video cannot be read";
    let document = Document::parse(text).context(broken)?;
    let root = document.root_element();
    ensure!(root.attribute("type") != Some("dynamic"), LIVE);
    let seconds = root.attribute("mediaPresentationDuration").and_then(duration);
    let periods: Vec<Node> = root.children().filter(|node| node.tag_name().name() == "Period").collect();
    // shortcut: several periods are mostly advertisements between parts of a film. Joining them needs the same
    // formats in each, so for now they are refused. Add it when somebody meets one.
    ensure!(periods.len() == 1, "The video has several sections, which Downspout cannot join yet");
    let period = periods[0];
    let below = |base: &Url, node: Node| -> Result<Url> {
        match child(node, "BaseURL").and_then(|node| node.text()) {
            Some(text) => base.join(text.trim()).context(broken),
            None => Ok(base.clone()),
        }
    };
    let base = below(&below(base, root)?, period)?;
    let length = period.attribute("duration").and_then(duration).or(seconds);

    let (mut found, mut sounds) = (Vec::new(), Vec::new());
    let mut is_protected = false;
    for set in period.children().filter(|node| node.tag_name().name() == "AdaptationSet") {
        let set_base = below(&base, set)?;
        for representation in set.children().filter(|node| node.tag_name().name() == "Representation") {
            let of = |name: &str| representation.attribute(name).or_else(|| set.attribute(name));
            let (kind, codecs) = (of("mimeType").unwrap_or_default(), of("codecs").unwrap_or_default());
            // Pieces of WebM cannot be put into an MP4 just like that, and nearly every page has both.
            if !kind.ends_with("/mp4") {
                continue;
            }
            if child(set, "ContentProtection").or(child(representation, "ContentProtection")).is_some() {
                is_protected = true;
                continue;
            }
            let place_base = below(&set_base, representation)?;
            let place = read_place(&place_base, period, set, representation, length).context(broken)?;
            let rate = number(representation, "bandwidth").unwrap_or(0);
            if kind.starts_with("video") {
                let height = of("height").and_then(|height| height.parse().ok());
                found.push((rank(codecs), Picture { height, rate, place, sound: None }));
            } else if kind.starts_with("audio") {
                // The one with the usual codec, and of those the best.
                sounds.push(((codecs.is_empty() || codecs.starts_with("mp4a"), rate), place));
            }
        }
    }
    if found.is_empty() && sounds.is_empty() {
        bail!(if is_protected {
            PROTECTED
        } else {
            "The video is only there in formats that Downspout cannot join"
        });
    }
    let best = sounds.into_iter().max_by_key(|(rank, _)| *rank);
    for (_, picture) in &mut found {
        picture.sound = best.as_ref().map(|(_, place)| place.clone());
        picture.rate += best.as_ref().map_or(0, |((_, rate), _)| *rate);
    }
    let sound = best.map(|(_, place)| place);
    Ok(Manifest {
        pictures: choose(found),
        sound,
        seconds: length.map(|seconds| seconds as u64),
        user_agent: None,
    })
}

fn read_place(
    base: &Url,
    period: Node,
    set: Node,
    representation: Node,
    length: Option<f64>,
) -> Option<Place> {
    let piece = |url: Url, range| Piece { url, range, key: None, breaks: false };
    let range = |text: &str| -> Option<(u64, u64)> {
        let (first, last) = text.split_once('-')?;
        Some((first.parse().ok()?, last.parse().ok()?))
    };
    // What the smaller one does not say, the larger one does.
    let levels = [representation, set, period];
    if let Some(list) = levels.iter().find_map(|node| child(*node, "SegmentList")) {
        let mut pieces = Vec::new();
        let first = child(list, "Initialization");
        let of = |node: Node, address: &str, bytes: &str| -> Option<Piece> {
            let url = node.attribute(address).map_or(Some(base.clone()), |url| base.join(url).ok())?;
            Some(piece(url, node.attribute(bytes).map(range).map_or(Some(None), |range| range.map(Some))?))
        };
        pieces.extend(
            first.map(|first| of(first, "sourceURL", "range")).map_or(Some(None), |one| one.map(Some))?,
        );
        for segment in list.children().filter(|node| node.tag_name().name() == "SegmentURL") {
            pieces.push(of(segment, "media", "mediaRange")?);
        }
        return (pieces.len() <= MOST_PIECES).then_some(Place::Pieces(pieces));
    }
    let templates: Vec<Node> = levels.iter().filter_map(|node| child(*node, "SegmentTemplate")).collect();
    if templates.is_empty() {
        return Some(Place::File(base.clone()));
    }
    let of = |name: &str| templates.iter().find_map(|node| node.attribute(name));
    let count = |name: &str| of(name).and_then(|text| text.parse::<u64>().ok());
    let id = representation.attribute("id").unwrap_or_default();
    let rate = representation.attribute("bandwidth").unwrap_or_default();
    let media = of("media")?;
    let scale = count("timescale").unwrap_or(1).max(1);
    let first = count("startNumber").unwrap_or(1);
    let offset = count("presentationTimeOffset").unwrap_or(0);
    let mut pieces = Vec::new();
    if let Some(start) = of("initialization") {
        pieces.push(piece(base.join(&fill(start, id, rate, 0, 0)?).ok()?, None));
    }
    let end = offset + (length.unwrap_or(0.) * scale as f64) as u64;
    let mut add = |time: u64| -> Option<()> {
        let number = first + pieces.len() as u64 - u64::from(of("initialization").is_some());
        pieces.push(piece(base.join(&fill(media, id, rate, number, time)?).ok()?, None));
        (pieces.len() <= MOST_PIECES).then_some(())
    };
    match templates.iter().find_map(|node| child(*node, "SegmentTimeline")) {
        Some(timeline) => {
            let mut time = 0;
            let entries: Vec<Node> =
                timeline.children().filter(|node| node.tag_name().name() == "S").collect();
            for (index, entry) in entries.iter().enumerate() {
                time = number(*entry, "t").unwrap_or(time);
                let step = number(*entry, "d").filter(|step| *step > 0)?;
                let repeats = match entry.attribute("r").unwrap_or("0").parse::<i64>().ok()? {
                    // Until the next one begins, or until the end.
                    ..0 => {
                        let until = entries.get(index + 1).and_then(|next| number(*next, "t")).unwrap_or(end);
                        until.saturating_sub(time).div_ceil(step)
                    }
                    more => more as u64 + 1,
                };
                for _ in 0..repeats {
                    add(time)?;
                    time += step;
                }
            }
        }
        None => {
            let step = count("duration").filter(|step| *step > 0)?;
            for index in 0..(length? * scale as f64 / step as f64).ceil() as u64 {
                add(offset + index * step)?;
            }
        }
    }
    Some(Place::Pieces(pieces))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> Url {
        Url::parse("https://a.example/films/one/main.m3u8?token=1").unwrap()
    }

    #[test]
    fn qualities_come_with_their_sound() {
        let text = "#EXTM3U\n#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"X, y\",URI=\"other.m3u8\"\n\
            #EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",DEFAULT=YES,URI=\"sound.m3u8\"\n\
            #EXT-X-STREAM-INF:BANDWIDTH=800,RESOLUTION=640x360,CODECS=\"avc1.4d,mp4a.40.2\",AUDIO=\"a\"\nlow.m3u8\n\
            #EXT-X-STREAM-INF:BANDWIDTH=9000,RESOLUTION=1920x1080,CODECS=\"hvc1.1\"\nnew.m3u8\n\
            #EXT-X-STREAM-INF:BANDWIDTH=5000,RESOLUTION=1920x1080,CODECS=\"avc1.64\",AUDIO=\"a\"\n/high.m3u8\n\
            #EXT-X-STREAM-INF:BANDWIDTH=64,CODECS=\"mp4a.40.2\"\nonly.m3u8\n";
        let manifest = read_hls(text, &base()).unwrap();
        let list = |url: &str| Place::List(Url::parse(url).unwrap());
        assert_eq!(
            manifest.pictures.iter().map(|one| one.height).collect::<Vec<_>>(),
            [Some(1080), Some(360)]
        );
        assert_eq!(manifest.pictures[0].place, list("https://a.example/high.m3u8"));
        assert_eq!(manifest.pictures[0].sound, Some(list("https://a.example/films/one/sound.m3u8")));
        assert_eq!(manifest.sound, manifest.pictures[0].sound);
    }

    #[test]
    fn pieces_know_their_bytes_and_keys() {
        let text = "#EXTM3U\n#EXT-X-MEDIA-SEQUENCE:7\n#EXT-X-MAP:URI=\"init.mp4\",BYTERANGE=\"100@0\"\n#EXTINF:4.5,\n\
            #EXT-X-BYTERANGE:50@100\nall.mp4\n#EXT-X-KEY:METHOD=AES-128,URI=\"key\"\n#EXTINF:4,\n\
            #EXT-X-BYTERANGE:50\nall.mp4\n#EXT-X-DISCONTINUITY\n#EXT-X-KEY:METHOD=NONE\n#EXTINF:1,\nlast.mp4\n#EXT-X-ENDLIST";
        let (pieces, seconds) = read_hls_pieces(text, &base()).unwrap();
        let ranges: Vec<_> = pieces.iter().map(|piece| piece.range).collect();
        assert_eq!(ranges, [Some((0, 99)), Some((100, 149)), Some((150, 199)), None]);
        assert_eq!(pieces[2].key.as_ref().unwrap().start, 8_u128.to_be_bytes());
        assert!(pieces[1].key.is_none() && pieces[3].key.is_none() && pieces[3].breaks);
        assert_eq!(seconds, 9.5);
    }

    #[test]
    fn what_is_protected_or_running_is_refused() {
        for key in ["METHOD=SAMPLE-AES,URI=\"x\"", "METHOD=AES-128,KEYFORMAT=\"com.widevine\",URI=\"x\""] {
            let text = format!("#EXTM3U\n#EXT-X-KEY:{key}\n#EXTINF:1,\na.ts\n#EXT-X-ENDLIST");
            assert_eq!(read_hls_pieces(&text, &base()).unwrap_err().to_string(), PROTECTED);
        }
        assert_eq!(read_hls_pieces("#EXTM3U\n#EXTINF:1,\na.ts", &base()).unwrap_err().to_string(), LIVE);
    }

    fn dash(inside: &str) -> Result<Manifest> {
        let text = format!(
            "<?xml version=\"1.0\"?><MPD xmlns=\"urn:mpeg:dash:schema:mpd:2011\" mediaPresentationDuration=\"PT0M9.5S\">\
             <Period>{inside}</Period></MPD>"
        );
        assert!(is_dash(&text));
        read_dash(&text, &base())
    }

    #[test]
    fn templates_give_the_addresses() {
        let manifest = dash(
            "<AdaptationSet mimeType=\"video/mp4\"><SegmentTemplate timescale=\"10\" duration=\"40\" startNumber=\"3\" \
             initialization=\"$RepresentationID$/i.mp4\" media=\"$RepresentationID$/$Number%03d$.m4s\"/>\
             <Representation id=\"v\" bandwidth=\"9\" height=\"720\"/></AdaptationSet>\
             <AdaptationSet mimeType=\"audio/mp4\"><Representation id=\"a\" bandwidth=\"1\"><SegmentTemplate \
             media=\"a-$Time$.m4s\"><SegmentTimeline><S t=\"5\" d=\"2\" r=\"1\"/><S d=\"3\"/></SegmentTimeline>\
             </SegmentTemplate></Representation></AdaptationSet>",
        )
        .unwrap();
        let addresses = |place: &Place| match place {
            Place::Pieces(pieces) => {
                pieces.iter().map(|piece| piece.url.path().replace("/films/one/", "")).collect::<Vec<_>>()
            }
            _ => panic!("{place:?}"),
        };
        assert_eq!(
            addresses(&manifest.pictures[0].place),
            ["v/i.mp4", "v/003.m4s", "v/004.m4s", "v/005.m4s"]
        );
        assert_eq!(addresses(manifest.sound.as_ref().unwrap()), ["a-5.m4s", "a-7.m4s", "a-9.m4s"]);
        assert_eq!((manifest.pictures[0].rate, manifest.seconds), (10, Some(9)));
    }

    #[test]
    fn a_whole_file_and_protection_are_seen() {
        let set = |inside: &str| {
            format!(
                "<AdaptationSet mimeType=\"video/mp4\">{inside}<Representation height=\"9\"><BaseURL>v.mp4</BaseURL>\
                 <SegmentBase indexRange=\"1-2\"/></Representation></AdaptationSet>"
            )
        };
        let manifest = dash(&set("")).unwrap();
        assert!(matches!(&manifest.pictures[0].place, Place::File(url) if url.path().ends_with("/v.mp4")));
        assert_eq!(dash(&set("<ContentProtection/>")).unwrap_err().to_string(), PROTECTED);
    }
}
