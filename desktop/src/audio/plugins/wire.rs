// SPDX-License-Identifier: GPL-3.0-or-later
//! What the two processes tell each other around a block, and how large pieces
//! of data travel. Numbers have the byte order of the computer, since both ends
//! are on the same one.
use super::{helper::Moment, sides::Sides, *};
use crate::session::rate::Rate;
use serde::de::DeserializeOwned;

/// A MIDI message of up to three bytes, at a frame of a block.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Midi {
    pub at: u16,
    pub data: [u8; 3],
}
const MIDI: usize = 5;
/// Messages of either way in one block.
pub const MOST: usize = 16384;

/// A further output of an instrument.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Output {
    pub name: String,
    pub channels: u8,
}
/// What is known only while a plugin runs. It is not saved, so it makes no
/// difference between two that are the same but for it.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Known(pub Vec<Output>);
impl Known {
    fn none(&self) -> bool {
        self.0.is_empty()
    }
}
impl PartialEq for Known {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}
impl std::ops::Deref for Known {
    type Target = Vec<Output>;
    fn deref(&self) -> &Vec<Output> {
        &self.0
    }
}
/// What an opened plugin is and has.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Opened {
    #[serde(default, skip_serializing_if = "super::plain")]
    pub latency: u32,
    #[serde(default, skip_serializing_if = "super::plain")]
    pub tail: u32,
    /// Plays notes.
    #[serde(default, skip_serializing_if = "super::plain")]
    pub instrument: bool,
    /// Has another input to listen to.
    #[serde(default, skip_serializing_if = "super::plain")]
    pub side: bool,
    /// All of those inputs by name, for as long as it runs.
    #[serde(default, skip_serializing_if = "Known::none")]
    pub sides: Known,
    /// Takes notes, sends notes, and has no sound of its own.
    #[serde(default, skip_serializing_if = "super::plain")]
    pub hears: bool,
    #[serde(default, skip_serializing_if = "super::plain")]
    pub sends: bool,
    #[serde(default, skip_serializing_if = "super::plain")]
    pub silent: bool,
    #[serde(default, skip_serializing_if = "super::plain")]
    pub editor: bool,
    #[serde(default, skip_serializing_if = "super::plain")]
    pub presets: bool,
    #[serde(default, skip_serializing_if = "super::plain")]
    pub outs: Vec<Output>,
    /// Parameters that can be moved for single notes while their values stay.
    #[serde(default, skip_serializing_if = "super::plain")]
    pub noted: Vec<u32>,
    /// The same where all notes on one key move together.
    #[serde(default, skip_serializing_if = "super::plain")]
    pub keyed: Vec<u32>,
    /// Voices it has, if it can play one key several times at once and tells
    /// those notes apart. Zero if not.
    #[serde(default, skip_serializing_if = "super::plain")]
    pub voices: u32,
}
impl Opened {
    /// Whether a host can move this parameter for one note alone.
    pub fn moves_notes(&self, id: u32) -> bool {
        self.noted.contains(&id) || self.keyed.contains(&id)
    }
}
/// How far a parameter is from its value for one note, or for all on a key if
/// the note has no number.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Nudge {
    pub at: u16,
    pub key: u8,
    pub channel: u8,
    pub note: i32,
    pub id: u32,
    /// In the parameter's own unit. It is added to the value.
    pub amount: f64,
}
const NUDGE: usize = 20;
/// Most of them in one block.
const MOST_NUDGES: usize = 1 << 16;
/// The buses beyond the main ones that are connected.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Wanted {
    /// Side inputs, as bits from the first one on.
    pub sides: u32,
    /// Further outputs, from the first one on.
    pub outs: u8,
    /// Nobody waits for the sound, as in an export.
    pub offline: bool,
    pub rate: Rate,
}

pub type Transport = (bool, bool, Option<(Moment, Moment)>);

