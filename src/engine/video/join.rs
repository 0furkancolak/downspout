//! Puts the pieces of picture and sound into one MP4 file. Nothing is decoded or encoded: every frame stays as the
//! server sent it, so no quality is lost and the disk is the only limit.

use std::{
    fs::File,
    io::{self, BufWriter, Read as _, Seek as _, SeekFrom, Write as _},
    path::{Path, PathBuf},
};

use anyhow::{Context as _, Result, bail, ensure};

use super::{fragments::Fragments, packets::Packets};

/// A clock that jumps further than that begins anew, also when nobody says so.
const LONGEST_GAP: f64 = 10.;

/// No clock of a real video gets there, and the sums below stay far from their limits.
pub const LATEST: i64 = 1 << 52;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Picture,
    Sound,
}

/// What a player has to know before the first frame.
#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    pub kind: Kind,
    /// Steps of its clock in a second.
    pub scale: u32,
    /// The box `stsd`, which describes the codec.
    pub description: Vec<u8>,
    pub width: u16,
    pub height: u16,
    /// Steps at the start that are only there for the decoder.
    pub skipped: i64,
}

/// A frame of the picture, or the few milliseconds of sound that belong together.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sample {
    pub size: u32,
    /// When it is decoded, in steps.
    pub time: i64,
    pub length: u32,
    /// How much later it is shown.
    pub delay: i32,
    /// A player can begin here.
    pub is_key: bool,
}

/// Samples of one track that lie together.
#[derive(Debug)]
pub struct Chunk {
    /// The place in the tracks of its reader.
    pub track: usize,
    pub samples: Vec<Sample>,
    pub data: Vec<u8>,
}

pub trait Reader {
    /// Known after the first chunks.
    fn tracks(&self) -> &[Track];

    /// The chunks of the next piece, and whether the clock starts anew with them. None at the end.
    fn next(&mut self) -> Result<Option<(Vec<Chunk>, bool)>>;
}

/// The pieces of one track one after the other, as if they were one file.
pub struct Pieces {
    files: Vec<PathBuf>,
    /// Where each one begins, and the end.
    starts: Vec<u64>,
    /// Whether the clock starts anew with it.
    breaks: Vec<bool>,
    open: Option<(usize, File)>,
}

impl Pieces {
    pub fn new(files: Vec<(PathBuf, bool)>) -> io::Result<Self> {
        let mut starts = vec![0];
        for (file, _) in &files {
            starts.push(starts.last().unwrap() + file.metadata()?.len());
        }
        let (files, breaks) = files.into_iter().unzip();
        Ok(Self { files, starts, breaks, open: None })
    }

    pub fn len(&self) -> u64 {
        *self.starts.last().unwrap()
    }

    pub fn count(&self) -> usize {
        self.files.len()
    }

    pub fn piece_at(&self, place: u64) -> usize {
        self.starts.partition_point(|start| *start <= place).saturating_sub(1)
    }

    pub fn breaks(&self, piece: usize) -> bool {
        self.breaks.get(piece).copied().unwrap_or(false)
    }

    pub fn whole(&mut self, piece: usize) -> io::Result<Vec<u8>> {
        std::fs::read(&self.files[piece])
    }

