// SPDX-License-Identifier: GPL-3.0-or-later
//! Letting a result be heard before it is chosen. The project is not touched:
//! what sounds is a small session that a thread makes for it. It leaves the
//! program through the port in `audio/preview.rs` and nowhere else.
use super::{phrases::Phrase, *};
use crate::studio::midi::instrument::waves;
use crate::audio::wavetable::Own;
use crate::audio::{
    automation::{self as auto, Owner},
    instruments,
    modulation::Route,
    preview::{Booth, Phase, Show},
    sound::{Kind as Device, Module},
};
use session::{
    folders, launcher,
    library::supplied,
    preset::{
        content::{base, ClipSound, Content, Spot, TrackSound},
        rack::{Put, Rack, Voice, Which},
    },
    Note, STEP,
};

/// Where the cutoff stands among the settings of a low-pass filter.
const CUTOFF: u8 = 1;
/// Longest preview.
const MOST: u64 = RATE as u64 * 60;
/// Bars of a clip that are played with devices.
const BARS: u64 = 4;
/// What rings on after the last note.
const TAIL: u64 = RATE as u64 * 2;
/// Its place on the device is given back after so long.
const IDLE: Duration = Duration::from_secs(8);

#[derive(Default)]
pub struct Hearing {
    booth: Option<Booth>,
    /// It sounds in the output of the song.
    in_song: bool,
    name: String,
    pub(super) phase: Phase,
    /// All results are heard in turn, see `parade.rs`.
    pub(super) parade: Option<parade::Parade>,
    since: Option<Instant>,
    /// Tests have no output, and look at what would be heard.
    #[cfg(test)]
    pub made: Option<Result<Show>>,
}
impl Hearing {
    pub(in crate::studio) fn active(&self) -> bool {
        matches!(self.phase, Phase::Preparing | Phase::Sounding)
    }
}

