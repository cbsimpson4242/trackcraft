// SPDX-License-Identifier: GPL-3.0-or-later
//! Two devices that call up what is stored in gear: a program on one channel,
//! or a song.
use super::*;

const BANKS: &[&str] = &["None", "High", "High, low"];
pub(super) const LOAD: usize = 5;
const START: usize = 6;
pub(super) const CHANGE: usize = 7;
pub(in crate::audio::sound) const PROGRAM: &[Spec] = &[
    count("Program", 1., 128., 1.),
    pick("Bank", BANKS, 0),
    count("Bank high", 0., 127., 0.),
    count("Bank low", 0., 127., 0.),
    count("Channel", 1., 16., 1.),
    pick("On load", OFF_ON, 1),
    pick("On start", OFF_ON, 1),
    pick("On change", OFF_ON, 1),
];
const FOLLOWS: &[&str] = &["Off", "Scenes"];
pub(super) const SONG_LOAD: usize = 2;
const SONG_START: usize = 3;
pub(super) const SONG_CHANGE: usize = 4;
const TRANSPORT: usize = 5;
pub(in crate::audio::sound) const SONG: &[Spec] = &[
    count("Song", 1., 128., 1.),
    pick("Follow", FOLLOWS, 0),
    pick("On load", OFF_ON, 0),
    pick("On start", OFF_ON, 1),
    pick("On change", OFF_ON, 1),
    pick("Transport", OFF_ON, 0),
];
/// The least between two programs or songs, for gear that has to load them: a
/// fiftieth of a second, in frames.
fn apart(rate: Rate) -> (Rate, i64) {
    (rate, i64::from(rate.hz()) / 50)
}

pub(in crate::audio::sound) fn idle(p: &[f32], n: usize) -> bool {
    (n == 2 || n == 3) && kit::choice(p[1]) < n - 1
}
/// The program, then both parts of the bank as far as they are sent.
pub(in crate::audio::sound) fn drawn(p: &[f32]) -> Vec<Option<f32>> {
    let bank = |n: usize| (!idle(p, n)).then_some(p[n] / 127.);
    vec![Some(less(p[0]) as f32 / 127.), bank(2), bank(3)]
}
/// The songs that go with the first scenes, or the only one.
pub(in crate::audio::sound) fn songs(p: &[f32]) -> Vec<Option<f32>> {
    let one = |i: u8| (less(p[0]) + i).min(127) as f32 / 127.;
    let there = |i: &u8| *i == 0 || kit::choice(p[1]) == 1;
    (0..8).map(|i| Some(i).filter(there).map(one)).collect()
}
/// From one to 128, as it is shown, to what is sent.
fn less(v: f32) -> u8 {
    (v.round().clamp(1., 128.) as u8) - 1
}
pub(super) fn message(p: &[f32]) -> Bytes {
    let channel = less(p[4]).min(15);
    let (cc, pc) = (0xb0 | channel, 0xc0 | channel);
    let bank = |n: usize| (p[n].round().max(0.) as u8).min(127);
    let program = less(p[0]);
    match kit::choice(p[1]) {
        0 => Bytes::of(&[pc, program]),
        1 => Bytes::of(&[cc, 0, bank(2), pc, program]),
        _ => Bytes::of(&[cc, 0, bank(2), cc, 32, bank(3), pc, program]),
    }
}
/// The song, or the one that goes with a scene.
pub(super) fn song(p: &[f32], scene: Option<u16>) -> Bytes {
    let first = less(p[0]) as u16;
    let ahead = scene.filter(|_| kit::choice(p[1]) == 1).unwrap_or(0);
    Bytes::of(&[0xf3, (first + ahead).min(127) as u8])
}

pub(in crate::audio::sound) struct Program {
    told: Told,
    out: Outbox,
}
impl Program {
    pub fn new() -> Self {
        Self {
            told: Told::default(),
            out: Outbox::new(),
        }
    }
}
impl Device for Program {
    fn tick(&mut self, _: &[f32], _: &Tick) {}
    fn run(&mut self, p: &Ramp, _: &mut [f32], cue: &Cue) {
        if !cue.song(0).begun {
            return;
        }
        let (p, apart) = (p.to, apart(p.rate));
        let when = (kit::on(p[START]), kit::on(p[CHANGE]));
        let place = (rank::PROGRAM, 0);
        self.told
            .tell(&mut self.out, cue.due(0), place, message(p), when, apart);
    }
    fn letters(&mut self) -> Option<&mut Vec<Letter>> {
        Some(&mut self.out.0)
    }
}

pub(in crate::audio::sound) struct Setlist {
    told: Told,
    /// The scene that was reached last.
    scene: Option<u16>,
    carrier: Carrier,
    out: Outbox,
}
impl Setlist {
    pub fn new() -> Self {
        Self {
            told: Told::default(),
            scene: None,
            carrier: Carrier::new(1),
            out: Outbox::new(),
        }
    }
}
impl Device for Setlist {
    fn tick(&mut self, _: &[f32], _: &Tick) {}
    fn run(&mut self, p: &Ramp, buf: &mut [f32], cue: &Cue) {
        let apart = apart(p.rate);
        let (p, frames) = (p.to, buf.len() / 2);
        let when = (kit::on(p[SONG_START]), kit::on(p[SONG_CHANGE]));
        let at = cue.due(0);
        if cue.song(0).begun {
            // A scene begins on a frame of its own.
            let turn = cue.scene().filter(|(from, _)| *from < at + frames as i64);
            let on = turn.map_or(at, |(from, _)| from.max(at));
            self.scene = turn.map(|(_, scene)| scene).or(self.scene);
            let now = song(p, self.scene);
            let place = (rank::SONG, 0);
            self.told.tell(&mut self.out, on, place, now, when, apart);
        }
        if !kit::on(p[TRANSPORT]) {
            return;
        }
        let mut i = 0;
        while i < frames {
            let song = cue.song(i);
            let n = (frames - i)
                .min(song.room.min(frames as u64) as usize)
                .max(1);
            self.carrier.go(&song, n, cue.due(i), true, &mut self.out);
            i += n;
        }
    }
    fn letters(&mut self) -> Option<&mut Vec<Letter>> {
        Some(&mut self.out.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_and_songs_have_their_bytes() {
        let say = |all: &[f32]| message(all).get().to_vec();
        let rest = [1., 1., 1.];
        let with = |head: [f32; 5]| say(&[&head[..], &rest].concat());
        assert_eq!(with([1., 0., 5., 6., 1.]), [0xc0, 0]);
        assert_eq!(with([128., 1., 5., 6., 16.]), [0xbf, 0, 5, 0xcf, 127]);
        let whole = [0xb1, 0, 5, 0xb1, 32, 6, 0xc1, 9];
        assert_eq!(with([10., 2., 5., 6., 2.]), whole);
        let p = [10., 0., 0., 0., 0., 0.];
        assert_eq!(song(&p, Some(3)).get(), [0xf3, 9]);
        let p = [10., 1., 0., 0., 0., 0.];
        assert_eq!(song(&p, None).get(), [0xf3, 9]);
        assert_eq!(song(&p, Some(3)).get(), [0xf3, 12]);
        assert_eq!(song(&p, Some(500)).get(), [0xf3, 127]);
    }
}
