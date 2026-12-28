//! Reads MPEG transport streams, as older HLS sends them: packets of 188 bytes with H.264 and AAC in them. Also bare
//! AAC, which some send for the sound alone.

use anyhow::{Context as _, Result, bail, ensure};

use super::join::{Chunk, Kind, Pieces, Reader, Sample, Track, atom};

const PACKET: usize = 188;

/// Steps in a second of its clock, which starts at zero again after 33 bits.
const CLOCK: u32 = 90_000;
const TURN: i64 = 1 << 33;

const DAMAGED: &str = "The video is damaged";
pub const UNKNOWN: &str = "The video is only there in formats that Downspout cannot join";

const RATES: [u32; 13] =
    [96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000, 7350];

/// Each frame of AAC has so many moments of sound.
const FRAME: u32 = 1024;

#[derive(Default)]
struct Stream {
    kind: Option<Kind>,
    number: u16,
    /// What has come of the unit that is not whole yet.
    unit: Vec<u8>,
    is_key: bool,
    /// The place in the list of tracks.
    track: Option<usize>,
    samples: Vec<Sample>,
    data: Vec<u8>,
    /// For sound: the moment of the next frame, and the start of one that goes on in the next unit.
    next: Option<i64>,
    rest: Vec<u8>,
    /// For the picture: how it is described, which has to come first.
    sets: Option<(Vec<u8>, Vec<u8>)>,
}

pub struct Packets {
    pieces: Pieces,
    piece: usize,
    streams: Vec<Stream>,
    tracks: Vec<Track>,
    /// The last moment that was read, to see when the clock starts again.
    last: Option<i64>,
}

impl Packets {
    pub fn new(pieces: Pieces) -> Self {
        Self { pieces, piece: 0, streams: Vec::new(), tracks: Vec::new(), last: None }
    }

    /// Fourteen bits here, fifteen there: the way a unit writes its moments.
    fn moment(&mut self, bytes: &[u8]) -> i64 {
        let raw = i64::from(bytes[0] >> 1 & 7) << 30
            | i64::from(bytes[1]) << 22
            | i64::from(bytes[2] >> 1) << 15
            | i64::from(bytes[3]) << 7
            | i64::from(bytes[4] >> 1);
        // The turn that is nearest to the last one.
        let last = self.last.unwrap_or(raw);
        let time = raw + (last - raw + TURN / 2).div_euclid(TURN) * TURN;
        self.last = Some(time);
        time
    }

    fn read_packets(&mut self, data: &[u8]) -> Result<()> {
        let mut table = None;
        for packet in data.as_chunks::<PACKET>().0 {
            // One without the mark is filling or broken. The rest may still be good.
            if packet[0] != 0x47 {
                continue;
            }
            let begins = packet[1] & 0x40 != 0;
            let number = u16::from(packet[1] & 0x1F) << 8 | u16::from(packet[2]);
            ensure!(packet[3] & 0xC0 == 0, "The video has copy protection, so Downspout does not load it");
            let (mut start, mut is_key) = (4, false);
            if packet[3] & 0x20 != 0 {
                is_key = packet[4] > 0 && packet[5] & 0x40 != 0;
                start += 1 + usize::from(packet[4]);
            }
            if packet[3] & 0x10 == 0 || start >= PACKET {
                continue;
            }
            let inside = &packet[start..];
            if number == 0 && begins {
                // The first program. Streams for browsers have only one.
                let section = section(inside)?;
                let programs = section.get(8..section.len().saturating_sub(4)).unwrap_or_default();
                let first = programs.as_chunks::<4>().0.iter().find(|program| program[..2] != [0, 0]);
                table =
                    first.map(|program| u16::from(program[2] & 0x1F) << 8 | u16::from(program[3])).or(table);
            } else if Some(number) == table && begins {
                self.read_table(section(inside)?)?;
            } else if let Some(index) = self.streams.iter().position(|stream| stream.number == number) {
                if begins {
                    self.finish(index)?;
                    self.streams[index].is_key = is_key;
                }
                let stream = &mut self.streams[index];
                // Without its beginning a unit is useless.
                if begins || !stream.unit.is_empty() {
                    stream.unit.extend(inside);
                }
            }
        }
        for index in 0..self.streams.len() {
            self.finish(index)?;
        }
        Ok(())
    }