    pub fn read(&mut self, mut place: u64, mut buffer: &mut [u8]) -> io::Result<()> {
        while !buffer.is_empty() {
            let piece = self.piece_at(place);
            if piece >= self.files.len() {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            if self.open.as_ref().is_none_or(|(index, _)| *index != piece) {
                self.open = Some((piece, File::open(&self.files[piece])?));
            }
            let count = buffer.len().min((self.starts[piece + 1] - place) as usize);
            let (now, later) = buffer.split_at_mut(count);
            let file = &mut self.open.as_mut().unwrap().1;
            file.seek(SeekFrom::Start(place - self.starts[piece]))?;
            file.read_exact(now)?;
            (place, buffer) = (place + count as u64, later);
        }
        Ok(())
    }

    /// The reader for what the first bytes look like.
    pub fn open(mut self) -> Result<Box<dyn Reader>> {
        let mut first = [0; 12];
        self.read(0, &mut first).context("The video is empty")?;
        match first {
            [_, _, _, _, b'f', b't', b'y', b'p', ..]
            | [_, _, _, _, b'm', b'o', b'o', b'v', ..]
            | [_, _, _, _, b's', b't', b'y', b'p', ..] => Ok(Box::new(Fragments::new(self)?)),
            [0x47, ..] | [b'I', b'D', b'3', ..] | [0xFF, 0xF0..=0xFF, ..] => Ok(Box::new(Packets::new(self))),
            _ => bail!("The video is only there in formats that Downspout cannot join"),
        }
    }
}

pub fn atom(name: &[u8; 4], parts: &[&[u8]]) -> Vec<u8> {
    let size = 8 + parts.iter().map(|part| part.len()).sum::<usize>();
    let mut atom = Vec::with_capacity(size);
    atom.extend((size as u32).to_be_bytes());
    atom.extend(name);
    parts.iter().for_each(|part| atom.extend(*part));
    atom
}

/// Numbers one after the other, each in four bytes.
fn numbers(numbers: impl IntoIterator<Item = u32>) -> Vec<u8> {
    numbers.into_iter().flat_map(u32::to_be_bytes).collect()
}

/// Pairs of how often a value comes and the value.
#[derive(Default)]
struct Runs(Vec<(u32, u32)>);

impl Runs {
    fn add(&mut self, value: u32) {
        match self.0.last_mut() {
            Some((count, last)) if *last == value => *count += 1,
            _ => self.0.push((1, value)),
        }
    }

    fn table(&self) -> Vec<u8> {
        let pairs = self.0.iter().flat_map(|(count, value)| [*count, *value]);
        numbers([self.0.len() as u32].into_iter().chain(pairs))
    }
}

/// The tables of one track in the new file.
struct Written {
    track: Track,
    first: i64,
    /// The moment of the last sample, and how long it takes if nothing follows.
    last: Option<(i64, u32)>,
    lengths: Runs,
    delays: Runs,
    has_delays: bool,
    /// The first moment that is shown and the end of the last one, from the first sample on.
    least_delay: i64,
    shown_until: i64,
    sizes: Vec<u32>,
    keys: Vec<u32>,
    chunks: Vec<(u64, u32)>,
}

impl Written {
    fn new(track: Track, first: i64) -> Self {
        Self {
            track,
            first,
            last: None,
            lengths: Runs::default(),
            delays: Runs::default(),
            has_delays: false,
            least_delay: i64::MAX,
            shown_until: 0,
            sizes: Vec::new(),
            keys: Vec::new(),
            chunks: Vec::new(),
        }
    }

    fn add(&mut self, place: u64, samples: &[Sample], shift: i64) {
        self.chunks.push((place, samples.len() as u32));
        for sample in samples {
            let mut time = sample.time + shift;
            if let Some((last, _)) = self.last {
                // Never backwards, whatever the stream says.
                time = time.max(last + 1);
                self.lengths.add((time - last).min(i64::from(u32::MAX)) as u32);
            }
            self.last = Some((time, sample.length));
            self.sizes.push(sample.size);
            self.delays.add(sample.delay as u32);
            self.has_delays |= sample.delay != 0;
            let shown = time - self.first + i64::from(sample.delay);
            self.least_delay = self.least_delay.min(shown);
            self.shown_until = self.shown_until.max(shown + i64::from(sample.length));
            if sample.is_key {
                self.keys.push(self.sizes.len() as u32);
            }
        }
    }

    /// The first step that is shown, on the clock of the track, which begins with zero.
    fn shown_from(&self) -> i64 {
        self.least_delay.max(self.track.skipped - self.first).max(0)
    }

    /// The same as a moment of the whole video.
    fn begins(&self) -> f64 {
        (self.first + self.shown_from() - self.track.skipped) as f64 / f64::from(self.track.scale)
    }