/// Everything a block may come with besides notes and audio.
#[derive(Default)]
pub struct Also<'a> {
    pub locate: Option<&'a [u8]>,
    pub transport: Option<Transport>,
    /// Further outputs to send back.
    pub outs: usize,
}
/// The lists among it, kept from block to block.
#[derive(Default)]
pub struct Lists {
    pub sets: Vec<(u32, f64)>,
    pub midi: Vec<Midi>,
    /// The side inputs that something is heard on, as bits, and their audio.
    pub which: u32,
    pub side: Vec<f32>,
}
impl Lists {
    pub fn sides(&self) -> Sides<'_> {
        Sides {
            which: self.which,
            pcm: &self.side,
        }
    }
}
const BAD: &str = "Invalid plugin block";
struct Reader<'a>(&'a [u8]);
impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let (head, rest) = self.0.split_at_checked(n).context(BAD)?;
        self.0 = rest;
        Ok(head)
    }
    fn byte(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }
    fn count(&mut self, most: usize) -> Result<usize> {
        let n = u32::from_ne_bytes(self.take(4)?.try_into()?) as usize;
        ensure!(n <= most, BAD);
        Ok(n)
    }
    fn float(&mut self) -> Result<f64> {
        let x = f64::from_ne_bytes(self.take(8)?.try_into()?);
        ensure!(x.is_finite(), BAD);
        Ok(x)
    }
    /// Reads messages into a list that is used again and again.
    fn midi(&mut self, list: &mut Vec<Midi>) -> Result<()> {
        let n = self.count(MOST)?;
        list.clear();
        list.extend(self.take(n * MIDI)?.chunks_exact(MIDI).map(|m| Midi {
            at: u16::from_ne_bytes([m[0], m[1]]),
            data: [m[2], m[3], m[4]],
        }));
        let sound = |m: &Midi| m.data[0] >= 0x80 && m.data[1] < 128 && m.data[2] < 128;
        ensure!(
            list.iter().all(sound) && list.is_sorted_by_key(|m| m.at),
            BAD
        );
        Ok(())
    }
}
fn floats(data: &[u8]) -> impl Iterator<Item = f32> + '_ {
    data.chunks_exact(4)
        .map(|b| f32::from_ne_bytes([b[0], b[1], b[2], b[3]]))
}
fn put_midi(out: &mut Vec<u8>, list: &[Midi]) {
    let list = &list[..list.len().min(MOST)];
    out.extend((list.len() as u32).to_ne_bytes());
    for m in list {
        out.extend(m.at.to_ne_bytes());
        out.extend(m.data);
    }
}

/// The numbers of the notes in a block, and how far they are moved.
pub fn put_nudges(out: &mut Vec<u8>, ids: &[i32], nudges: &[Nudge]) {
    out.extend((ids.len() as u32).to_ne_bytes());
    ids.iter().for_each(|id| out.extend(id.to_ne_bytes()));
    let nudges = &nudges[..nudges.len().min(MOST_NUDGES)];
    out.extend((nudges.len() as u32).to_ne_bytes());
    for n in nudges {
        out.extend(n.at.to_ne_bytes());
        out.extend([n.key, n.channel]);
        out.extend(n.note.to_ne_bytes());
        out.extend(n.id.to_ne_bytes());
        out.extend(n.amount.to_ne_bytes());
    }
}
/// The same read back, with what comes behind them.
pub fn nudges<'a>(data: &'a [u8], ids: &mut Vec<i32>, nudges: &mut Vec<Nudge>) -> Result<&'a [u8]> {
    let mut r = Reader(data);
    let n = r.count(MAX_NOTES)?;
    let number = |b: &[u8]| i32::from_ne_bytes([b[0], b[1], b[2], b[3]]);
    ids.clear();
    ids.extend(r.take(n * 4)?.chunks_exact(4).map(number));
    let n = r.count(MOST_NUDGES)?;
    nudges.clear();
    nudges.extend(r.take(n * NUDGE)?.chunks_exact(NUDGE).map(|b| Nudge {
        at: u16::from_ne_bytes([b[0], b[1]]),
        key: b[2],
        channel: b[3],
        note: number(&b[4..]),
        id: number(&b[8..]) as u32,
        amount: f64::from_ne_bytes([b[12], b[13], b[14], b[15], b[16], b[17], b[18], b[19]]),
    }));
    let sound = |n: &Nudge| n.key < 128 && n.channel < 16 && n.amount.is_finite();
    ensure!(
        ids.iter().all(|id| *id >= -1)
            && nudges.iter().all(sound)
            && nudges.is_sorted_by_key(|n| n.at),
        BAD
    );
    Ok(r.0)
}