    fn read_table(&mut self, section: &[u8]) -> Result<()> {
        let skipped = usize::from(section.get(10).context(DAMAGED)? & 0x0F) << 8 | usize::from(section[11]);
        let mut rest = section.get(12 + skipped..section.len() - 4).context(DAMAGED)?;
        while let [code, high, low, more_high, more_low, ..] = *rest {
            let number = u16::from(high & 0x1F) << 8 | u16::from(low);
            let kind = match code {
                0x1B => Some(Kind::Picture),
                0x0F => Some(Kind::Sound),
                // HEVC, MP3, AC-3 and others: the pieces are kept as they are instead.
                0x01..=0x04 | 0x10 | 0x11 | 0x24 | 0x42 | 0x80 | 0x81 | 0x87 => bail!(UNKNOWN),
                0xCF | 0xDB => bail!("The video has copy protection, so Downspout does not load it"),
                _ => None,
            };
            if let Some(kind) = kind
                && !self.streams.iter().any(|stream| stream.number == number)
            {
                // Another program may number them anew after a break. It is the same picture all the same.
                match self.streams.iter_mut().find(|stream| stream.kind == Some(kind)) {
                    Some(stream) => stream.number = number,
                    None => self.streams.push(Stream { kind: Some(kind), number, ..Stream::default() }),
                }
            }
            let more = usize::from(more_high & 0x0F) << 8 | usize::from(more_low);
            rest = rest.get(5 + more..).unwrap_or_default();
        }
        Ok(())
    }

    /// Reads the unit that is whole now.
    fn finish(&mut self, index: usize) -> Result<()> {
        let unit = std::mem::take(&mut self.streams[index].unit);
        if unit.is_empty() {
            return Ok(());
        }
        let is_unit = unit.len() >= 9 && unit[..3] == [0, 0, 1];
        ensure!(is_unit, DAMAGED);
        let begin = 9 + usize::from(unit[8]);
        let mut inside = unit.get(begin..).context(DAMAGED)?;
        let length = usize::from(u16::from_be_bytes([unit[4], unit[5]]));
        // The length counts from behind itself. Zero is open.
        if length > 0 && length + 6 >= begin {
            inside = inside.get(..length + 6 - begin).unwrap_or(inside);
        }
        let shown = (unit[7] & 0x80 != 0 && unit.len() >= 14).then(|| self.moment(&unit[9..14]));
        let decoded =
            (unit[7] & 0xC0 == 0xC0 && unit.len() >= 19).then(|| self.moment(&unit[14..19])).or(shown);
        match self.streams[index].kind {
            Some(Kind::Picture) => self.read_picture(index, inside, shown.zip(decoded)),
            _ => self.read_sound(index, inside, shown),
        }
    }

    fn read_picture(&mut self, index: usize, data: &[u8], times: Option<(i64, i64)>) -> Result<()> {
        let stream = &mut self.streams[index];
        let (mut frame, mut is_key) = (Vec::new(), stream.is_key);
        let (mut first, mut second) = (None, None);
        for part in split(data) {
            let Some(code) = part.first() else { continue };
            match code & 31 {
                // Marks where a frame begins and what fills space are of no use in an MP4.
                9 | 12 => continue,
                5 => is_key = true,
                7 => first = Some(part),
                8 => second = second.or(Some(part)),
                _ => {}
            }
            frame.extend((part.len() as u32).to_be_bytes());
            frame.extend(part);
        }
        if stream.sets.is_none()
            && let (Some(first), Some(second)) = (first, second)
        {
            let (width, height) = size_of_picture(first).context(DAMAGED)?;
            stream.sets = Some((first.to_vec(), second.to_vec()));
            stream.track = Some(self.tracks.len());
            self.tracks.push(Track {
                kind: Kind::Picture,
                scale: CLOCK,
                description: describe_picture(first, second, width, height)?,
                width,
                height,
                skipped: 0,
            });
        }
        // What comes before the description cannot be shown.
        if stream.track.is_none() || frame.is_empty() {
            return Ok(());
        }
        match times {
            Some((shown, decoded)) => {
                if let Some(last) = stream.samples.last_mut() {
                    last.length = (decoded - last.time).clamp(1, i64::from(CLOCK) * 10) as u32;
                }
                let length = stream.samples.last().map_or(CLOCK / 25, |last| last.length);
                let delay = (shown - decoded).clamp(i32::MIN.into(), i32::MAX.into()) as i32;
                let size = frame.len() as u32;
                stream.samples.push(Sample { size, time: decoded, length, delay, is_key });
            }
            // Without a moment it belongs to the frame before.
            None => match stream.samples.last_mut() {
                Some(last) => last.size += frame.len() as u32,
                None => return Ok(()),
            },
        }
        stream.data.extend(frame);
        Ok(())
    }

