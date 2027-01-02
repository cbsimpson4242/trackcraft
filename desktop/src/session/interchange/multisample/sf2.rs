// SPDX-License-Identifier: GPL-3.0-or-later
//! SoundFont 2: presets made of instruments, instruments made of zones, and
//! all samples in one block at the start.
use super::*;
use crate::audio::exact::Exact;
use std::io::{Seek, SeekFrom};

/// Longest table of any kind.
const TABLE: u64 = 64 << 20;
/// Chunks looked at before the rest of a file is ignored.
const CHUNKS: usize = 256;
/// Pairs of preset and instrument zones that are looked at.
const PAIRS: usize = 65_536;
/// Longest sample, in frames of the file.
const LONGEST: u64 = 1 << 28;

/// Generators, as the format numbers them.
mod gen {
    pub const START: u16 = 0;
    pub const END: u16 = 1;
    pub const LOOP_START: u16 = 2;
    pub const LOOP_END: u16 = 3;
    pub const START_FAR: u16 = 4;
    pub const CUTOFF: u16 = 8;
    pub const END_FAR: u16 = 12;
    pub const PAN: u16 = 17;
    pub const DELAY: u16 = 33;
    pub const ATTACK: u16 = 34;
    pub const HOLD: u16 = 35;
    pub const DECAY: u16 = 36;
    pub const SUSTAIN: u16 = 37;
    pub const RELEASE: u16 = 38;
    pub const INSTRUMENT: u16 = 41;
    pub const KEYS: u16 = 43;
    pub const VELOCITIES: u16 = 44;
    pub const LOOP_START_FAR: u16 = 45;
    pub const ATTENUATION: u16 = 48;
    pub const LOOP_END_FAR: u16 = 50;
    pub const COARSE: u16 = 51;
    pub const FINE: u16 = 52;
    pub const SAMPLE: u16 = 53;
    pub const MODES: u16 = 54;
    pub const CLASS: u16 = 57;
    pub const ROOT: u16 = 58;
}
/// What the others are called, for the report.
fn unused(kind: u16) -> Option<&'static str> {
    Some(match kind {
        5..=7 | 10 | 11 | 13 => "Modulation of pitch, cutoff and volume",
        9 => "Filter resonance",
        15 | 16 => "Sends to chorus and reverb",
        21..=24 => "Low frequency oscillators",
        25..=32 => "Modulation envelopes",
        39 | 40 => "Envelopes that follow the keys",
        46 | 47 => "Fixed keys and velocities",
        56 => "Scale tuning",
        _ => return None,
    })
}

fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}
fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}
fn text_at(b: &[u8], at: usize) -> String {
    let part = &b[at..at + 20];
    let end = part.iter().position(|c| *c == 0).unwrap_or(20);
    tidy(&String::from_utf8_lossy(&part[..end]), 20)
}

