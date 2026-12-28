//! Reads MP4 in fragments, as DASH and newer HLS send it: first a description, then again and again a table
//! (`moof`) and the frames that it lists.

use std::ops::Range;

use anyhow::{Context as _, Result, bail, ensure};

use super::join::{Chunk, Kind, LATEST, Pieces, Reader, Sample, Track, atom};

const DAMAGED: &str = "The video is damaged";

/// Tables are small. Anything larger is broken.
const LARGEST_TABLE: u64 = 64 << 20;

/// The frames of one fragment are read at once.
const LARGEST_FRAGMENT: u64 = 512 << 20;

/// Reads numbers from the front, and says so when there are none left.
pub struct Bytes<'a>(pub &'a [u8]);

impl<'a> Bytes<'a> {
    pub fn take(&mut self, count: usize) -> Result<&'a [u8]> {
        let (now, rest) = self.0.split_at_checked(count).context(DAMAGED)?;
        self.0 = rest;
        Ok(now)
    }

    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_be_bytes(self.take(4)?.try_into()?))
    }

    fn u64(&mut self) -> Result<u64> {
        Ok(u64::from_be_bytes(self.take(8)?.try_into()?))
    }

    /// Four bytes, or eight in the newer version of a box.
    fn long(&mut self, version: u8) -> Result<u64> {
        if version == 1 { self.u64() } else { Ok(self.u32()?.into()) }
    }

    /// The version and the marks that many boxes begin with.
    fn head(&mut self) -> Result<(u8, u32)> {
        let both = self.u32()?;
        Ok(((both >> 24) as u8, both & 0xFF_FFFF))
    }
}

/// The boxes in a box, each with its name and what is inside.
fn boxes(mut data: &[u8]) -> Vec<([u8; 4], &[u8])> {
    let mut found = Vec::new();
    while data.len() >= 8 {
        let size = u32::from_be_bytes(data[..4].try_into().unwrap()) as usize;
        let size = if size == 0 { data.len() } else { size };
        // What is cut off or lies about its size ends the list. The caller misses what it needs and says so.
        if size < 8 || size > data.len() {
            break;
        }
        found.push((data[4..8].try_into().unwrap(), &data[8..size]));
        data = &data[size..];
    }
    found
}

fn find<'a>(data: &'a [u8], path: &[&[u8; 4]]) -> Option<&'a [u8]> {
    path.iter().try_fold(data, |data, name| {
        boxes(data).into_iter().find(|(found, _)| found == *name).map(|(_, inside)| inside)
    })
}

/// What holds for all samples unless a fragment says something else.
#[derive(Clone, Copy, Default)]
struct Usual {
    length: u32,
    size: u32,
    flags: u32,
}

struct Known {
    id: u32,
    usual: Usual,
    /// Where the next fragment begins if it does not say so.
    next: i64,
}

pub struct Fragments {
    pieces: Pieces,
    place: u64,
    tracks: Vec<Track>,
    known: Vec<Known>,
    last_piece: Option<usize>,
}

impl Fragments {
    pub fn new(pieces: Pieces) -> Result<Self> {
        let mut new = Self { pieces, place: 0, tracks: Vec::new(), known: Vec::new(), last_piece: None };
        // Up to the description, so that a file without one is refused now.
        while new.tracks.is_empty() {
            let (name, inside) = new.next_box()?.context(DAMAGED)?;
            if &name == b"moov" {
                new.read_description(inside)?;
            }
        }
        Ok(new)
    }

    /// The name of the next box and where its inside lies. The place moves behind it.
    fn next_box(&mut self) -> Result<Option<([u8; 4], Range<u64>)>> {
        // A rest that is too short for a box is filling.
        if self.place + 8 > self.pieces.len() {
            return Ok(None);
        }
        let mut head = [0; 16];
        self.pieces.read(self.place, &mut head[..8])?;
        let mut size = u64::from(u32::from_be_bytes(head[..4].try_into()?));
        let mut begin = self.place + 8;
        if size == 1 {
            self.pieces.read(begin, &mut head[8..])?;
            size = u64::from_be_bytes(head[8..].try_into()?);
            begin += 8;
        } else if size == 0 {
            size = self.pieces.len() - self.place;
        }
        let end = self.place.checked_add(size).filter(|end| *end >= begin && *end <= self.pieces.len());
        self.place = end.context(DAMAGED)?;
        Ok(Some((head[4..8].try_into()?, begin..self.place)))
    }