    fn atom(&mut self, id: u32, begin: f64) -> (Vec<u8>, u32) {
        // Thousandths of a second, which the whole file counts in.
        const SCALE: f64 = 1000.;
        let (last, rest) = self.last.unwrap_or((self.first, 0));
        self.lengths.add(rest.max(1));
        let track = &self.track;
        let length = (last - self.first) as u64 + u64::from(rest.max(1));
        let shown = (self.shown_until - self.shown_from()).max(0) as f64 / f64::from(track.scale);
        let wait = ((self.begins() - begin) * SCALE).round().max(0.) as u32;
        let shown = (shown * SCALE).round() as u32;
        let end = wait.saturating_add(shown);

        let is_picture = track.kind == Kind::Picture;
        let mut head = numbers([7, 0, 0, id, 0, end, 0, 0, 0]);
        // Sound says how loud it is.
        head.extend(if is_picture { [0; 4] } else { [1, 0, 0, 0] });
        head.extend(MATRIX.iter().flat_map(|number| number.to_be_bytes()));
        head.extend(numbers([u32::from(track.width) << 16, u32::from(track.height) << 16]));

        let mut edits = Vec::new();
        if wait > 0 {
            edits.extend([wait, u32::MAX, 0x1_0000]);
        }
        edits.extend([shown, self.shown_from() as u32, 0x1_0000]);
        let edits = numbers([0, edits.len() as u32 / 3].into_iter().chain(edits));

        // Version 1, because a long film has more steps than four bytes can count.
        let mut clock = 0x0100_0000_u32.to_be_bytes().to_vec();
        clock.extend([0; 16]);
        clock.extend(track.scale.to_be_bytes());
        clock.extend(length.to_be_bytes());
        // The language is not known.
        clock.extend([0x55, 0xC4, 0, 0]);
        let (handler, media) = match track.kind {
            Kind::Picture => (b"vide", atom(b"vmhd", &[&[0, 0, 0, 1], &[0; 8]])),
            Kind::Sound => (b"soun", atom(b"smhd", &[&[0; 8]])),
        };
        let handler = atom(b"hdlr", &[&[0; 8], handler, &[0; 12], b"Downspout\0"]);
        let here = atom(b"url ", &[&[0, 0, 0, 1]]);
        let here = atom(b"dinf", &[&atom(b"dref", &[&numbers([0, 1]), &here])]);

        // A pair of chunks with as many samples as the ones before needs no entry.
        let mut counts: Vec<[u32; 3]> = Vec::new();
        for (index, (_, count)) in self.chunks.iter().enumerate() {
            if counts.last().is_none_or(|last| last[1] != *count) {
                counts.push([index as u32 + 1, *count, 1]);
            }
        }
        let counts = numbers([0, counts.len() as u32].into_iter().chain(counts.into_iter().flatten()));
        let places: Vec<u8> = self.chunks.iter().flat_map(|(place, _)| place.to_be_bytes()).collect();
        let mut tables = track.description.clone();
        tables.extend(atom(b"stts", &[&[0; 4], &self.lengths.table()]));
        if self.has_delays {
            // Version 1, where a frame may also be shown before its moment.
            tables.extend(atom(b"ctts", &[&[1, 0, 0, 0], &self.delays.table()]));
        }
        if is_picture && self.keys.len() < self.sizes.len() && !self.keys.is_empty() {
            let keys = [0, self.keys.len() as u32].into_iter().chain(self.keys.iter().copied());
            tables.extend(atom(b"stss", &[&numbers(keys)]));
        }
        tables.extend(atom(b"stsc", &[&counts]));
        let sizes = [0, 0, self.sizes.len() as u32].into_iter().chain(self.sizes.iter().copied());
        tables.extend(atom(b"stsz", &[&numbers(sizes)]));
        tables.extend(atom(b"co64", &[&numbers([0, self.chunks.len() as u32]), &places]));

        let media = atom(b"minf", &[&media, &here, &atom(b"stbl", &[&tables])]);
        let media = atom(b"mdia", &[&atom(b"mdhd", &[&clock]), &handler, &media]);
        let edits = atom(b"edts", &[&atom(b"elst", &[&edits])]);
        (atom(b"trak", &[&atom(b"tkhd", &[&head]), &edits, &media]), end)
    }
}

/// Neither turned nor stretched.
const MATRIX: [u32; 9] = [0x1_0000, 0, 0, 0, 0x1_0000, 0, 0, 0, 0x4000_0000];

/// A source with what it has given so far.
struct Input {
    reader: Box<dyn Reader>,
    takes: Vec<Kind>,
    /// For each of its tracks, the place among those of the new file.
    places: Vec<Option<usize>>,
    /// Added to the clock, in seconds.
    shift: f64,
    /// How far it is, with the shift.
    end: Option<f64>,
    is_done: bool,
}

/// Writes the file. It ends early when `goes_on` says no.
pub fn join(inputs: Vec<(Pieces, Vec<Kind>)>, file: &Path, goes_on: &dyn Fn() -> bool) -> Result<()> {
    let mut inputs = inputs
        .into_iter()
        .map(|(pieces, takes)| {
            let reader = pieces.open()?;
            Ok(Input { reader, takes, places: Vec::new(), shift: 0., end: None, is_done: false })
        })
        .collect::<Result<Vec<Input>>>()?;
    let mut tracks: Vec<Written> = Vec::new();
    let mut output = BufWriter::with_capacity(1 << 20, File::create(file)?);
    let head = atom(b"ftyp", &[b"isom", &[0, 0, 2, 0], b"isomiso2iso6mp41"]);
    output.write_all(&head)?;
    // The size is written at the end, in eight bytes.
    output.write_all(&numbers([1]))?;
    output.write_all(b"mdat")?;
    output.write_all(&[0; 8])?;
    let data = head.len() as u64;
    let mut place = data + 16;
    // The one that is furthest behind goes next, so that picture and sound of a moment lie side by side.
    while let Some(input) = inputs
        .iter_mut()
        .filter(|input| !input.is_done)
        .min_by(|one, other| one.end.unwrap_or(f64::MIN).total_cmp(&other.end.unwrap_or(f64::MIN)))
    {
        ensure!(goes_on(), "stopped");
        let Some((chunks, breaks)) = input.reader.next()? else {
            input.is_done = true;
            continue;
        };
        let known = input.reader.tracks();
        input.places.resize(known.len(), None);
        let chunks: Vec<Chunk> = chunks
            .into_iter()
            .filter(|chunk| !chunk.samples.is_empty() && input.takes.contains(&known[chunk.track].kind))
            .collect();
        let seconds = |chunk: &Chunk, steps: i64| steps as f64 / f64::from(known[chunk.track].scale);
        let begin = chunks.iter().map(|chunk| seconds(chunk, chunk.samples[0].time)).min_by(f64::total_cmp);
        let Some(begin) = begin else { continue };
        if let Some(end) = input.end
            && (breaks || (begin + input.shift - end).abs() > LONGEST_GAP)
        {
            input.shift = end - begin;
        }
        for chunk in &chunks {
            let track = &known[chunk.track];
            let shift = (input.shift * f64::from(track.scale)).round() as i64;
            let index = match input.places[chunk.track] {
                Some(index) => index,
                None => {
                    // A second one of its kind is another language or a comment.
                    if tracks.iter().any(|written| written.track.kind == track.kind) {
                        continue;
                    }
                    tracks.push(Written::new(track.clone(), chunk.samples[0].time + shift));
                    input.places[chunk.track] = Some(tracks.len() - 1);
                    tracks.len() - 1
                }
            };
            let total: u64 = chunk.samples.iter().map(|sample| u64::from(sample.size)).sum();
            ensure!(total == chunk.data.len() as u64, "The video is damaged");
            output.write_all(&chunk.data)?;
            tracks[index].add(place, &chunk.samples, shift);
            place += total;
            let last = chunk.samples.last().unwrap();
            let end = seconds(chunk, last.time + i64::from(last.length)) + input.shift;
            input.end = Some(input.end.map_or(end, |before| before.max(end)));
        }
        // Also when everything in it was left out.
        input.end.get_or_insert(begin);
    }
    ensure!(!tracks.is_empty(), "The video is empty");
    tracks.sort_by_key(|written| written.track.kind != Kind::Picture);
    let begin = tracks.iter().map(Written::begins).fold(f64::MAX, f64::min);
    let (mut inside, mut length) = (Vec::new(), 0);
    let count = tracks.len() as u32;
    for (index, track) in tracks.iter_mut().enumerate() {
        let (atom, ends) = track.atom(index as u32 + 1, begin);
        inside.extend(atom);
        length = length.max(ends);
    }
    let mut about = numbers([0, 0, 0, 1000, length, 0x1_0000, 0x0100_0000, 0, 0]);
    about.extend(MATRIX.iter().flat_map(|number| number.to_be_bytes()));
    about.extend([0; 24]);
    about.extend(numbers([count + 1]));
    output.write_all(&atom(b"moov", &[&atom(b"mvhd", &[&about]), &inside]))?;
    let mut file = output.into_inner().map_err(|error| error.into_error())?;
    file.seek(SeekFrom::Start(data + 8))?;
    file.write_all(&(place - data).to_be_bytes())?;
    Ok(())
}