/// Tables of one kind of record, whose size is fixed.
#[derive(Default)]
struct Table {
    data: Vec<u8>,
    size: usize,
}
impl Table {
    fn len(&self) -> usize {
        self.data.len() / self.size.max(1)
    }
    fn row(&self, i: usize) -> Option<&[u8]> {
        self.data.get(i * self.size..(i + 1) * self.size)
    }
    /// Rows between the starts that two neighbours in another table name.
    fn span(&self, from: u16, to: u16) -> std::ops::Range<usize> {
        let to = usize::from(to).min(self.len());
        usize::from(from).min(to)..to
    }
}
struct Font {
    file: BufReader<File>,
    /// Where samples begin, and how many bytes of them there are.
    wide: (u64, u64),
    /// The lowest eight bits of 24.
    fine: Option<(u64, u64)>,
    phdr: Table,
    pbag: Table,
    pgen: Table,
    inst: Table,
    ibag: Table,
    igen: Table,
    shdr: Table,
    mods: bool,
}
impl Font {
    fn open(path: &Path) -> Result<Self> {
        let mut file = BufReader::new(File::open(path)?);
        let size = file.seek(SeekFrom::End(0))?;
        file.rewind()?;
        let mut head = [0; 12];
        file.read_exact(&mut head)
            .context("This is not a SoundFont")?;
        ensure!(
            &head[..4] == b"RIFF" && &head[8..] == b"sfbk",
            "This is not a SoundFont 2 file"
        );
        let mut out = Self {
            file,
            wide: (0, 0),
            fine: None,
            phdr: Table::default(),
            pbag: Table::default(),
            pgen: Table::default(),
            inst: Table::default(),
            ibag: Table::default(),
            igen: Table::default(),
            shdr: Table::default(),
            mods: false,
        };
        let mut at = 12;
        for _ in 0..CHUNKS {
            let Some((id, body, len)) = out.chunk(at, size)? else {
                break;
            };
            if &id == b"LIST" && len >= 4 {
                out.list(body + 4, body + len)?;
            }
            at = body + len + (len & 1);
        }
        ensure!(
            out.wide.1 > 0 && out.phdr.len() > 1 && out.inst.len() > 1 && out.shdr.len() > 1,
            "This SoundFont holds no presets"
        );
        Ok(out)
    }
    /// Name, start and length of the chunk at a place, if there is one before
    /// `end`. Damaged lengths are cut to what is there.
    fn chunk(&mut self, at: u64, end: u64) -> Result<Option<([u8; 4], u64, u64)>> {
        if at.checked_add(8).is_none_or(|a| a > end) {
            return Ok(None);
        }
        self.file.seek(SeekFrom::Start(at))?;
        let mut head = [0; 8];
        if self.file.read_exact(&mut head).is_err() {
            return Ok(None);
        }
        let len = u64::from(u32_at(&head, 4)).min(end - at - 8);
        Ok(Some(([head[0], head[1], head[2], head[3]], at + 8, len)))
    }
    fn list(&mut self, mut at: u64, end: u64) -> Result<()> {
        for _ in 0..CHUNKS {
            let Some((id, body, len)) = self.chunk(at, end)? else {
                break;
            };
            let size = match &id {
                b"smpl" => {
                    self.wide = (body, len);
                    0
                }
                b"sm24" => {
                    self.fine = Some((body, len));
                    0
                }
                b"phdr" => 38,
                b"inst" => 22,
                b"pbag" | b"ibag" | b"pgen" | b"igen" => 4,
                b"shdr" => 46,
                b"pmod" | b"imod" => {
                    // The last record only ends the list.
                    self.mods |= len > 10;
                    0
                }
                _ => 0,
            };
            if size > 0 {
                ensure!(len <= TABLE, "The tables of this SoundFont are too large");
                let mut data = vec![0; len as usize];
                self.file.seek(SeekFrom::Start(body))?;
                self.file.read_exact(&mut data)?;
                let table = Table { data, size };
                match &id {
                    b"phdr" => self.phdr = table,
                    b"inst" => self.inst = table,
                    b"pbag" => self.pbag = table,
                    b"ibag" => self.ibag = table,
                    b"pgen" => self.pgen = table,
                    b"igen" => self.igen = table,
                    _ => self.shdr = table,
                }
            }
            at = body + len + (len & 1);
        }
        Ok(())
    }
    /// The zones of a row in `heads`, as lists of generators. The first may
    /// only hold what the others start from.
    fn zones(
        heads: &Table,
        place: usize,
        i: usize,
        bags: &Table,
        gens: &Table,
        last: u16,
    ) -> Zones {
        let mut out = Zones::default();
        let edge = |i: usize| heads.row(i).map(|r| u16_at(r, place));
        let (Some(from), Some(to)) = (edge(i), edge(i + 1)) else {
            return out;
        };
        for (n, b) in bags.span(from, to).enumerate() {
            let edge = |i: usize| bags.row(i).map(|r| u16_at(r, 0));
            let (Some(from), Some(to)) = (edge(b), edge(b + 1)) else {
                break;
            };
            let mut list = Generators::default();
            for g in gens.span(from, to) {
                let Some(row) = gens.row(g) else { break };
                list.put(u16_at(row, 0), u16_at(row, 2));
            }
            if list.get(last).is_some() {
                out.all.push(list);
            } else if n == 0 {
                out.global = list;
            }
        }
        out
    }
}
#[derive(Default)]
struct Zones {
    global: Generators,
    all: Vec<Generators>,
}
/// Values by their kind. A later one counts.
#[derive(Clone, Default)]
struct Generators(Vec<(u16, u16)>);
impl Generators {
    fn put(&mut self, kind: u16, value: u16) {
        match self.0.iter().position(|g| g.0 == kind) {
            Some(i) => self.0[i].1 = value,
            None if self.0.len() < 64 => self.0.push((kind, value)),
            None => {}
        }
    }
    fn get(&self, kind: u16) -> Option<u16> {
        self.0.iter().find(|g| g.0 == kind).map(|g| g.1)
    }
}
/// One zone of a preset with one of its instrument, and what both start from.
struct Pair<'a> {
    preset: [&'a Generators; 2],
    own: [&'a Generators; 2],
}
impl Pair<'_> {
    /// What the instrument says.
    fn raw(&self, kind: u16) -> Option<u16> {
        self.own.iter().find_map(|g| g.get(kind))
    }
    /// The same, with what the preset adds.
    fn sum(&self, kind: u16, usual: i32) -> i32 {
        let own = self.raw(kind).map_or(usual, |v| i32::from(v as i16));
        let more = self.preset.iter().find_map(|g| g.get(kind));
        own + more.map_or(0, |v| i32::from(v as i16))
    }
    /// Lowest and highest of a range, or None if both exclude each other.
    fn range(&self, kind: u16) -> Option<(u8, u8)> {
        let part = |all: &[&Generators; 2]| {
            let v = all.iter().find_map(|g| g.get(kind));
            v.map_or((0, 127), |v| ((v & 255) as u8, (v >> 8).min(127) as u8))
        };
        let (a, b) = (part(&self.own), part(&self.preset));
        let (low, high) = (a.0.max(b.0), a.1.min(b.1));
        (low <= high).then_some((low, high))
    }
}
/// Milliseconds from the format's own unit of time.
fn time(cents: i32) -> f32 {
    match cents {
        // What it uses for none at all.
        ..=-12_000 => 0.,
        c => ((f64::from(c.min(8_000)) / 1_200.).xexp2() * 1_000.) as f32,
    }
}

