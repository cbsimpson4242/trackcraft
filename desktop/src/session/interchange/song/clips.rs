// SPDX-License-Identifier: GPL-3.0-or-later
//! Clips of notes from a file as clips with notes of their own.
//!
//! What clips of other programs hold becomes a phrase for each content. Files
//! of TrackCraft also say where the phrases were, and which clips are linked. A
//! clip that is still the one that was written becomes that very clip again.
//! One that has been changed since keeps what the file says, and is linked only
//! while its notes are those of the others.
use super::*;

/// Notes that clips of the file share, and the bars they get.
struct Home {
    /// The phrase of the project that was written, if these are its notes.
    known: Option<u32>,
    notes: Vec<Note>,
    phrase: Phrase,
}
/// A clip as it was when the file was written.
struct Was {
    whole: Clip,
    /// The part that is heard, on the tape and by itself.
    heard: Clip,
    apart: Clip,
}

impl Builder<'_> {
    /// Whether a strip gets clips with notes of their own. Older projects keep
    /// theirs, as long as the file has nothing else.
    pub(super) fn phrased(strip: &Strip) -> bool {
        let loops = |p: &Piece| p.cycle.is_some() && matches!(p.body, Body::Notes(_));
        strip.extra.as_ref().is_none_or(|x| x.tape.is_some()) || strip.clips.iter().any(loops)
    }
    /// A track of notes. Returns the clips for which it has no room.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn clips_of_notes(
        &mut self,
        s: &mut Session,
        strip: &Strip,
        name: &str,
        player: &Player,
        jobs: Vec<Job>,
        bank: &bank::Bank,
        source: &[f32],
        clock: &Clock,
    ) -> Result<Vec<Job>> {
        let (bpm, swing) = (player.seq.bpm, player.swing);
        let extra = strip.extra.as_ref();
        let tape = extra.and_then(|x| x.tape.as_deref());
        let tape = tape.filter(|t| {
            let all = Sequence {
                bars: t.bars,
                phrases: t.phrases.clone(),
                ..player.seq.clone()
            };
            all.valid()
        });
        // The tape as it was, without its notes.
        let old = tape.map(|t| Sequence {
            bars: t.bars,
            phrases: t.phrases.clone(),
            notes: vec![],
            ..player.seq.clone()
        });
        let ring = Session::default().ring_bars(player)?;
        let most = MAX_MEDIA as f64 / Sequence::new(bpm, 1).frames() as f64;
        let most = (most as u32).saturating_sub(1).clamp(1, MAX_TAPE);
        let (mut homes, mut later): (Vec<Home>, _) = (vec![], vec![]);
        let mut placed: Vec<(Job, usize, Set, Option<Was>)> = vec![];
        let old_phrases = tape.map_or(&[][..], |t| &t.phrases);
        let mut next = old_phrases.iter().map(|p| p.id).max().unwrap_or(0);
        for mut job in jobs {
            let was = old.as_ref().and_then(|old| {
                let mut whole = job.piece.exact.as_deref()?.clone();
                if let Some(map) = &clock.1 {
                    whole.attach(map);
                }
                let end = job.piece.end.unwrap_or(whole.end());
                let heard = whole.slice(0, end.max(whole.start + 1))?;
                let (_, apart, _) = clips::apart(old, swing, &heard)?;
                Some(Was {
                    whole,
                    heard,
                    apart,
                })
            });
            if let (Some(_), Some(was)) = (job.slot, &was) {
                // Where the clip begins, ahead of where it plays from.
                let entry = clock.launched(bpm).beat(was.apart.cue().entry as f64);
                job.piece.begin = Some(job.piece.from - entry);
            }
            job.piece.cycle = job
                .piece
                .cycle
                .filter(|(a, b)| b - a > 1e-6 && (job.slot.is_some() || job.piece.from < b - 1e-9));
            let mut set = score(&job, &clock.of_notes(bpm, &job), bpm, swing);
            if set.end.div_ceil(BAR) > most || set.notes.len() > MAX_NOTES {
                set.trim();
            }
            let bars = set.end.div_ceil(BAR).max(1);
            let view = was.as_ref().and_then(|w| w.apart.notes.as_ref());
            let known = view.and_then(|v| old_phrases.iter().find(|p| p.id == v.phrase));
            let id = known.map(|p| p.id);
            let fits = |h: &Home| {
                let own = h.known.is_none() || h.known == id;
                own && h.notes == set.notes && bars <= h.phrase.bars
            };
            let mut found = homes.iter().position(fits);
            if let (None, Some(id), true) = (found, id, tape.is_some_and(|t| t.part)) {
                // Each clip came with what it plays, and not with all of them.
                found = homes.iter().position(|h| h.known == Some(id));
                found = found.filter(|&h| homes[h].takes_in(&set.notes));
            }
            let at = match found {
                Some(at) => at,
                None => {
                    if bars > most || set.notes.len() > MAX_NOTES {
                        self.report.lost(told!(
                            "Clip {name:?}, which is longer than a track of notes can be",
                            name = job.piece.name
                        ));
                        continue;
                    }
                    let taken = |id: u32| homes.iter().any(|h| h.known == Some(id));
                    let again = known.filter(|p| !taken(p.id) && bars <= p.bars);
                    let end = |p: &Phrase| p.at + p.bars + ring;
                    let behind = homes.iter().map(|h| end(&h.phrase));
                    let behind = behind.chain(old_phrases.iter().map(end)).max().unwrap_or(0);
                    let count: usize = homes.iter().map(|h| h.notes.len()).sum();
                    let full = again.is_none() && behind.saturating_add(bars) > most;
                    if full || count + set.notes.len() > MAX_TAPE_NOTES {
                        later.push(job);
                        continue;
                    }
                    let phrase = again.copied().unwrap_or_else(|| {
                        next += 1;
                        Phrase {
                            id: next,
                            at: behind,
                            bars,
                            base: 0,
                        }
                    });
                    homes.push(Home {
                        known: again.map(|p| p.id),
                        notes: set.notes.clone(),
                        phrase,
                    });
                    homes.len() - 1
                }
            };
            placed.push((job, at, set, was));
        }

        let mut seq = Sequence {
            notes: vec![],
            ..player.seq.clone()
        };
        for h in &homes {
            let start = h.phrase.start();
            let moved = |n: &Note| Note {
                tick: n.tick + start,
                ..*n
            };
            seq.notes.extend(h.notes.iter().map(moved));
        }
        seq.phrases = homes.iter().map(|h| h.phrase).collect();
        seq.phrases.sort_by_key(|p| p.at);
        let end = seq.phrases.last().map_or(0, |p| p.at + p.bars);
        seq.bars = match tape {
            Some(t) => t.bars.max(end),
            None => end.max(1),
        };
        if let Some(x) = extra {
            let known = homes.iter().filter(|h| h.known.is_some());
            let mut spans: Vec<_> = known.map(|h| (h.phrase.start(), h.phrase.end())).collect();
            if tape.is_none() && homes.len() == 1 {
                spans.push((0, seq.ticks()));
            }
            restore(&mut seq, x, &spans);
        }
        seq.tidy();
        ensure!(
            seq.valid(),
            "its notes are outside of what TrackCraft holds"
        );
        let mut t = if seq.patch.is_some() {
            sequence::instrument_track(name.into(), seq, swing, bank.clone())?
        } else {
            sequence_track(name.into(), seq, player.voice, swing, source)?
        };
        t.lane.name = name.into();
        t.lane.clips.clear();
        let mut out: Vec<(Option<usize>, Clip, Option<Clip>)> = vec![];
        for (job, at, set, was) in placed {
            let home = &homes[at];
            let written = &clock.of_notes(bpm, &job);
            let c = self.clip_of_notes(s, strip, &job, &set, home, player, clock, written);
            let mut c = c;
            // What its curves move is only known once the devices are there.
            let goals: Vec<Param> = c.curves.iter().map(|c| c.param.clone()).collect();
            let kept = was.filter(|w| {
                let same = adopt(&mut c, &w.apart, MAX_FRAMES * 2, job.slot.is_some());
                let theirs = w.apart.notes.as_deref();
                if let (true, Some(own), Some(theirs)) = (same, &mut c.notes, theirs) {
                    let repeat = own.repeat;
                    let id = own.phrase;
                    **own = *theirs;
                    (own.repeat, own.phrase) = (repeat, id);
                    if home.known.is_none() {
                        own.link = 0;
                    }
                }
                let mut read = c.clone();
                aim(&mut read, w.apart.curves.iter().map(|c| &c.param));
                let all = w.whole.curves.len() == goals.len();
                same && all && home.known.is_some() && read == w.apart
            });
            let kept = kept.map(|mut w| {
                aim(&mut w.whole, &goals);
                aim(&mut w.heard, &goals);
                w
            });
            let c = match &kept {
                Some(w) => w.heard.clone(),
                None => {
                    let mut c = c.shifted(home.phrase.start().into(), bpm, swing);
                    let room = t.room(&c);
                    c.offset = c.offset.min(room - 1);
                    c.len = c.len.min(room - c.offset);
                    c
                }
            };
            out.push((job.slot, c, kept.map(|w| w.whole)));
        }
        // What lies under other clips comes back if those are still there.
        let same = out.iter().all(|x| x.2.is_some());
        let mut slots = vec![];
        for (slot, c, whole) in out {
            let c = whole.filter(|_| same).unwrap_or(c);
            match slot {
                Some(i) => slots.push((i, c)),
                None => t.lane.clips.push(c),
            }
        }
        self.finish(s, t, strip, slots)?;
        Ok(later)
    }

    /// A clip as the file has it, with ticks from the start of its phrase.
    #[allow(clippy::too_many_arguments)]
    fn clip_of_notes(
        &mut self,
        s: &Session,
        strip: &Strip,
        job: &Job,
        set: &Set,
        home: &Home,
        player: &Player,
        clock: &Clock,
        written: &Clock,
    ) -> Clip {
        let (p, swing, bpm) = (&job.piece, player.swing, player.seq.bpm);
        let media = |c: f64| set.pad + set.local(c, written);
        let (lo, hi) = match job.slot {
            Some(_) => job.window(),
            None => (p.from, p.from + p.len),
        };
        let len = match job.slot {
            None if clock.curve().is_none() => span(clock, p.at, p.len),
            _ => (media(hi) - media(lo)).round().max(1.) as u64,
        };
        let tick = |c: f64| {
            let frame = media(c).round().max(0.) as u64;
            player.seq.tick_at(frame, swing).round() as u32
        };
        let repeat = p.cycle.filter(|_| job.slot.is_none()).and_then(|(a, b)| {
            let (a, b) = (tick(a), tick(b).min(home.phrase.ticks()));
            (b >= a + LEAST).then_some(Repeat {
                from: a,
                len: b - a,
            })
        });
        let mut c = Clip {
            start: frame_of(clock, p.at),
            offset: media(lo).round().max(0.) as u64,
            len,
            silent: p.silent,
            comment: p.comment.clone(),
            notes: Some(Box::new(View {
                phrase: home.phrase.id,
                repeat,
                ..View::default()
            })),
            ..Clip::default()
        };
        if job.slot.is_some() {
            c.start = 0;
        }
        dress(&mut c, job, media, written, MAX_FRAMES * 2);
        c.curves = self.inner(s, strip, p, media);
        if let Some(map) = clock.1.as_ref().filter(|_| job.slot.is_none()) {
            c.settle(bpm, job.pace(bpm, map), swing, map);
        }
        c
    }
}
/// Let the curves of a clip move these settings, in this order.
fn aim<'a>(c: &mut Clip, goals: impl IntoIterator<Item = &'a Param>) {
    for (c, p) in c.curves.iter_mut().zip(goals) {
        c.param = p.clone();
    }
}
impl Home {
    /// Add notes that it does not have yet. None may differ from one it has.
    fn takes_in(&mut self, notes: &[Note]) -> bool {
        let at = |all: &[Note], n: &Note| {
            all.binary_search_by_key(&(n.tick, n.key), |n| (n.tick, n.key))
        };
        let same = |n: &Note| at(&self.notes, n).is_ok_and(|k| self.notes[k] == *n);
        let new: Vec<Note> = notes.iter().filter(|n| !same(n)).copied().collect();
        if new.iter().any(|n| at(&self.notes, n).is_ok()) {
            return false;
        }
        self.notes.extend(new);
        self.notes.sort_unstable();
        true
    }
}
/// What the format cannot say about notes, for those that are still where they
/// were, between these ticks.
fn restore(seq: &mut Sequence, x: &Extra, spans: &[(u32, u32)]) {
    let within = |tick: u32| spans.iter().any(|s| (s.0..s.1).contains(&tick));
    let end = seq.ticks();
    let known = |n: &&Note| within(n.tick) && n.tick.saturating_add(n.len) <= end;
    seq.notes.extend(x.hidden.iter().filter(known).copied());
    seq.notes.sort_unstable();
    let find = |notes: &[Note], tick: u32, key: u8| -> std::ops::Range<usize> {
        let from = notes.partition_point(|n| (n.tick, n.key) < (tick, key));
        let to = notes.partition_point(|n| (n.tick, n.key) <= (tick, key));
        from..to
    };
    for (tick, key, own) in x.feel.iter().filter(|f| within(f.0) && f.2.valid()) {
        let here = find(&seq.notes, *tick, *key);
        for n in &mut seq.notes[here] {
            if alike(&n.expression, own) {
                n.expression = *own;
            }
        }
    }
    for (tick, key, ops) in x.ops.iter().filter(|o| within(o.0) && o.2.valid()) {
        let here = find(&seq.notes, *tick, *key);
        seq.notes[here].iter_mut().for_each(|n| n.ops = *ops);
    }
}
