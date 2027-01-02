// SPDX-License-Identifier: GPL-3.0-or-later
//! Edits of sound on clips of notes. What they need is bounced for them, as a
//! part of their own step: one undo brings back the notes, and an edit that
//! comes to nothing leaves nothing of it.
use super::*;
use session::notefx::Unplayed;

/// What becomes of the bounce when the edit is done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum After {
    /// The clip is audio from here on, and the edit is in it.
    Stays,
    /// The edit made something new of the sound. The track keeps its notes.
    Gone,
    /// It was all there was to do.
    Alone,
}
/// An edit that goes on with a clip that was just bounced for it.
pub(super) struct First {
    /// The state of the project that has the bounce and nothing else yet.
    id: u64,
    after: After,
    track: usize,
    /// What could be done again before, in case nothing comes of it.
    redo: history::History,
    /// The step that is being committed is the one that waited.
    open: bool,
}
/// A status with one more remark, ahead of how to take the edit back.
pub(super) fn told(status: &str, what: &'static str) -> String {
    let undo = say("   •   Ctrl+Z to undo");
    match status.strip_suffix(undo) {
        Some(done) => told!("{done}   •   {what}", done = own(done), what) + undo,
        None => told!("{status}   •   {what}", status = own(status), what),
    }
}

impl Studio {
    /// The clips of notes that an edit of the selected clip, or of the marked
    /// ones around it, would take the sound of.
    fn first_clips(&self, i: usize) -> Vec<(usize, usize)> {
        let t = &self.now.session.tracks[i];
        let extent = self.wave.extent.filter(|e| e.0 == i);
        let clips = t.lane.clips.iter().enumerate();
        let meant = |(j, c): &(usize, &Clip)| match extent {
            Some((_, from, to)) => c.start < to && c.end() > from,
            None => *j == self.now.clip,
        };
        let meant = clips.filter(meant).filter(|c| t.keys(c.1) && c.1.heard());
        meant.map(|c| (i, c.0)).collect()
    }
    /// Some edits need the sound of notes that only play live. Bounces the clip
    /// and goes on with the edit after that. True if it did. What the last note
    /// rings on behind the clip is a `tail`. Edits of time go without one, as the
    /// clip has to stay as long as it is.
    pub(in crate::studio) fn print_first(
        &mut self,
        after: After,
        tail: Tail,
        again: impl FnOnce(&mut Studio) -> Result<()> + 'static,
    ) -> Result<bool> {
        let i = self.now.track;
        let Err(why) = self.now.session.flat(i) else {
            return Ok(false);
        };
        if self.now.session.tracks[i].sound_at(self.now.clip) && self.first_clips(i).is_empty() {
            // It is audio already, whatever plays the notes beside it.
            return Ok(false);
        }
        if !why.is::<Unplayed>() || self.bounce_refusal().is_some() {
            return Err(why);
        }
        self.print_for(after, tail, again).map(|()| true)
    }
    /// The same for an edit that has nothing to work on as long as the selected
    /// clip has notes.
    pub(in crate::studio) fn print_for(
        &mut self,
        after: After,
        tail: Tail,
        again: impl FnOnce(&mut Studio) -> Result<()> + 'static,
    ) -> Result<()> {
        self.bounce_ready()?;
        let i = self.now.track;
        let order = self.first_order(i, tail)?;
        let name = self.now.session.tracks[i].lane.name.clone();
        let then = Then::Again(Box::new(again), after);
        self.bounce_start(order, Way::Inside, Source::Mute, name, then)
    }
    /// The selected clip of the arrangement has notes.
    pub(in crate::studio) fn notes_here(&self) -> bool {
        let t = self.now.session.tracks.get(self.now.track);
        t.is_some_and(|t| t.lane.clips.get(self.now.clip).is_some_and(|c| t.keys(c)))
    }
    /// Why they cannot be bounced for an edit of their sound, for the palette.
    pub(in crate::studio) fn notes_refusal(&self) -> Option<&'static str> {
        self.print_refusal().or_else(|| {
            let order = self.first_order(self.now.track, Tail::None);
            order.is_err().then_some("Nothing plays these notes that could be bounced")
        })
    }
    /// A bounce in place that takes as little as possible away from the clips.
    fn first_order(&self, i: usize, tail: Tail) -> Result<Order> {
        let mut last = None;
        let clips = self.first_clips(i);
        let gear = self.now.session.gear_among(&clips);
        for point in Point::ALL.into_iter().filter(|p| *p != Point::Raw || !gear) {
            let order = Order {
                what: What::Clips(clips.clone()),
                point,
                tail,
                returns: false,
            };
            match self.now.session.bounce_length(&order, true) {
                Ok(_) => return Ok(order),
                Err(e) => last = last.or(Some(e)),
            }
        }
        Err(last.unwrap_or_else(|| anyhow::anyhow!("Nothing plays here to bounce")))
    }

    // ------------------------------------------------------------- one step

    /// The clip is bounced, and what waited for it comes next.
    pub(super) fn first_begins(&mut self, after: After, track: usize, redo: history::History) {
        self.printer.first = (after != After::Alone).then_some(First {
            id: self.now.id,
            after,
            track,
            redo,
            open: false,
        });
    }
    pub(super) fn first_goes_on(&mut self, again: Again) -> Result<()> {
        self.first_open(true);
        let done = again(self);
        self.first_open(false);
        match done {
            Ok(()) => self.first_tick(),
            Err(e) => {
                self.first_back()?;
                Err(e)
            }
        }
    }
    /// What is committed until this is called again is the edit that waited.
    pub(in crate::studio) fn first_open(&mut self, open: bool) {
        if let Some(f) = &mut self.printer.first {
            f.open = open;
        }
    }
    /// The state that an edit is undone to: the one ahead of a bounce that was
    /// made for it.
    pub(in crate::studio) fn first_base(&mut self, base: Revision) -> Revision {
        let mine = |f: &mut First| f.open && f.id == base.id;
        let Some(f) = self.printer.first.take_if(mine) else {
            return base;
        };
        let Some(old) = self.undo.pop() else {
            return base;
        };
        if f.after == After::Gone {
            let bounced = &base.session.tracks[f.track];
            let all = self.now.session.tracks.iter();
            let here = all.enumerate().filter(|(_, t)| t.same_audio(bounced));
            let same = |t: &Track| t.lane.clips == bounced.lane.clips;
            if let Some((i, _)) = here.into_iter().find(|x| same(x.1)) {
                let now = &mut self.now.session.tracks[i];
                let mute = now.lane.mute;
                *now = old.session.tracks[f.track].clone();
                now.lane.mute = mute;
            }
        }
        self.printer.said = true;
        old
    }
    /// Say that the edit came with a bounce, once it has said what it did.
    pub(in crate::studio) fn first_say(&mut self) {
        if std::mem::take(&mut self.printer.said) {
            self.status = told(&self.status, "The notes were bounced for it").into();
        }
    }
    /// An edit that came to nothing takes its bounce along.
    pub(super) fn first_tick(&mut self) -> Result<()> {
        self.first_say();
        match &self.printer.first {
            Some(f) if f.id != self.now.id => {
                // Something else was done meanwhile, and the bounce is a step
                // of its own.
                self.printer.first = None;
                Ok(())
            }
            Some(_) if !self.wave.working() && self.bounce.is_none() => self.first_back(),
            _ => Ok(()),
        }
    }
    fn first_back(&mut self) -> Result<()> {
        let now = self.now.id;
        let Some(f) = self.printer.first.take_if(|f| f.id == now) else {
            return Ok(());
        };
        let Some(old) = self.undo.pop() else {
            return Ok(());
        };
        let bounced = std::mem::replace(&mut self.now, old);
        self.redo = f.redo;
        self.arrange_follow(&bounced.session);
        let status = self.status.clone();
        self.settle_history()?;
        self.status = status;
        Ok(())
    }

    // ---------------------------------------------------- one of both kinds

    /// Join clips of both kinds on a track into one of audio, with the notes
    /// bounced for it. False if none of these tracks has both among them.
    pub(in crate::studio) fn join_blends(&mut self, clips: &[(usize, usize)]) -> Result<bool> {
        let s = &self.now.session;
        let own = clips.chunk_by(|a, b| a.0 == b.0);
        let own = own.map(|c| (c[0].0, c.iter().map(|c| c.1).collect::<Vec<_>>()));
        let (both, rest): (Vec<_>, Vec<_>) = own.partition(|(i, all)| s.blends(*i, all));
        if both.is_empty() {
            return Ok(false);
        }
        for (i, all) in &rest {
            let t = &s.tracks[*i];
            if all.iter().any(|j| t.keys(&t.lane.clips[*j])) {
                s.joinable(*i)?;
            }
        }
        let places = both.iter().flat_map(|(i, all)| all.iter().map(|j| (*i, *j)));
        let heard = |c: &(usize, usize)| s.tracks[c.0].lane.clips[c.1].heard();
        let places: Vec<(usize, usize)> = places.filter(heard).collect();
        let order = s.sound_order(&places)?;
        let name = match &both[..] {
            [(i, _)] => s.tracks[*i].lane.name.clone(),
            all => told!("{all} tracks", all = all.len()),
        };
        let names = s.bounce_needs(&order, true)?;
        let again = clips.to_vec();
        let again = move |a: &mut Studio| a.join_blends(&again).map(drop);
        let Some((order, print)) = self.sound_heard(names, order, name, again)? else {
            return Ok(true);
        };
        let session = self.now.session.phrased()?;
        let dir = self.place("Takes")?;
        let progress = Arc::new(stretch::Progress::default());
        let gauge = Gauge::Edit(progress.clone());
        let work = move || {
            let sound = || session.sounded(&order, &places, &dir, &progress);
            let by = audio::io::bay::printed(print, sound)?;
            let blend = |(i, _): &(usize, _)| session.join_sounded(*i, &by, &progress);
            let plain = rest.iter().filter(|r| r.1.len() > 1);
            let plain = plain.map(|(i, all)| session.join(*i, &Pieces::Clips(all.clone()), &progress));
            let all = both.iter().map(blend).chain(plain);
            Ok(Made::Joined(all.collect::<Result<_>>()?))
        };
        self.bounce_spawn(work, gauge, say("Consolidating").into(), Then::Done)?;
        Ok(true)
    }
    /// What hardware has played for an edit that prints by itself. None if the
    /// user is asked about that first, and then the edit begins again.
    pub(in crate::studio) fn sound_heard(
        &mut self,
        names: Vec<String>,
        order: Order,
        name: String,
        again: impl FnOnce(&mut Studio) -> Result<()> + 'static,
    ) -> Result<Option<(Order, Print)>> {
        let held = Held {
            order,
            way: Way::Sound,
            source: Source::Mute,
            name,
            then: Then::Again(Box::new(again), After::Alone),
        };
        let heard = self.bounce_heard_of(names, held)?;
        Ok(heard.map(|(held, print)| (held.order, print)))
    }
}