    fn read_sound(&mut self, index: usize, data: &[u8], shown: Option<i64>) -> Result<()> {
        let stream = &mut self.streams[index];
        let mut data = [std::mem::take(&mut stream.rest), data.to_vec()].concat();
        let mut place = 0;
        while let Some(head) = data.get(place..place + 7) {
            if head[0] != 0xFF || head[1] & 0xF6 != 0xF0 {
                place += 1;
                continue;
            }
            let size = usize::from(head[3] & 3) << 11 | usize::from(head[4]) << 3 | usize::from(head[5] >> 5);
            let begin = if head[1] & 1 == 0 { 9 } else { 7 };
            if size <= begin {
                place += 1;
                continue;
            }
            let Some(frame) = data.get(place + begin..place + size) else { break };
            let rate = *RATES.get(usize::from(head[2] >> 2 & 15)).context(DAMAGED)?;
            if stream.track.is_none() {
                let channels = (head[2] & 1) << 2 | head[3] >> 6;
                ensure!(channels > 0, UNKNOWN);
                // The profile, the rate and the channels, as a decoder wants them.
                let config = u16::from(head[2] >> 6) + 1;
                let config = config << 11 | u16::from(head[2] >> 2 & 15) << 7 | u16::from(channels) << 3;
                stream.track = Some(self.tracks.len());
                self.tracks.push(Track {
                    kind: Kind::Sound,
                    scale: rate,
                    description: describe_sound(config, rate, channels),
                    width: 0,
                    height: 0,
                    skipped: 0,
                });
            }
            let rate = self.tracks[stream.track.unwrap()].scale;
            // The frames follow each other without a gap, and the moments of the stream are rounded. They only count
            // at the beginning and when the two are far apart.
            if place == 0 || stream.next.is_none() {
                let said = shown.map(|time| time * i64::from(rate) / i64::from(CLOCK));
                stream.next = match (stream.next, said) {
                    (Some(next), Some(said)) if (next - said).abs() < i64::from(rate) / 5 => Some(next),
                    (next, said) => said.or(next),
                };
            }
            let time = stream.next.unwrap_or(0);
            stream.next = Some(time + i64::from(FRAME));
            let size_inside = frame.len() as u32;
            stream.samples.push(Sample { size: size_inside, time, length: FRAME, delay: 0, is_key: true });
            stream.data.extend(frame);
            place += size;
        }
        stream.rest = data.split_off(place.min(data.len()));
        Ok(())
    }

    /// A piece that is only AAC. Its moment stands in a note at the front, or it goes on where the last one ended.
    fn read_bare(&mut self, data: &[u8]) -> Result<()> {
        if self.streams.is_empty() {
            self.streams.push(Stream { kind: Some(Kind::Sound), ..Stream::default() });
        }
        let (mut start, mut shown) = (0, None);
        while let Some([b'I', b'D', b'3', _, _, _, a, b, c, d]) = data.get(start..start + 10) {
            let size = [a, b, c, d].iter().fold(0, |size, byte| size << 7 | usize::from(**byte & 0x7F));
            let end = (start + 10 + size).min(data.len());
            let name = b"com.apple.streaming.transportStreamTimestamp\0";
            let note = &data[start..end];
            if let Some(place) = note.windows(name.len()).position(|part| part == name)
                && let Some(time) = note.get(place + name.len()..place + name.len() + 8)
            {
                shown = Some((u64::from_be_bytes(time.try_into()?) & (TURN as u64 - 1)) as i64);
            }
            start = end;
        }
        let shown = shown.or((self.streams[0].next.is_none()).then_some(0));
        self.read_sound(0, &data[start..], shown)
    }
}

impl Reader for Packets {
    fn tracks(&self) -> &[Track] {
        &self.tracks
    }