impl<'a> Also<'a> {
    /// These things, the operation they are for, and its own data.
    pub fn read(data: &'a [u8], lists: &mut Lists) -> Result<(Self, u8, &'a [u8])> {
        let mut r = Reader(data);
        lists.sets.clear();
        lists.side.clear();
        lists.which = 0;
        let mut also = Self::default();
        let size = r.byte()? as usize;
        if size > 0 {
            also.locate = Some(r.take(size)?);
        }
        let flags = r.byte()?;
        if flags & 1 != 0 {
            let cycle = flags & 8 != 0;
            let mut four = [0.; 4];
            if cycle {
                for x in &mut four {
                    *x = r.float()?;
                }
            }
            let [a, b, c, d] = four;
            let cycle = cycle.then_some(((a, b), (c, d)));
            also.transport = Some((flags & 2 != 0, flags & 4 != 0, cycle));
        }
        for _ in 0..r.count(MAX_PARAMS)? {
            let id = u32::from_ne_bytes(r.take(4)?.try_into()?);
            lists.sets.push((id, r.float()?));
        }
        r.midi(&mut lists.midi)?;
        also.outs = r.byte()? as usize;
        ensure!(also.outs < helper::MAX_BUSES, BAD);
        lists.which = u32::from_ne_bytes(r.take(4)?.try_into()?);
        if lists.which != 0 {
            let frames = r.count(MAX_FRAMES)?;
            let count = lists.which.count_ones() as usize;
            lists.side.extend(floats(r.take(count * frames * 8)?));
            ensure!(lists.side.iter().all(|x| x.is_finite()), BAD);
        }
        let op = r.byte()?;
        ensure!(op != helper::ALSO, BAD);
        Ok((also, op, r.0))
    }
    /// The lists come separately.
    pub fn write(&self, out: &mut Vec<u8>, sets: &[(u32, f64)], midi: &[Midi], sides: Sides) {
        let locate = self.locate.unwrap_or(&[]);
        out.push(locate.len() as u8);
        out.extend(locate);
        match self.transport {
            None => out.push(0),
            Some((playing, recording, cycle)) => {
                let bit = |on: bool, n: u8| u8::from(on) << n;
                out.push(1 | bit(playing, 1) | bit(recording, 2) | bit(cycle.is_some(), 3));
                if let Some(((a, b), (c, d))) = cycle {
                    out.extend([a, b, c, d].iter().flat_map(|x: &f64| x.to_ne_bytes()));
                }
            }
        }
        out.extend((sets.len() as u32).to_ne_bytes());
        for (id, value) in sets {
            out.extend(id.to_ne_bytes());
            out.extend(value.to_ne_bytes());
        }
        put_midi(out, midi);
        out.push(self.outs as u8);
        out.extend(sides.which.to_ne_bytes());
        if sides.which != 0 {
            let frames = sides.pcm.len() as u32 / 2 / sides.which.count_ones();
            out.extend(frames.to_ne_bytes());
            out.extend(sides.pcm.iter().flat_map(|x| x.to_ne_bytes()));
        }
    }
}