/// A preset, by its bank and program number.
#[derive(Clone, Debug, PartialEq)]
pub struct Program {
    pub name: String,
    pub bank: u16,
    pub number: u16,
}
/// Presets in the order of their banks and numbers.
fn sorted(font: &Font) -> Vec<(usize, Program)> {
    // The last one only ends the list.
    let mut all: Vec<_> = (0..font.phdr.len().saturating_sub(1).min(16_384))
        .filter_map(|i| {
            let row = font.phdr.row(i)?;
            let program = Program {
                name: text_at(row, 0),
                bank: u16_at(row, 22),
                number: u16_at(row, 20),
            };
            Some((i, program))
        })
        .collect();
    all.sort_by_key(|(i, p)| (p.bank, p.number, *i));
    all
}
pub fn programs(path: &Path) -> Result<Vec<Program>> {
    let font = Font::open(path)?;
    Ok(sorted(&font).into_iter().map(|p| p.1).collect())
}

/// A sample as its header describes it.
#[derive(Clone, Copy)]
struct Header {
    start: u32,
    end: u32,
    from: u32,
    to: u32,
    rate: u32,
    root: u8,
    /// Cents.
    fine: i8,
    link: u16,
    /// 1 for mono, 2 for the right and 4 for the left of two.
    side: u16,
}
/// Samples of the file: one, and the other side if there is one.
type Ids = (usize, Option<usize>);
struct Made {
    zone: Zone,
    ids: Ids,
}