    fn next(&mut self) -> Result<Option<(Vec<Chunk>, bool)>> {
        if self.piece == self.pieces.count() {
            return Ok(None);
        }
        let (data, breaks) = (self.pieces.whole(self.piece)?, self.pieces.breaks(self.piece));
        self.piece += 1;
        if breaks {
            self.last = None;
            for stream in &mut self.streams {
                (stream.next, stream.rest) = (None, Vec::new());
            }
        }
        match data.first() {
            Some(0x47) => self.read_packets(&data)?,
            Some(_) => self.read_bare(&data)?,
            None => {}
        }
        let chunks = self.streams.iter_mut().filter_map(|stream| {
            let (samples, data) = (std::mem::take(&mut stream.samples), std::mem::take(&mut stream.data));
            Some(Chunk { track: stream.track?, samples, data })
        });
        Ok(Some((chunks.collect(), breaks)))
    }
}

/// A table behind the byte that says where it begins, cut to its length.
fn section(inside: &[u8]) -> Result<&[u8]> {
    let section = inside.get(1 + usize::from(inside[0])..).context(DAMAGED)?;
    let length = 3
        + (usize::from(section.get(1).context(DAMAGED)? & 0x0F) << 8)
        + usize::from(*section.get(2).context(DAMAGED)?);
    // shortcut: a table in several packets is not put together. Streams for browsers have a few entries.
    section.get(..length).filter(|section| section.len() >= 16).context(DAMAGED)
}

/// The parts between the marks 0 0 1.
fn split(data: &[u8]) -> Vec<&[u8]> {
    let mut starts = Vec::new();
    let mut place = 0;
    while place + 3 <= data.len() {
        // Most bytes are far from a mark, and the third one tells how far at least.
        match data[place + 2] {
            1 if data[place] == 0 && data[place + 1] == 0 => {
                starts.push(place + 3);
                place += 3;
            }
            0 => place += 1,
            _ => place += 3,
        }
    }
    let ends = starts.iter().skip(1).map(|start| start - 3).chain([data.len()]);
    let parts = starts.iter().zip(ends).map(|(start, end)| {
        let part = &data[*start..end];
        // Zeros in front of the next mark belong to it.
        &part[..part.iter().rposition(|byte| *byte != 0).map_or(0, |last| last + 1)]
    });
    parts.collect()
}

/// Reads single bits, and numbers whose length they say themselves.
struct Bits<'a> {
    data: &'a [u8],
    place: usize,
}

impl Bits<'_> {
    fn bit(&mut self) -> Option<u32> {
        let byte = self.data.get(self.place / 8)?;
        let bit = byte >> (7 - self.place % 8) & 1;
        self.place += 1;
        Some(bit.into())
    }

    fn bits(&mut self, count: u32) -> Option<u32> {
        (0..count).try_fold(0, |number: u32, _| Some(number << 1 | self.bit()?))
    }

    fn number(&mut self) -> Option<u32> {
        let mut zeros = 0;
        while self.bit()? == 0 {
            zeros += 1;
            if zeros > 31 {
                return None;
            }
        }
        Some((1_u32 << zeros) - 1 + self.bits(zeros)?)
    }

    fn signed(&mut self) -> Option<i32> {
        let number = self.number()?;
        let half = number.div_ceil(2) as i32;
        Some(if number % 2 == 1 { half } else { -half })
    }
}

/// Width and height out of the description of H.264.
fn size_of_picture(set: &[u8]) -> Option<(u16, u16)> {
    // After two zeros a 3 is put in, so that nothing looks like a mark.
    let mut plain = Vec::new();
    let mut zeros = 0;
    for byte in set.get(1..)? {
        if zeros >= 2 && *byte == 3 {
            zeros = 0;
            continue;
        }
        zeros = if *byte == 0 { zeros + 1 } else { 0 };
        plain.push(*byte);
    }
    let mut bits = Bits { data: &plain, place: 0 };
    let profile = bits.bits(8)?;
    bits.bits(16)?;
    bits.number()?;
    let mut color = 1;
    if [100, 110, 122, 244, 44, 83, 86, 118, 128, 138, 139, 134, 135].contains(&profile) {
        color = bits.number()?;
        if color == 3 {
            bits.bit()?;
        }
        bits.number()?;
        bits.number()?;
        bits.bit()?;
        if bits.bit()? == 1 {
            for index in 0..if color == 3 { 12 } else { 8 } {
                if bits.bit()? == 0 {
                    continue;
                }
                let (mut last, mut next) = (8, 8);
                for _ in 0..if index < 6 { 16 } else { 64 } {
                    if next != 0 {
                        next = (last + bits.signed()?).rem_euclid(256);
                    }
                    last = if next == 0 { last } else { next };
                }
            }
        }
    }
    bits.number()?;
    match bits.number()? {
        0 => _ = bits.number()?,
        1 => {
            bits.bit()?;
            bits.signed()?;
            bits.signed()?;
            for _ in 0..bits.number()? {
                bits.signed()?;
            }
        }
        _ => {}
    }
    bits.number()?;
    bits.bit()?;
    let (width, height) = (bits.number()?.checked_add(1)?, bits.number()?.checked_add(1)?);
    let is_whole = bits.bit()?;
    if is_whole == 0 {
        bits.bit()?;
    }
    bits.bit()?;
    let (mut width, mut height) = (width.checked_mul(16)?, height.checked_mul(16 * (2 - is_whole))?);
    if bits.bit()? == 1 {
        let (left, right, top, bottom) = (bits.number()?, bits.number()?, bits.number()?, bits.number()?);
        let across = if color == 1 || color == 2 { 2 } else { 1 };
        let down = if color == 1 { 2 } else { 1 } * (2 - is_whole);
        width = width.checked_sub(left.checked_add(right)?.checked_mul(across)?)?;
        height = height.checked_sub(top.checked_add(bottom)?.checked_mul(down)?)?;
    }
    Some((width.try_into().ok()?, height.try_into().ok()?))
}

