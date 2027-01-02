// SPDX-License-Identifier: GPL-3.0-or-later
//! What tracks record from, and who is heard on the way in.
use super::*;
use crate::audio::io::Jack;
use session::takes::Wanted;

fn kinds_word(takes: Wanted, usual: Holds) -> &'static str {
    match (takes, usual) {
        (Wanted::Usual, Holds::Notes) => "Notes, as it plays",
        (Wanted::Usual, Holds::Audio) => "Audio, as it plays",
        (Wanted::Notes, _) => "Notes",
        (Wanted::Audio, _) => "Audio",
        (Wanted::Both, _) => "Notes and audio",
    }
}
/// Track `k` in the list of what track `i` can record.
fn sender_row(s: &Session, k: usize, i: usize) -> choices::Row {
    let row = choices::Row::new(&s.tracks[k].lane.name);
    let why = (k == i).then_some("A track cannot record itself");
    row.within("Tracks").id(k as u64).refused(why)
}

impl Studio {
    pub(in crate::studio) fn input_name(&self, input: Input) -> String {
        let s = &self.now.session;
        match input {
            Input::Mono(n) => self.jack_name(true, Jack::Mono(n)),
            Input::Pair(n) => self.jack_name(true, Jack::Pair(n)),
            Input::Master => "Master".into(),
            Input::None => "None".into(),
            Input::Track(id) => {
                let t = s.tracks.iter().find(|t| t.lane.routing.id == id);
                t.map_or("Missing track".into(), |t| t.lane.name.clone())
            }
            Input::Bus(id) => {
                let b = s.routing.bus(id);
                b.map_or("Missing bus".into(), |b| b.name.clone())
            }
        }
    }
    /// What a track records, in words.
    pub(in crate::studio) fn source_name(&self, i: usize) -> String {
        let Some(t) = self.now.session.tracks.get(i) else {
            return String::new();
        };
        if t.lane.records(Holds::Audio) {
            let input = self.input_name(t.lane.record.input);
            return match t.lane.records(Holds::Notes) {
                true => format!("{} + {input}", self.notes_name(i)),
                false => input,
            };
        }
        self.notes_name(i)
    }
    /// Where the notes come from that a track records, in words.
    fn notes_name(&self, i: usize) -> String {
        let Some(t) = self.now.session.tracks.get(i) else {
            return String::new();
        };
        if let Some(k) = self.notes_from(i) {
            let name = &self.now.session.tracks[k].lane.name;
            return format!("Plug-ins of {name}");
        }
        let from = &t.lane.midi.input;
        if from.off {
            return "No notes".into();
        }
        let port = match &from.port {
            None => "All ports".into(),
            Some(id) => self.port_name(id),
        };
        match from.channel {
            None => port,
            Some(c) => format!("{port}, ch {}", c + 1),
        }
    }
    /// How many inputs there are to choose from.
    pub(in crate::studio) fn input_count(&mut self) -> usize {
        #[cfg(test)]
        if let Some(room) = &self.tape.room {
            return room.1;
        }
        self.ask_channels(true).unwrap_or(2).max(1)
    }
    /// Choose the next thing for a track to record from: inputs one by one, in
    /// pairs, then the master, buses, other tracks and nothing. Tracks that only
    /// record notes go through ports.
    pub(in crate::studio) fn source_step(&mut self, i: usize, d: i32) -> Result<()> {
        ensure!(!self.capturing(), commands::TAKING);
        let count = self.input_count();
        let t = self.now.session.tracks.get(i).context("Choose a track")?;
        if !t.lane.records(Holds::Audio) {
            return match choices::listing() {
                true => self.source_listed(i),
                false => self.source_notes(i, d),
            };
        }
        let now = t.lane.record.input;
        // Tracks are named by an identity that some do not have yet.
        enum Choice {
            Input(Input),
            Track(usize),
        }
        let s = &self.now.session;
        let mut all: Vec<Choice> = vec![];
        let mut inputs = self.input_choice(count);
        // One that is hidden stays where it is chosen already.
        let outside = matches!(now, Input::Mono(_) | Input::Pair(_));
        if outside && !inputs.contains(&now) && self.input_there(now) {
            inputs.push(now);
        }
        all.extend(inputs.into_iter().map(Choice::Input));
        all.push(Choice::Input(Input::Master));
        let buses = s.routing.buses.iter().map(|b| Input::Bus(b.id));
        all.extend(buses.map(Choice::Input));
        all.extend((0..s.tracks.len()).map(Choice::Track));
        all.push(Choice::Input(Input::None));
        let at = all.iter().position(|c| match (c, now) {
            (Choice::Input(x), _) => *x == now,
            (Choice::Track(k), Input::Track(id)) => s.tracks[*k].lane.routing.id == id,
            _ => false,
        });
        let own = |k: usize| matches!(all[k], Choice::Track(k) if k == i);
        let row = |k: usize| match &all[k] {
            Choice::Track(k) => sender_row(s, *k, i),
            Choice::Input(x) => {
                let row = choices::Row::new(self.input_name(*x));
                match x {
                    Input::Mono(_) | Input::Pair(_) => row.within("Inputs of the audio device"),
                    Input::Bus(id) => row.within("Buses").id(*id),
                    _ => row.within("The song"),
                }
            }
        };
        let step = || match at {
            Some(at) => choices::pass(at, d, all.len(), |k| !own(k)).context("No inputs"),
            None => Ok(0),
        };
        let next = choices::choose(at, all.len(), row, step)?;
        let next = all.into_iter().nth(next).context("No inputs")?;
        self.arrange_mark("Input of the track", |s| {
            let input = match next {
                Choice::Input(x) => x,
                Choice::Track(k) => Input::Track(s.track_id(k)?),
            };
            s.tracks[i].lane.record.input = input;
            Ok(())
        })?;
        self.status = format!(
            "{} records {}",
            self.now.session.tracks[i].lane.name,
            self.source_name(i)
        );
        Ok(())
    }
    /// The track whose plug-ins' notes a track records, in place of a port's. One
    /// that records audio as well has its input for that.
    pub(in crate::studio) fn notes_from(&self, i: usize) -> Option<usize> {
        let all = &self.now.session.tracks;
        let t = all.get(i).filter(|t| !t.lane.records(Holds::Audio))?;
        let Input::Track(id) = t.lane.record.input else {
            return None;
        };
        all.iter().position(|t| id != 0 && t.lane.routing.id == id)
    }
    /// What the plug-ins of track `from` have sent, as track `i` hears it, with
    /// performance frames.
    pub(in crate::studio) fn sent_notes(
        &self,
        i: usize,
        from: usize,
        sent: &[audio::Sent],
    ) -> Vec<(f64, LiveMidi)> {
        let input = &self.now.session.tracks[i].lane.midi.input;
        let mut out: Vec<(f64, LiveMidi)> = vec![];
        for s in sent.iter().filter(|s| s.track == from) {
            session::midi_messages(s.data, |m| {
                if input.channel.is_none_or(|c| c == m.channel() % 16) && input.takes(m) {
                    out.push((s.frame as f64, m));
                }
            });
        }
        out.sort_by(|a, b| a.0.total_cmp(&b.0));
        out
    }
    /// Other tracks whose plug-ins send notes.
    fn note_senders(&self, i: usize) -> Vec<usize> {
        let sends = |t: &session::Track| {
            let all = t.lane.hosted();
            all.iter().any(|x| x.1 && x.2.has().sends)
        };
        let all = self.now.session.tracks.iter().enumerate();
        let all = all.filter(|(k, t)| *k != i && sends(t));
        all.map(|x| x.0).collect()
    }
    /// Ports and such tracks in one list.
    fn source_listed(&mut self, i: usize) -> Result<()> {
        let senders = self.note_senders(i);
        let input = self.now.session.tracks[i].lane.midi.input.clone();
        let (ports, now) = self.note_ports(&input);
        let now = match self.notes_from(i) {
            None => now,
            Some(k) => senders.iter().position(|s| *s == k).map(|at| ports.len() + at),
        };
        let row = |at: usize| match at.checked_sub(ports.len()) {
            None => ports[at].1.clone(),
            Some(at) => {
                let name = &self.now.session.tracks[senders[at]].lane.name;
                let row = choices::Row::new(name).within("Plug-ins that send notes");
                row.id(senders[at] as u64)
            }
        };
        let step = || Ok(now.unwrap_or(0));
        let at = choices::choose(now, ports.len() + senders.len(), row, step)?;
        let from = at.checked_sub(ports.len()).map(|at| senders[at]);
        let was = self.notes_from(i).is_some();
        self.as_one(|a| {
            if let Some((port, _)) = ports.get(at) {
                a.note_port_put(i, port.clone())?;
            }
            if from.is_none() && !was {
                return Ok(());
            }
            a.arrange_mark("Input of the track", |s| {
                let input = match from {
                    Some(k) => Input::Track(s.track_id(k)?),
                    None => Input::default(),
                };
                s.tracks[i].lane.record.input = input;
                Ok(())
            })
        })?;
        self.status = format!(
            "{} records {}",
            self.now.session.tracks[i].lane.name,
            self.source_name(i)
        );
        Ok(())
    }
    fn source_notes(&mut self, i: usize, d: i32) -> Result<()> {
        // Behind the ports come the tracks whose plug-ins send notes.
        let senders = self.note_senders(i);
        let place = senders.iter().position(|k| Some(*k) == self.notes_from(i));
        let input = &self.now.session.tracks[i].lane.midi.input;
        let first = input.port.is_none() && !input.off;
        let (mut next, mut done) = (place.map(|p| p as i32 + d), Ok(()));
        if place.is_none() && !(d < 0 && first) {
            // The page of the track's MIDI has the same choices.
            let was = std::mem::replace(&mut self.now.track, i);
            done = self.track_tool(1, d);
            self.now.track = was;
            let input = &self.now.session.tracks[i].lane.midi.input;
            if d > 0 && input.port.is_none() && !input.off {
                next = Some(0);
            }
        } else if place.is_none() {
            next = Some(senders.len() as i32 - 1);
        }
        done?;
        if let Some(next) = next.filter(|_| !senders.is_empty()) {
            let to = usize::try_from(next)
                .ok()
                .and_then(|n| senders.get(n))
                .copied();
            self.arrange_mark("Input of the track", |s| {
                let input = match to {
                    Some(k) => Input::Track(s.track_id(k)?),
                    None => Input::default(),
                };
                s.tracks[i].lane.record.input = input;
                Ok(())
            })?;
        }
        self.status = format!(
            "{} records {}",
            self.now.session.tracks[i].lane.name,
            self.source_name(i)
        );
        Ok(())
    }
    /// Choose which kinds of clips a recording makes on a track.
    pub(in crate::studio) fn kinds_step(&mut self, i: usize, d: i32) -> Result<()> {
        ensure!(!self.capturing(), commands::TAKING);
        let all = Wanted::ALL;
        let t = self.now.session.tracks.get(i).context("Choose a track")?;
        let usual = t.lane.usual();
        let next = choices::turn(&all, &t.lane.record.takes, d, |w| kinds_word(*w, usual))?;
        self.arrange_mark("What the track records", |s| {
            s.tracks[i].lane.record.takes = next;
            Ok(())
        })?;
        let t = &self.now.session.tracks[i];
        let what = match Holds::ALL.map(|k| t.lane.records(k)) {
            [true, true] => "notes and audio at once, into a clip each",
            [true, _] => "notes",
            _ => "audio",
        };
        let alone = t.lane.records(Holds::Notes) && (!t.takes_notes() || t.lane.mute_keys());
        self.status = format!("{} records {what}", t.lane.name)
            + if alone { "   •   No instrument plays them yet" } else { "" };
        Ok(())
    }
    /// The same in words.
    pub(in crate::studio) fn kinds_name(&self, i: usize) -> &'static str {
        let Some(t) = self.now.session.tracks.get(i) else {
            return "";
        };
        kinds_word(t.lane.record.takes, t.lane.usual())
    }
    pub(in crate::studio) fn channel_step(&mut self, i: usize, d: i32) -> Result<()> {
        ensure!(!self.capturing(), commands::TAKING);
        let was = std::mem::replace(&mut self.now.track, i);
        let done = self.track_tool(2, d);
        self.now.track = was;
        done
    }
    pub(in crate::studio) fn monitor_step(&mut self, i: usize, d: i32) -> Result<()> {
        let all = Monitor::ALL;
        let t = self.now.session.tracks.get(i).context("Choose a track")?;
        let [notes, audio] = Holds::ALL.map(|k| t.lane.records(k));
        let next = choices::turn(&all, &t.lane.record.monitor, d, |m| m.name())?;
        self.arrange_mark("Monitoring of the track", |s| {
            s.tracks[i].lane.record.monitor = next;
            Ok(())
        })?;
        self.status = match (next, self.panel.listen) {
            (Monitor::Off, _) if notes => "What is played for this track is recorded, but not heard".into(),
            (Monitor::On, _) if notes && !audio => "Always heard while keys are played   •   Needs MIDI cue on F4 or the piano".into(),
            (Monitor::Auto, _) if notes && !audio => "Heard while it is armed, or selected with nothing armed".into(),
            (Monitor::Off, _) => "This input is not heard".into(),
            (_, false) => "Turn on Monitor on the Takes page to hear inputs. Use headphones".into(),
            (m, _) => format!("Monitor {}   •   Use headphones", m.name()),
        };
        Ok(())
    }
    pub(in crate::studio) fn listen_toggle(&mut self) {
        self.panel.listen = !self.panel.listen;
        self.tape.refused = None;
        self.status = match self.panel.listen {
            true => "Armed inputs are heard   •   Use headphones to prevent feedback",
            false => "Inputs are not heard",
        }
        .into();
    }

    // ---------------------------------------------------------------- input

    /// Channels that the meter is for: those that are recorded, else those of
    /// the armed tracks, else of the selected one. All if none of these takes
    /// audio from a device.
    pub(super) fn metered(&self, channels: usize) -> Vec<usize> {
        let tracks = &self.now.session.tracks;
        let of = |i: usize| {
            let t = tracks.get(i).filter(|t| t.lane.records(Holds::Audio));
            t.map(|t| t.lane.record.input)
        };
        let picks = |all: &mut dyn Iterator<Item = Input>| {
            let mut all: Vec<_> = all.flat_map(|i| input_picks(i, channels)).collect();
            all.sort_unstable();
            all.dedup();
            all
        };
        let pass = self.tape.pass.iter().flat_map(|p| &p.targets);
        let mut found = picks(&mut pass.filter_map(|t| t.input));
        if found.is_empty() {
            let armed = (0..tracks.len()).filter(|i| self.live.armed(*i));
            found = picks(&mut armed.filter_map(of));
        }
        if found.is_empty() {
            found = picks(&mut of(self.now.track).into_iter());
        }
        match found.is_empty() {
            true => (0..channels).collect(),
            false => found,
        }
    }

    /// An open input with at least so many channels.
    pub(in crate::studio) fn line_ready(&mut self, channels: usize) -> Result<()> {
        let same = self.tape.wired.as_ref() == Some(&self.panel.io);
        // One microphone stands in for a pair.
        let enough = |l: &Line| l.channels >= channels || (l.channels, channels) == (1, 2);
        let fits = |l: &Line| same && !l.failed() && enough(l);
        if self.tape.line.as_ref().is_some_and(fits) {
            return Ok(());
        }
        ensure!(
            self.tape.pass.is_none(),
            "The input is in use. Stop recording first"
        );
        (self.tape.thru, self.tape.line) = (None, None);
        #[cfg(test)]
        if let Some((rate, count, mouths)) = &mut self.tape.room {
            ensure!(channels <= *count, "Input {channels} is not there");
            let (line, mouth) = Line::simulated(*rate, *count);
            mouths.push(mouth);
            self.tape.line = Some(line);
            self.tape.wired = Some(self.panel.io.clone());
            return Ok(());
        }
        // The very first pair may turn out to be one channel.
        let least = if channels == 2 { 1 } else { channels };
        let rig = self.rig();
        let line = Line::through(&rig, channels).or_else(|e| match least {
            1 => Line::through(&rig, 1).map_err(|_| e),
            _ => Err(e),
        });
        self.tape.line = Some(line.context("Check the audio input")?);
        self.tape.wired = Some(self.panel.io.clone());
        Ok(())
    }
    /// Tracks whose input should be heard, now or later.
    fn listened(&self) -> Vec<usize> {
        if !self.panel.listen {
            return vec![];
        }
        let all = self.now.session.tracks.iter().enumerate();
        all.filter(|(i, t)| {
            let r = t.lane.record;
            let on = match r.monitor {
                Monitor::On => true,
                Monitor::Auto => self.live.armed(*i),
                Monitor::Off => false,
            };
            on && !r.input.inside() && t.lane.records(Holds::Audio) && self.input_there(r.input)
        })
        .map(|t| t.0)
        .collect()
    }
    /// Keep the monitor as the tracks want it, and let it be heard when it is
    /// time for it.
    pub(super) fn monitor_tick(&mut self) {
        let want = self.listened();
        let have = self.tape.thru.as_ref().map(|t| {
            let picks = |v: &Heard| (v.track, v.picks.clone());
            t.voices().iter().map(picks).collect::<Vec<_>>()
        });
        let channels = self.tape.line.as_ref().map_or(2, |l| l.channels);
        let picks = |i: &usize| {
            let input = self.now.session.tracks[*i].lane.record.input;
            (*i, input_picks(input, channels))
        };
        let wished: Vec<_> = want.iter().map(picks).collect();
        if want.is_empty() {
            self.tape.thru = None;
            self.tape.refused = None;
            if self.tape.pass.is_none() && self.live.take.is_none() && !self.wires_listen() {
                self.tape.line = None;
            }
            return;
        }
        let failed = self.tape.thru.as_ref().is_some_and(Thru::failed);
        if failed {
            self.tape.thru = None;
            self.tape.refused = Some(want.clone());
            self.status = "The monitor lost its output. Recording is not touched by that".into();
        }
        if have.as_ref() != Some(&wished) && self.tape.refused.as_ref() != Some(&want) {
            if let Err(e) = self.monitor_open(&want) {
                self.status = format!("Inputs are not heard: {e:#}");
                self.tape.refused = Some(want.clone());
            }
        }
        let now = (self.key, self.now.id);
        let s = &self.now.session;
        if let Some(thru) = &mut self.tape.thru {
            if self.tape.seen != Some(now) && self.drag.is_none() {
                self.tape.seen = Some(now);
                if let Err(e) = thru.follow(s) {
                    self.status = format!("The monitor plays as before: {e:#}");
                }
            }
        }
        if let Some(thru) = &mut self.tape.thru {
            thru.pace(self.now.session.bpm_at(self.cursor));
        }
        let open: Vec<bool> = want.iter().map(|i| self.lets_through(*i)).collect();
        if let Some(thru) = &self.tape.thru {
            for (k, on) in open.into_iter().enumerate() {
                thru.gate(k, on);
            }
        }
    }
    fn monitor_open(&mut self, want: &[usize]) -> Result<()> {
        let s = &self.now.session;
        let most = want.iter().map(|i| s.tracks[*i].lane.record.input);
        self.line_ready(most.map(Input::channels).max().unwrap_or(1))?;
        let rig = self.rig();
        let line = self.tape.line.as_mut().context("No input")?;
        let voice = |i: &usize| Heard {
            track: *i,
            picks: input_picks(self.now.session.tracks[*i].lane.record.input, line.channels),
        };
        let voices: Vec<Heard> = want.iter().map(voice).collect();
        #[cfg(test)]
        if self.tape.room.is_some() {
            let thru = Thru::silent(line, &self.now.session, voices)?;
            self.tape.thru = Some(thru);
            return Ok(());
        }
        self.tape.thru = None;
        let thru = Thru::through(&rig, line, &self.now.session, voices)?;
        self.tape.thru = Some(thru);
        self.tape.seen = None;
        Ok(())
    }
    /// Whether the input of a track is heard at this moment.
    fn lets_through(&self, i: usize) -> bool {
        let t = &self.now.session.tracks[i];
        if t.lane.record.monitor == Monitor::On {
            return true;
        }
        let Some(p) = &self.play else { return true };
        let taken = |x: &Target| x.track == Some(i);
        if let Some(pass) = self
            .tape
            .pass
            .as_ref()
            .filter(|p| p.targets.iter().any(taken))
        {
            if p.counting() > 0 {
                return true;
            }
            let at = p.position();
            let on = p.performed() >= pass.begin;
            if on && pass.punch.is_none_or(|(a, b)| a <= at && at < b) {
                return true;
            }
        }
        if self.taking(i) {
            return true;
        }
        // Not over what the track plays itself.
        let at = p.position();
        let busy = |c: &Clip| c.heard() && c.start <= at && at < c.end();
        !self.live.owns(i) && !t.lane.clips.iter().any(busy)
    }
    /// Frames that have come in and are not on the disk yet.
    #[cfg(test)]
    pub(in crate::studio) fn tape_waits(&self) -> u64 {
        let own = self.tape.pass.iter().flat_map(|p| &p.reels);
        let slots = self.live.take.iter().flat_map(|t| t.reels());
        let waits = |r: &Reel| r.received().saturating_sub(r.written());
        own.chain(slots).map(waits).max().unwrap_or(0)
    }
    /// What a running recording is for.
    #[cfg(test)]
    pub(in crate::studio) fn recorded_into(&self) -> Vec<(Option<usize>, String, Option<Input>)> {
        let all = self.tape.pass.iter().flat_map(|p| &p.targets);
        all.map(|t| (t.track, t.name.clone(), t.input)).collect()
    }
    #[cfg(test)]
    pub(in crate::studio) fn monitored(&self) -> Vec<(usize, bool)> {
        let thru = self.tape.thru.iter();
        thru.flat_map(|t| {
            let all = t.voices().iter().enumerate();
            all.map(|(k, v)| (v.track, t.heard(k))).collect::<Vec<_>>()
        })
        .collect()
    }
}