/// What a preview is made from. A thread has it to itself.
pub(super) struct Stage {
    song: Session,
    track: usize,
    /// Where the song is.
    at: u64,
    fit: bool,
}
impl Stage {
    /// An empty song with the tempos and meters of this one. What is heard lies
    /// where the song is, so that it follows them as it would when it is put
    /// there.
    fn bare(&self) -> Session {
        take::frame_of(&self.song)
    }
    /// The chosen track with one of its clips, away from the song.
    fn own(&self) -> Result<Option<(Session, u64)>> {
        let Some(t) = self.song.tracks.get(self.track) else {
            return Ok(None);
        };
        let clips = t.lane.clips.iter().filter(|c| !c.is_blank() && c.heard());
        // The one that plays now, or else the nearest.
        let away = |c: &&session::Clip| match c.start <= self.at && self.at < c.end() {
            true => 0,
            false => c.start.abs_diff(self.at).min(c.end().abs_diff(self.at)) + 1,
        };
        let Some(clip) = clips.min_by_key(away) else {
            return Ok(None);
        };
        let mut s = self.bare();
        let mut sound = TrackSound::of(&self.song, self.track)?;
        (sound.lane.mute, sound.lane.solo) = (false, false);
        let top = folders::Place {
            folder: 0,
            index: 0,
        };
        s.put_track(&sound, top)?;
        let part = ClipSound::to_hear(&self.song, self.track, clip)?;
        let bars = s.section(self.at).measure() * BARS as f64;
        let most = s.ahead(self.at, bars) - self.at;
        let (track, at, _) = s.hear_clip(&part, Spot::Song(Some(0), self.at))?;
        ensure!(track == 0, "This track cannot be heard alone");
        s.conform()?;
        let len = at.map_or(0, |at| s.tracks[0].lane.clips[at].len);
        Ok(Some((s, len.min(most))))
    }
    /// A few notes for whatever has none.
    fn phrase(&self, rack: Rack, how: Phrase) -> Result<(Session, u64)> {
        let mut s = self.bare();
        let mut sound = TrackSound::with("Preview", rack);
        sound.keys = true;
        sound.lane.volume = 0.7;
        let top = folders::Place {
            folder: 0,
            index: 0,
        };
        s.put_track(&sound, top)?;
        let t = &mut s.tracks[0];
        let seq = t.sequence()?;
        let notes: Vec<Note> = match seq.percussive() {
            true => {
                let note = |step: u32, key: u8, len: u32, velocity: u8| Note {
                    tick: step * STEP,
                    key,
                    len: len * STEP,
                    velocity,
                    expression: Default::default(),
                    ops: Default::default(),
                };
                let first = base(&seq);
                let beat = [
                    (0, 0),
                    (4, 1),
                    (8, 0),
                    (12, 1),
                    (2, 2),
                    (6, 2),
                    (10, 2),
                    (14, 3),
                ];
                let more = [
                    (16, 0),
                    (18, 4),
                    (20, 1),
                    (22, 5),
                    (24, 6),
                    (26, 7),
                    (28, 1),
                ];
                let all = beat.into_iter().chain(more);
                all.map(|(step, pad)| note(step, first + pad, 1, 100))
                    .collect()
            }
            false => how.notes(),
        };
        let len = session::Sequence::new(seq.bpm, 2).frames();
        let clip = s.tracks[0].append_notes(notes, len)?;
        let len = self.alone(&mut s, clip)?;
        Ok((s, len))
    }
    /// A wavetable as the instrument that reads them plays it: one long note on
    /// the way from the first cycle to the last.
    pub(in crate::studio) fn swept(&self, own: Own) -> Result<Show> {
        let mut s = self.bare();
        let mut sound = waves::wavetable_sound(own, "Preview")?;
        sound.keys = true;
        sound.lane.volume = 0.7;
        let top = folders::Place {
            folder: 0,
            index: 0,
        };
        s.put_track(&sound, top)?;
        let seq = s.tracks[0].sequence()?;
        let note = Note {
            tick: 0,
            key: 48,
            len: session::sequence::BAR * 2,
            velocity: 100,
            expression: Default::default(),
            ops: Default::default(),
        };
        let len = session::Sequence::new(seq.bpm, 2).frames();
        let clip = s.tracks[0].append_notes(vec![note], len)?;
        let len = self.alone(&mut s, clip)?;
        let patch = s.tracks[0].sequence()?.patch.context("No instrument")?;
        let place = auto::Param::Patch {
            kind: patch.kind,
            id: "osc1.position".into(),
        };
        let point = |at: u64, value: f32| auto::Point::new(at, value, auto::Shape::Linear);
        let way = vec![point(self.at, 0.), point(self.at + len, 1.)];
        auto::store(&mut s, Owner::Track(0), &place, way)?;
        Ok(Self::show(s, self.at, len + TAIL / 4))
    }
    /// A modulator moves the cutoff of a filter over a plain sound that is rich
    /// enough to tell.
    fn moved(&self, rack: &Rack) -> Result<Show> {
        let list = &rack.modulation.list;
        let mut one = list.first().context("No modulator")?.clone();
        let mut heard = rack.clone();
        let mut tone = instruments::Patch::new(instruments::Kind::Polysynth);
        tone.set("filter.cutoff", 20_000.);
        heard.voice = Some(Voice::Collected(Box::new(tone), vec![]));
        heard.sound.enabled = true;
        heard.sound.insert(None, Module::new(Device::Lowpass))?;
        let to = auto::Param::Module {
            module: heard.sound.modules[0].id,
            kind: Device::Lowpass,
            param: CUTOFF,
        };
        one.routes = vec![Route {
            id: 1,
            to,
            amount: 0.5,
            on: true,
            output: 0,
            label: String::new(),
            around: false,
            down: false,
            eased: false,
        }];
        heard.modulation.list = vec![one];
        let (s, len) = self.phrase(heard, Phrase::Line)?;
        Ok(Self::show(s, self.at, len + TAIL / 4))
    }
    /// The same strike four times, louder and softer.
    fn strikes(&self, rack: Rack) -> Result<(Session, u64)> {
        let (mut s, _) = self.phrase(rack, Phrase::Line)?;
        let t = &mut s.tracks[0];
        let seq = t.sequence()?;
        let len = session::Sequence::new(seq.bpm, 2).frames();
        let first = base(&seq);
        let hit = |(k, velocity): (usize, u8)| Note {
            tick: k as u32 * 4 * STEP,
            key: first,
            len: STEP,
            velocity,
            expression: Default::default(),
            ops: Default::default(),
        };
        let notes = [110, 70, 100, 120].into_iter().enumerate().map(hit);
        let clip = t.append_notes(notes.collect(), len)?;
        let len = self.alone(&mut s, clip)?;
        Ok((s, len))
    }
    /// Put a clip where the song is, as the only one. Returns how long it is
    /// in the tempo there.
    fn alone(&self, s: &mut Session, mut clip: session::Clip) -> Result<u64> {
        clip.start = self.at;
        s.tracks[0].lane.clips = vec![clip];
        s.conform()?;
        Ok(s.tracks[0].lane.clips[0].len)
    }
    pub(super) fn show(s: Session, from: u64, frames: u64) -> Show {
        shown(s, from, frames)
    }
    /// Devices as they would sound on the chosen track, or with a few notes.
    fn devices(&self, kind: Kind, rack: &Rack, how: Phrase) -> Result<Show> {
        let rack = &supplied::sounding(rack.clone())?;
        let plays = rack.voice.is_some()
            || rack.rigged().is_some()
            || rack.plugin.as_ref().is_some_and(|p| p.0.instrument());
        if let (Kind::Drum, Some((kit, bank))) = (kind, &rack.pad) {
            let rack = Rack {
                voice: Some(Voice::Collected(kit.clone(), bank.clone())),
                ..Rack::default()
            };
            let (s, len) = self.strikes(rack)?;
            return Ok(Self::show(s, self.at, len));
        }
        let kit = matches!(kind, Kind::Kit);
        let own = match kit {
            // Another kit has its own sounds on the same keys.
            true if !self.drums() => None,
            _ => self.own()?.filter(|(s, _)| {
                !rack.wants_notes() || s.tracks.first().is_some_and(|t| t.takes_notes())
            }),
        };
        let (s, len) = match own {
            Some((mut s, len)) => {
                let put = match plays && (rack.count() == 1 || rack.count() == rack.held()) {
                    true => Put::Instead {
                        old: Which::Voice,
                        keep: false,
                    },
                    false => Put::After(None),
                };
                s.put_rack(Owner::Track(0), rack, put)?;
                (s, len)
            }
            None => self.phrase(rack.clone(), how)?,
        };
        Ok(Self::show(s, self.at, len + TAIL))
    }
    fn drums(&self) -> bool {
        let t = self.song.tracks.get(self.track);
        t.is_some_and(|t| t.takes_notes() && t.sequence().is_ok_and(|s| s.percussive()))
    }
    /// Read a result and make something to hear of it.
    pub(in crate::studio) fn make(&self, item: &Item) -> Result<Show> {
        let how = Phrase::of(&item.about.category);
        let content = match &item.origin {
            Origin::Factory(thing) => thing.content()?,
            Origin::Offered(..) => bail!("Its plug-in has to play this. Enter loads it"),
            Origin::File(path) if item.what == What::Sample => {
                let timed = self.fit.then(|| (take::frame_of(&self.song), self.at));
                let mut s = self.bare();
                // It is heard in the tempo of the song at once, and made as it
                // plays.
                let part = take::sample(item, path, timed, true)?;
                let (track, clip, _) = s.hear_clip(&part, Spot::Song(None, self.at))?;
                let len = s.tracks[track].lane.clips[clip.unwrap_or(0)].len;
                return Ok(Self::show(s, self.at, len));
            }
            Origin::File(path) if matches!(item.what, What::Midi | What::Project) => {
                return files::beginning(path, &item.what);
            }
            Origin::File(path) => {
                ensure!(item.describes_itself(), "Enter loads this");
                let (mut c, _) = Preset::read(path)?.content()?;
                if c.plugged() {
                    let (trusted, there) = preset::installed();
                    c.locate(&trusted, &there);
                }
                c
            }
        };
        match content {
            Content::Rack(kind, rack) => {
                if kind == Kind::Modulator {
                    return self.moved(&rack);
                }
                self.devices(kind, &rack, how)
            }
            Content::Track(t) => {
                let mut rack = t.rack.clone();
                rack.modulation = Default::default();
                self.devices(Kind::Chain, &rack, how)
            }
            Content::Whole(w) => inside::played(w.piece),
            Content::Clip(c) => {
                let mut s = self.bare();
                let (track, clip, _) = s.hear_clip(&c, Spot::Song(None, self.at))?;
                s.conform()?;
                let len = s.tracks[track].lane.clips[clip.unwrap_or(0)].len;
                Ok(Self::show(s, self.at, len + TAIL / 4))
            }
            Content::Pattern(p) => {
                use session::library::factory::Thing;
                let own = self.drums().then(|| self.own()).transpose()?.flatten();
                let mut s = match own {
                    Some((s, _)) => s,
                    None => {
                        let kit = Thing::Instrument(instruments::Kind::Drums, Some(0)).content()?;
                        let kit = kit.rack().context("No drum kit")?.clone();
                        self.phrase(kit, Phrase::Line)?.0
                    }
                };
                let clip = s.pattern_clip(&p, 0, "Preview")?;
                let len = self.alone(&mut s, clip)?;
                Ok(Self::show(s, self.at, len + TAIL / 4))
            }
            Content::Table(own) => self.swept(own),
            Content::Curve(_) | Content::Shape(_) => {
                bail!("A curve is heard once it moves something. Enter draws it")
            }
        }
    }
}
/// So much of a song, for a preview.
pub(in crate::studio) fn shown(mut s: Session, from: u64, frames: u64) -> Show {
    // Nothing outside the program plays along.
    for t in &mut s.tracks {
        t.lane.midi.output = None;
    }
    Show {
        session: s,
        from,
        frames: frames.min(MOST),
    }
}
impl Studio {
    fn stage(&self) -> Stage {
        let map = self.now.session.sections();
        Stage {
            song: self.now.session.clone(),
            track: self.now.track,
            // While the song plays, it is heard from the next beat on.
            at: match self.play.is_some() {
                true => launcher::boundary(&map, self.cursor, launcher::Quantum::Quarter),
                false => self.cursor,
            },
            fit: self.prefs.set.browser.fit,
        }
    }
    pub(in crate::studio) fn hear_item(&mut self, item: Arc<Item>) -> Result<()> {
        let whole = matches!(item.what, What::Midi | What::Project);
        ensure!(!self.browser.far || !whole, take::HERE);
        self.browser.heard = Some(item.id.clone());
        let silent = match item.what {
            What::Plugin => Some("Enter adds this plug-in"),
            _ => None,
        };
        if let Some(why) = item.trouble.as_deref().or(silent) {
            let said = said!("{name}   •   {why}", name = item.called(), why = known(why));
            self.hear_stop();
            self.status = said;
            return Ok(());
        }
        let (stage, name) = (self.stage(), item.about.name.clone());
        self.hear(name, move || stage.make(&item))
    }
    /// The track that a device is being tried on. A bus is heard with a few
    /// notes.
    pub(in crate::studio) fn hear_track(&mut self, owner: Owner) -> Result<()> {
        let (mut stage, name) = (self.stage(), self.owner_name(owner));
        let rack = match owner.host() {
            Owner::Track(i) | Owner::Clip(i, _) => {
                stage.track = i;
                self.now.session.rack(Owner::Track(i), Which::All)?
            }
            _ => self.now.session.rack(owner, Which::All)?,
        };
        let bus = matches!(owner, Owner::Bus(_));
        self.hear(name, move || {
            let own = if bus { None } else { stage.own()? };
            let (s, len) = match own {
                Some(own) => own,
                None => stage.phrase(rack, Phrase::Line)?,
            };
            Ok(Stage::show(s, stage.at, len + TAIL))
        })
    }
    /// Hear a wavetable that is in the project.
    pub(in crate::studio) fn hear_table(&mut self, name: String, own: Own) -> Result<()> {
        let stage = self.stage();
        self.hear(name, move || stage.swept(own))
    }
    pub(super) fn hear(
        &mut self,
        name: String,
        make: impl FnOnce() -> Result<Show> + Send + 'static,
    ) -> Result<()> {
        self.hear_from(name, true, make)
    }
    /// The same without waiting for a beat of the song.
    pub(in crate::studio) fn hear_now(
        &mut self,
        name: String,
        make: impl FnOnce() -> Result<Show> + Send + 'static,
    ) -> Result<()> {
        self.hear_from(name, false, make)
    }
    fn hear_from(
        &mut self,
        name: String,
        beat: bool,
        make: impl FnOnce() -> Result<Show> + Send + 'static,
    ) -> Result<()> {
        self.hear_stop();
        // What hardware gives back is being kept, and it may hear all of this.
        ensure!(!self.passing(), "Wait for the real-time pass to end");
        let level = f32::from(self.prefs.set.browser.level) / 100.;
        let h = &mut self.browser.hear;
        h.name = name;
        h.since = None;
        if let Some(p) = &mut self.play {
            h.in_song = true;
            let clock = beat.then(|| p.clock());
            p.preview.level(level);
            p.preview.hear(make, clock);
            h.phase = Phase::Preparing;
            return Ok(());
        }
        h.in_song = false;
        #[cfg(test)]
        {
            h.made = Some(make());
            Ok(())
        }
        #[cfg(not(test))]
        {
            let old = self.browser.hear.booth.as_ref();
            if old.is_none_or(Booth::lost) {
                let booth = Booth::through(&self.rig());
                self.browser.hear.booth = Some(booth.context("Check the audio output")?);
            }
            let h = &mut self.browser.hear;
            let booth = h.booth.as_mut().context("Check the audio output")?;
            booth.level(level);
            booth.hear(make, None);
            h.phase = Phase::Preparing;
            Ok(())
        }
    }
    fn booth(&mut self) -> Option<&mut Booth> {
        match self.browser.hear.in_song {
            true => self.play.as_mut().map(|p| &mut p.preview),
            false => self.browser.hear.booth.as_mut(),
        }
    }
    pub(in crate::studio) fn hear_stop(&mut self) {
        self.browser.hear.parade = None;
        if let Some(b) = self.booth() {
            b.stop();
        }
        self.browser.hear.phase = Phase::Idle;
    }
    /// Leave the device to something else.
    pub(in crate::studio) fn hear_leave(&mut self) {
        self.hear_stop();
        self.browser.hear.booth = None;
    }
    pub(in crate::studio) fn hear_level(&mut self) {
        let level = f32::from(self.prefs.set.browser.level) / 100.;
        if let Some(b) = self.booth() {
            b.level(level);
        }
    }
    pub(in crate::studio) fn hear_toggle(&mut self) -> Result<()> {
        if self.browser.hear.active() {
            self.hear_stop();
            self.status = say("Preview stopped").into();
            return Ok(());
        }
        if let (true, Some(goal)) = (self.trial_on(), &self.browser.goal) {
            return self.hear_track(goal.site.owner);
        }
        let item = self
            .browser
            .item()
            .context("Choose a result first")?
            .clone();
        self.hear_item(item)
    }
    /// What sounds now, and for how many seconds.
    pub fn hearing(&self) -> Option<(&str, f64)> {
        let h = &self.browser.hear;
        let booth = match h.in_song {
            true => self.play.as_ref().map(|p| &p.preview),
            false => h.booth.as_ref(),
        };
        let heard = booth.map_or(0., Booth::heard);
        h.active().then_some((h.name.as_str(), heard))
    }
    pub(in crate::studio) fn hear_tick(&mut self) {
        let phase = self.booth().map_or(Phase::Idle, |b| b.phase());
        let h = &mut self.browser.hear;
        if let (Phase::Failed(why), false) = (&phase, h.phase == phase) {
            self.status = said!("{name}   •   {why}", name = h.name, why);
        }
        h.phase = phase;
        if h.active() || h.booth.is_none() {
            h.since = None;
        } else if h.since.get_or_insert_with(Instant::now).elapsed() > IDLE {
            h.booth = None;
        }
    }
}