pub(super) fn read(path: &Path, program: usize, progress: &Progress) -> Result<Sound> {
    let mut font = Font::open(path)?;
    let all = sorted(&font);
    let (at, program) = all
        .get(program.min(all.len().saturating_sub(1)))
        .context("This SoundFont holds no presets")?;
    let mut report = Report::default();
    if font.mods {
        report.lost("Modulators");
    }
    let headers: Vec<Header> = (0..font.shdr.len())
        .filter_map(|i| font.shdr.row(i))
        .map(|r| Header {
            start: u32_at(r, 20),
            end: u32_at(r, 24),
            from: u32_at(r, 28),
            to: u32_at(r, 32),
            rate: u32_at(r, 36),
            root: r[40],
            fine: r[41] as i8,
            link: u16_at(r, 42),
            side: u16_at(r, 44),
        })
        .collect();
    let mut groups = Groups::default();
    let mut made: Vec<Made> = vec![];
    let mut pairs = 0;
    let presets = Font::zones(&font.phdr, 24, *at, &font.pbag, &font.pgen, gen::INSTRUMENT);
    'all: for preset in &presets.all {
        let inst = usize::from(preset.get(gen::INSTRUMENT).unwrap_or(0));
        if inst + 1 >= font.inst.len() {
            report.lost("Instruments that are missing");
            continue;
        }
        let zones = Font::zones(&font.inst, 20, inst, &font.ibag, &font.igen, gen::SAMPLE);
        for own in &zones.all {
            pairs += 1;
            if pairs > PAIRS || made.len() >= MAX_ZONES * 2 {
                report.lost(told!("Zones after the first {MAX_ZONES}", MAX_ZONES));
                break 'all;
            }
            let pair = Pair {
                preset: [preset, &presets.global],
                own: [own, &zones.global],
            };
            for g in pair.preset.iter().chain(&pair.own).flat_map(|g| &g.0) {
                // Some programs write out what does nothing.
                let idle = g.1 == 0 || g.0 == 56 && g.1 == 100;
                if let Some(name) = unused(g.0).filter(|_| !idle) {
                    report.lost(name);
                }
            }
            if let Some(m) = zone(&pair, &headers, &font, &mut groups, &mut report) {
                made.push(m);
            }
        }
    }
    let made = joined(made, &headers);
    let mut patch = plain();
    patch.name = program.name.clone();
    let mut bank: Bank = vec![];
    let mut known: HashMap<Ids, Option<(u16, f64)>> = HashMap::new();
    progress.begin(made.len() as u64);
    for Made { mut zone, ids } in made {
        progress.step(1)?;
        if patch.zones.len() == MAX_ZONES {
            report.lost(told!("Zones after the first {MAX_ZONES}", MAX_ZONES));
            break;
        }
        let place = match known.get(&ids) {
            Some(p) => *p,
            None => {
                let media = font.sample(&headers, ids, progress)?;
                let place = match media {
                    Some(m) if bank.len() < bank::MAX_SAMPLES => {
                        let whole = f64::from(headers[ids.0].end - headers[ids.0].start);
                        let scale = m.frames as f64 / whole;
                        bank.push(m);
                        Some(((bank.len() - 1) as u16, scale))
                    }
                    _ => None,
                };
                known.insert(ids, place);
                place
            }
        };
        let Some((sample, scale)) = place else {
            report.lost("Samples that cannot be read");
            continue;
        };
        let frames = bank[sample as usize].frames;
        let at = |v: u64| ((v as f64 * scale).round() as u64).min(frames);
        zone.sample = sample;
        (zone.start, zone.end) = (at(zone.start), at(zone.end));
        let turn = zone.repeat.map(|(a, b)| (at(a), at(b)));
        if zone.start >= zone.end {
            continue;
        }
        fit(&mut zone, turn, 0);
        zone.leave &= zone.repeat.is_some();
        patch.zones.push(zone);
    }
    ensure!(
        !patch.zones.is_empty(),
        "This preset has no samples that can be read"
    );
    report.kept(told!("{zones} zones", zones = patch.zones.len()));
    Ok(Sound {
        patch,
        bank,
        report,
    })
}
/// Places count from the start of the sample, in frames of the file.
fn zone(
    pair: &Pair,
    headers: &[Header],
    font: &Font,
    groups: &mut Groups,
    report: &mut Report,
) -> Option<Made> {
    let id = usize::from(pair.raw(gen::SAMPLE)?);
    let h = headers.get(id).filter(|_| id + 1 < headers.len());
    let Some(h) = h.filter(|h| h.start < h.end) else {
        report.lost("Samples that are missing");
        return None;
    };
    if h.side & 0x8000 != 0 {
        report.lost("Samples that a synthesizer has built in");
        return None;
    }
    let (low, high) = pair.range(gen::KEYS)?;
    let (soft, loud) = pair.range(gen::VELOCITIES)?;
    let len = i64::from(h.end - h.start);
    let far = |near: u16, far: u16| -> i64 {
        // Places belong to the instrument alone.
        let part = |k: u16| i64::from(pair.raw(k).map_or(0, |v| v as i16));
        part(near) + part(far) * 32_768
    };
    let place = |v: i64| v.clamp(0, len) as u64;
    let start = place(far(gen::START, gen::START_FAR));
    let end = place(len + far(gen::END, gen::END_FAR));
    let name = font.shdr.row(id).map_or(String::new(), |r| text_at(r, 0));
    let root = match pair.raw(gen::ROOT) {
        Some(k) if k < 128 => k as i32,
        _ if h.root < 128 => i32::from(h.root),
        _ => 60,
    };
    let tune = pair.sum(gen::COARSE, 0).clamp(-120, 120) * 100
        + pair.sum(gen::FINE, 0).clamp(-9_900, 9_900)
        + i32::from(h.fine);
    let more = (f64::from(tune) / 100.).round() as i32;
    let mut z = Zone::new(name, 0, len as u64, (root - more).clamp(0, 127) as u8);
    let left = root - more - i32::from(z.root);
    z.cents = (tune - more * 100 - left * 100).clamp(-1_200, 1_200) as i16;
    (z.low, z.high, z.soft, z.loud) = (low, high, soft.max(1), loud.max(1));
    (z.start, z.end) = (start, end);
    if start >= end || z.soft > z.loud {
        return None;
    }
    let from = i64::from(h.from) - i64::from(h.start) + far(gen::LOOP_START, gen::LOOP_START_FAR);
    let to = i64::from(h.to) - i64::from(h.start) + far(gen::LOOP_END, gen::LOOP_END_FAR);
    let mode = pair.raw(gen::MODES).unwrap_or(0) & 3;
    if matches!(mode, 1 | 3) {
        z.repeat = Some((place(from), place(to)));
        z.leave = mode == 3;
    }
    let quiet = pair.sum(gen::ATTENUATION, 0).clamp(0, 1_440);
    z.gain = (-quiet as f32 / 10.).max(-60.);
    z.pan = (pair.sum(gen::PAN, 0) as f32 / 500.).clamp(-1., 1.);
    z.choke = groups.of(pair.raw(gen::CLASS).unwrap_or(0).into(), report);
    let ms = |kind| time(pair.sum(kind, -12_000));
    let cutoff = pair.sum(gen::CUTOFF, 13_500);
    z.own = Some(Own {
        delay: ms(gen::DELAY),
        attack: ms(gen::ATTACK),
        hold: ms(gen::HOLD),
        decay: ms(gen::DECAY),
        // As decibels below the top.
        sustain: match pair.sum(gen::SUSTAIN, 0).clamp(0, 1_440) {
            1_000.. => 0.,
            v => 100. * 10f32.xpowf(-v as f32 / 200.),
        },
        release: ms(gen::RELEASE),
        cutoff: (cutoff < 13_500).then(|| {
            let hertz = 8.176 * (f64::from(cutoff.max(1_500)) / 1_200.).xexp2();
            hertz.clamp(20., 20_000.) as f32
        }),
    });
    Some(Made {
        zone: z,
        ids: (id, None),
    })
}
/// Put both sides of stereo samples together, where all else is the same.
fn joined(all: Vec<Made>, headers: &[Header]) -> Vec<Made> {
    let mut out: Vec<Made> = vec![];
    // Sides that wait for the other, by their sample.
    let mut waiting: HashMap<usize, Vec<usize>> = HashMap::new();
    for m in all {
        let h = &headers[m.ids.0];
        let link = usize::from(h.link);
        let pairs = matches!(h.side, 2 | 4)
            && headers.get(link).is_some_and(|o| {
                usize::from(o.link) == m.ids.0
                    && o.side == 6 - h.side
                    && o.rate == h.rate
                    && o.end.wrapping_sub(o.start) == h.end - h.start
            });
        if !pairs {
            out.push(m);
            continue;
        }
        let alike = |o: &Made| {
            let place = |z: &Zone| Zone {
                pan: 0.,
                name: String::new(),
                ..z.clone()
            };
            o.ids.1.is_none() && place(&o.zone) == place(&m.zone)
        };
        let found = waiting.get_mut(&link).and_then(|w| {
            let i = w.iter().position(|i| alike(&out[*i]))?;
            Some(w.swap_remove(i))
        });
        match found {
            Some(i) => {
                let (this, other) = (m.ids.0, out[i].ids.0);
                // The left one comes first.
                out[i].ids = match h.side {
                    4 => (this, Some(other)),
                    _ => (other, Some(this)),
                };
                // Hard left and right cancel out. What is left is meant.
                out[i].zone.pan = ((out[i].zone.pan + m.zone.pan) / 2.).clamp(-1., 1.);
            }
            None => {
                waiting.entry(m.ids.0).or_default().push(out.len());
                out.push(m);
            }
        }
    }
    out
}
impl Font {
    /// One sample at our rate. None if it is damaged.
    fn sample(
        &mut self,
        headers: &[Header],
        (one, other): Ids,
        progress: &Progress,
    ) -> Result<Option<Arc<Media>>> {
        let left = self.frames(&headers[one])?;
        let right = match other {
            Some(o) => self.frames(&headers[o])?,
            None => None,
        };
        let Some(left) = left.filter(|l| !l.is_empty()) else {
            return Ok(None);
        };
        let rate = headers[one].rate;
        // Some files leave it out.
        let rate = if (400..=200_000).contains(&rate) {
            rate
        } else {
            44_100
        };
        let mut temp = NamedTempFile::new()?;
        let form = WavSpec {
            channels: 1 + u16::from(right.is_some()),
            sample_rate: rate,
            bits_per_sample: 32,
            sample_format: SampleFormat::Float,
        };
        let mut wav = WavWriter::new(BufWriter::new(temp.as_file_mut()), form)?;
        for (i, x) in left.iter().enumerate() {
            wav.write_sample(*x)?;
            if let Some(r) = &right {
                wav.write_sample(r.get(i).copied().unwrap_or(0.))?;
            }
        }
        wav.finalize()?;
        let quiet = Progress::default();
        progress.step(0)?;
        let mut done = decode::decode(temp.path(), Default::default(), &quiet)?;
        Ok(done.parts.pop().map(|p| p.media))
    }
    fn frames(&mut self, h: &Header) -> Result<Option<Vec<f32>>> {
        let (from, count) = (u64::from(h.start), u64::from(h.end - h.start));
        let inside = from
            .checked_add(count)
            .is_some_and(|end| end * 2 <= self.wide.1);
        if !inside || count > LONGEST {
            return Ok(None);
        }
        let mut bytes = vec![0; count as usize * 2];
        self.file.seek(SeekFrom::Start(self.wide.0 + from * 2))?;
        if self.file.read_exact(&mut bytes).is_err() {
            return Ok(None);
        }
        let fine = self.fine.filter(|f| from + count <= f.1);
        let mut low = vec![];
        if let Some((at, _)) = fine {
            low.resize(count as usize, 0);
            self.file.seek(SeekFrom::Start(at + from))?;
            if self.file.read_exact(&mut low).is_err() {
                low.clear();
            }
        }
        let value = |(i, b): (usize, &[u8])| {
            let high = i32::from(i16::from_le_bytes([b[0], b[1]])) << 8;
            let low = low.get(i).map_or(0, |l| i32::from(*l));
            (high | low) as f32 / 8_388_608.
        };
        Ok(Some(bytes.chunks_exact(2).enumerate().map(value).collect()))
    }
}