fn describe_picture(first: &[u8], second: &[u8], width: u16, height: u16) -> Result<Vec<u8>> {
    let size = |set: &[u8]| -> Result<[u8; 2]> { Ok(u16::try_from(set.len())?.to_be_bytes()) };
    let profile = first.get(1..4).context(DAMAGED)?;
    // Lengths in four bytes, one set of each kind.
    let config =
        atom(b"avcC", &[&[1], profile, &[0xFF, 0xE1], &size(first)?, first, &[1], &size(second)?, second]);
    let mut entry = vec![0; 78];
    entry[7] = 1;
    entry[24..26].copy_from_slice(&width.to_be_bytes());
    entry[26..28].copy_from_slice(&height.to_be_bytes());
    // 72 dots in an inch, one frame in a sample, 24 bits of color.
    entry[29] = 72;
    entry[33] = 72;
    entry[41] = 1;
    entry[75] = 24;
    entry[76..].fill(0xFF);
    Ok(atom(b"stsd", &[&[0, 0, 0, 0, 0, 0, 0, 1], &atom(b"avc1", &[&entry, &config])]))
}

fn describe_sound(config: u16, rate: u32, channels: u8) -> Vec<u8> {
    let config = config.to_be_bytes();
    let part = |code: u8, inside: &[&[u8]]| -> Vec<u8> {
        let inside = inside.concat();
        [&[code, inside.len() as u8], inside.as_slice()].concat()
    };
    // MPEG-4 sound, with a buffer and speeds that nobody reads.
    let decoder = part(4, &[&[0x40, 0x15], &[0; 11], &part(5, &[&config])]);
    let all = part(3, &[&[0, 0, 0], &decoder, &part(6, &[&[2]])]);
    let mut entry = vec![0; 28];
    entry[7] = 1;
    entry[17] = if channels == 7 { 8 } else { channels };
    entry[19] = 16;
    // A rate that does not fit stands only in the configuration.
    entry[24..26].copy_from_slice(&u16::try_from(rate).unwrap_or(0).to_be_bytes());
    let entry = atom(b"mp4a", &[&entry, &atom(b"esds", &[&[0; 4], &all])]);
    atom(b"stsd", &[&[0, 0, 0, 0, 0, 0, 0, 1], &entry])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_are_split_at_their_marks() {
        assert_eq!(
            split(&[0, 0, 0, 1, 9, 5, 0, 0, 1, 7, 1, 1, 0, 0, 0, 1, 8]),
            [&[9, 5][..], &[7, 1, 1], &[8]]
        );
        assert!(split(&[1, 2]).is_empty());
    }

    #[test]
    fn the_description_says_the_size() {
        // From x264: 1280 x 720, main profile. 1080 lines need the part that is cut off.
        let small =
            [0x67, 0x4D, 0x40, 0x1F, 0xE8, 0x80, 0x28, 0x02, 0xDD, 0x80, 0xB5, 0x01, 0x01, 0x01, 0x40];
        assert_eq!(size_of_picture(&small), Some((1280, 720)));
        assert_eq!(size_of_picture(&small[..6]), None);
    }
}