    fn read_table(&mut self, inside: Range<u64>) -> Result<Vec<u8>> {
        ensure!(inside.end - inside.start <= LARGEST_TABLE, DAMAGED);
        let mut table = vec![0; (inside.end - inside.start) as usize];
        self.pieces.read(inside.start, &mut table)?;
        Ok(table)
    }

    fn read_description(&mut self, inside: Range<u64>) -> Result<()> {
        let table = self.read_table(inside)?;
        let mut usual = Vec::new();
        for (name, inside) in find(&table, &[b"mvex"]).map(boxes).unwrap_or_default() {
            if &name == b"trex" {
                let mut bytes = Bytes(inside.get(4..).context(DAMAGED)?);
                let (id, _) = (bytes.u32()?, bytes.u32()?);
                let (length, size, flags) = (bytes.u32()?, bytes.u32()?, bytes.u32()?);
                usual.push((id, Usual { length, size, flags }));
            }
        }
        let (mut tracks, mut known) = (Vec::new(), Vec::new());
        for (_, inside) in boxes(&table).into_iter().filter(|(name, _)| name == b"trak") {
            let Some((id, track)) = read_track(inside)? else { continue };
            let usual = usual.iter().find(|(of, _)| *of == id).map(|(_, usual)| *usual).unwrap_or_default();
            tracks.push(track);
            known.push(Known { id, usual, next: 0 });
        }
        ensure!(!tracks.is_empty(), DAMAGED);
        if self.tracks.is_empty() {
            (self.tracks, self.known) = (tracks, known);
            return Ok(());
        }
        let is_same = tracks.len() == self.tracks.len()
            && tracks
                .iter()
                .zip(&self.tracks)
                .all(|(new, old)| new.description == old.description && new.scale == old.scale);
        ensure!(is_same, "The video changes its format in the middle, which Downspout cannot join yet");
        self.known = known;
        Ok(())
    }

    fn read_fragment(&mut self, begin: u64, inside: Range<u64>) -> Result<Vec<Chunk>> {
        let table = self.read_table(inside.clone())?;
        let mut chunks = Vec::new();
        // An old rule: without a start, a track goes on where the one before it ended.
        let mut behind = begin;
        for (index, (_, inside)) in boxes(&table).into_iter().filter(|(name, _)| name == b"traf").enumerate()
        {
            let mut head = Bytes(find(inside, &[b"tfhd"]).context(DAMAGED)?);
            let (_, flags) = head.head()?;
            let id = head.u32()?;
            let start = if flags & 1 != 0 { Some(head.u64()?) } else { None };
            if flags & 2 != 0 {
                head.u32()?;
            }
            let place = self.known.iter().position(|known| known.id == id);
            let mut usual = place.map(|place| self.known[place].usual).unwrap_or_default();
            for (flag, value) in [(8, &mut usual.length), (16, &mut usual.size), (32, &mut usual.flags)] {
                if flags & flag != 0 {
                    *value = head.u32()?;
                }
            }
            let is_from_table = flags & 0x2_0000 != 0 || index == 0;
            let base = start.unwrap_or(if is_from_table { begin } else { behind });
            let mut time = place.map_or(0, |place| self.known[place].next);
            if let Some(clock) = find(inside, &[b"tfdt"]) {
                let mut clock = Bytes(clock);
                let (version, _) = clock.head()?;
                time = clock.long(version)?.try_into()?;
                ensure!(time < LATEST, DAMAGED);
            }
            ensure!(base <= self.pieces.len(), DAMAGED);
            behind = base;
            let (mut samples, mut data) = (Vec::new(), Vec::new());
            for (_, inside) in boxes(inside).into_iter().filter(|(name, _)| name == b"trun") {
                let mut run = Bytes(inside);
                let (version, flags) = run.head()?;
                let count = run.u32()?;
                if flags & 1 != 0 {
                    behind = base.checked_add_signed((run.u32()? as i32).into()).context(DAMAGED)?;
                }
                let mut first = if flags & 4 != 0 { Some(run.u32()?) } else { None };
                let mut total = 0;
                for _ in 0..count {
                    let mut get = |flag: u32, usual: u32| {
                        if flags & flag != 0 { run.u32() } else { Ok(usual) }
                    };
                    let (length, size) = (get(0x100, usual.length)?, get(0x200, usual.size)?);
                    let marks = get(0x400, first.take().unwrap_or(usual.flags))?;
                    let delay = get(0x800, 0)?;
                    let delay = if version == 0 { delay.min(i32::MAX as u32) } else { delay } as i32;
                    total += u64::from(size);
                    ensure!(total <= LARGEST_FRAGMENT, DAMAGED);
                    samples.push(Sample { size, time, length, delay, is_key: marks & 0x1_0000 == 0 });
                    time += i64::from(length);
                }
                if place.is_some() {
                    let old = data.len();
                    ensure!(behind + total <= self.pieces.len(), DAMAGED);
                    data.resize(old + total as usize, 0);
                    self.pieces.read(behind, &mut data[old..])?;
                }
                behind += total;
            }
            // Subtitles and the like are not in the list.
            if let Some(track) = place {
                self.known[track].next = time;
                chunks.push(Chunk { track, samples, data });
            }
        }
        Ok(chunks)
    }
}