/// What comes back behind the sound.
pub struct Back<'a> {
    pub outs: &'a [f32],
    pub heard: &'a [Midi],
    pub latency: u32,
    pub tail: u32,
    /// Share of the block's own duration that the plugin worked.
    pub load: f32,
    /// Numbers of the notes that have ended, for a host that gave numbers.
    pub ended: Option<&'a [i32]>,
}
impl Back<'_> {
    pub fn write(&self, out: &mut Vec<u8>) {
        out.extend(self.outs.iter().flat_map(|x| x.to_ne_bytes()));
        put_midi(out, self.heard);
        out.extend(self.latency.to_ne_bytes());
        out.extend(self.tail.to_ne_bytes());
        out.extend(self.load.to_ne_bytes());
        if let Some(ended) = self.ended {
            let ended = &ended[..ended.len().min(MAX_NOTES)];
            out.extend((ended.len() as u32).to_ne_bytes());
            ended.iter().for_each(|id| out.extend(id.to_ne_bytes()));
        }
    }
}
/// The same as the host keeps it from block to block.
#[derive(Default)]
pub struct Received {
    /// Stereo blocks one after another.
    pub outs: Vec<f32>,
    pub heard: Vec<Midi>,
    pub latency: u32,
    pub tail: u32,
    pub load: f32,
    /// Notes were given numbers, so the answer tells which ones have ended.
    pub numbered: bool,
    pub ended: Vec<i32>,
    /// Exclusive messages from the plugin.
    pub said: long::Long,
}
impl Received {
    /// The same for a reply that exclusive messages follow.
    pub fn read_more(&mut self, reply: &[u8], outs: usize, pcm: &mut [f32]) -> Result<()> {
        const SHORT: &str = "Plugin returned a partial block";
        let (size, rest) = reply.split_at_checked(4).context(SHORT)?;
        let size = u32::from_ne_bytes(size.try_into()?) as usize;
        let (reply, rest) = rest.split_at_checked(size).context(SHORT)?;
        let rest = self.said.read(rest)?;
        ensure!(rest.is_empty(), SHORT);
        self.read(reply, outs, pcm)
    }
    /// Splits a reply to a block of `samples`, of which `pcm` takes the sound.
    pub fn read(&mut self, reply: &[u8], outs: usize, pcm: &mut [f32]) -> Result<()> {
        const SHORT: &str = "Plugin returned a partial block";
        let size = pcm.len() * 4;
        let (sound, rest) = reply.split_at_checked(size).context(SHORT)?;
        let (further, rest) = rest.split_at_checked(size * outs).context(SHORT)?;
        let mut r = Reader(rest);
        r.midi(&mut self.heard)?;
        self.latency = u32::from_ne_bytes(r.take(4)?.try_into()?);
        self.tail = u32::from_ne_bytes(r.take(4)?.try_into()?);
        self.load = f32::from_ne_bytes(r.take(4)?.try_into()?);
        self.ended.clear();
        if self.numbered {
            let n = r.count(MAX_NOTES)?;
            let all = r.take(n * 4)?.chunks_exact(4);
            let all = all.map(|b| i32::from_ne_bytes([b[0], b[1], b[2], b[3]]));
            self.ended.extend(all);
        }
        ensure!(r.0.is_empty(), SHORT);
        self.outs.clear();
        self.outs.extend(floats(further));
        for (x, y) in pcm.iter_mut().zip(floats(sound)) {
            *x = y;
        }
        Ok(())
    }
}

/// A description followed by raw data of any size.
pub fn with_state<T: Serialize>(head: &T, state: &[u8]) -> Result<Vec<u8>> {
    let head = serde_json::to_vec(head)?;
    let mut out = Vec::with_capacity(4 + head.len() + state.len());
    out.extend((head.len() as u32).to_ne_bytes());
    out.extend(head);
    out.extend(state);
    Ok(out)
}
pub fn read_state<T: DeserializeOwned>(data: &[u8]) -> Result<(T, &[u8])> {
    let mut r = Reader(data);
    let size = r.count(MAX_MESSAGE)?;
    Ok((serde_json::from_slice(r.take(size)?)?, r.0))
}