/// None for what is neither picture nor sound.
fn read_track(data: &[u8]) -> Result<Option<(u32, Track)>> {
    let get = |path: &[&[u8; 4]]| find(data, path).context(DAMAGED);
    let kind = match get(&[b"mdia", b"hdlr"])?.get(8..12) {
        Some(b"vide") => Kind::Picture,
        Some(b"soun") => Kind::Sound,
        _ => return Ok(None),
    };
    let mut head = Bytes(get(&[b"tkhd"])?);
    let (version, _) = head.head()?;
    head.long(version)?;
    head.long(version)?;
    let id = head.u32()?;
    let size = head.0.last_chunk::<8>().context(DAMAGED)?;
    let (width, height) = (u16::from_be_bytes([size[0], size[1]]), u16::from_be_bytes([size[4], size[5]]));
    let mut clock = Bytes(get(&[b"mdia", b"mdhd"])?);
    let (version, _) = clock.head()?;
    clock.long(version)?;
    clock.long(version)?;
    let scale = clock.u32()?;
    ensure!(scale > 0, DAMAGED);
    let description = get(&[b"mdia", b"minf", b"stbl", b"stsd"])?;
    for (name, _) in boxes(description.get(8..).context(DAMAGED)?) {
        if &name == b"encv" || &name == b"enca" {
            bail!("The video has copy protection, so Downspout does not load it");
        }
    }
    let mut skipped = 0;
    if let Some(edits) = find(data, &[b"edts", b"elst"]) {
        let mut edits = Bytes(edits);
        let (version, _) = edits.head()?;
        for _ in 0..edits.u32()? {
            edits.long(version)?;
            let start = if version == 1 { edits.u64()? as i64 } else { i64::from(edits.u32()? as i32) };
            edits.u32()?;
            // -1 is a wait. The clock of the fragments says that too.
            if start >= 0 {
                ensure!(start < LATEST, DAMAGED);
                skipped = start;
                break;
            }
        }
    }
    let description = atom(b"stsd", &[description]);
    Ok(Some((id, Track { kind, scale, description, width, height, skipped })))
}

impl Reader for Fragments {
    fn tracks(&self) -> &[Track] {
        &self.tracks
    }

    fn next(&mut self) -> Result<Option<(Vec<Chunk>, bool)>> {
        loop {
            let begin = self.place;
            let Some((name, inside)) = self.next_box()? else { return Ok(None) };
            match &name {
                b"moov" => self.read_description(inside)?,
                b"moof" => {
                    let chunks = self.read_fragment(begin, inside)?;
                    let piece = self.pieces.piece_at(begin);
                    // Only the first fragment of a piece.
                    let is_new = self.last_piece.is_none_or(|last| last < piece);
                    let from = self.last_piece.map_or(0, |last| last + 1);
                    let breaks = is_new && (from..=piece).any(|piece| self.pieces.breaks(piece));
                    self.last_piece = Some(piece);
                    return Ok(Some((chunks, breaks)));
                }
                _ => {}
            }
        }
    }
}
