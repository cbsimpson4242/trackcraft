// SPDX-License-Identifier: GPL-3.0-or-later
//! How modulators are tied into a mix: to the lines that read parameters, to
//! the voices of instruments, and to what followers hear.
use super::{
    cues::Mouth,
    run::{Engine, Scope, Tap},
    AMOUNT,
};
use crate::{
    audio::{
        automation::{Line, Owner, Param, Scene, Visit},
        routing, Graph, Playback, Source, Update,
    },
    session::{rig::Way, Section, Session},
};
use std::sync::Arc;
use trackcraft_native::mixer::BlockMixer;

impl Source {
    /// Tie everything that reads a parameter of this track to its modulators.
    /// `strip` reaches the lines of its mixer strip.
    fn tie(&mut self, strip: &mut dyn FnMut(Visit)) {
        self.tie_inner();
        let Some(mut m) = self.modulation.take() else {
            return;
        };
        let mut late = 0;
        let mut look = |l: &mut Line| late = l.late().max(late);
        self.visit(&mut look);
        strip(&mut look);
        // Strips read what was worked out for sound that was read ahead, and
        // note effects what was there before the block, some of them a while
        // ago.
        let notes = self.notes.as_ref().map_or(0, |n| n.reach());
        m.reach((late + self.ahead() as usize).max(notes));
        strip(&mut |l| m.tie(l));
        for (id, ear) in m.modules() {
            self.rack.overhear(*id, ear);
        }
        for (node, ear) in m.offers() {
            self.synth.overhear(*node, ear);
        }
        self.modulation = Some(m);
        self.tie_own();
    }
    /// The same after a part of the track was replaced by another one.
    pub(in crate::audio) fn tie_again(&mut self) {
        self.tie_own();
        self.inner().for_each(|c| c.source.tie_again());
    }
    fn tie_inner(&mut self) {
        for c in self.inner() {
            let (source, strip) = c.parts();
            source.tie(&mut |f| strip.visit(f));
        }
        self.guests
            .iter_mut()
            .for_each(|g| g.source.tie(&mut |_| {}));
    }
    fn tie_own(&mut self) {
        let Some(m) = self.modulation.take() else {
            return;
        };
        self.visit(&mut |l| m.tie(l));
        if let Some(notes) = &mut self.notes {
            notes.sway(m.voices());
        }
        if let Some(host) = self.host.as_mut().filter(|_| self.instrument) {
            host.guide(m.voices());
        }
        self.modulation = Some(m);
    }
    /// Work modulation out for the performance frames of a span.
    pub(in crate::audio) fn sway(
        &mut self,
        span: (u64, u64),
        shift: u64,
        section: &Section,
        jump: bool,
    ) {
        if let Some(notes) = &mut self.notes {
            let late = notes.brings.iter_mut();
            late.for_each(|c| c.count(span.0, shift, &self.sections));
        }
        let notes = self.notes.as_ref();
        let events = notes.map_or(&[][..], |n| &n.events);
        if let Some(mouth) = &mut self.mouth {
            mouth.say(events, (span.1 - span.0) as usize, jump);
        }
        if let Some(m) = &mut self.modulation {
            let touches = notes.map_or(&[][..], |n| &n.touches);
            let lifts = notes.map_or(&[][..], |n| &n.lifts);
            m.expect(lifts);
            if m.carries() {
                let brings = notes.map_or(&[][..], |n| &n.brings);
                let map = &self.sections;
                m.bring(brings, self.deck.sounding(map, shift), (span.0, shift, map));
            }
            m.run(span, shift, section, (events, touches), jump);
        }
        self.deck.forget();
    }
    pub(in crate::audio) fn hear(&self, tap: Tap, pcm: &[f32]) {
        if let Some(m) = &self.modulation {
            m.hear(tap, pcm);
        }
    }
}
impl Engine {
    /// Work modulation out for a bus, which has no notes.
    pub(in crate::audio) fn run_bus(&mut self, spans: &[routing::Stretch]) {
        for &(at, count, section, shift) in spans {
            let start = at + shift;
            self.visit(&mut |l| l.enter(start, shift, &Scene::Arrangement));
            let span = (start, start + count as u64);
            self.run(span, shift, &section, (&[], &[]), false);
        }
    }
}
impl Graph {
    /// Tie modulators to all that they move, once everything is in its place.
    pub(in crate::audio) fn tie(&mut self) {
        for (i, s) in self.sources.iter_mut().enumerate() {
            let router = &mut self.router;
            s.tie(&mut |f| {
                if let Some(r) = router {
                    r.visit(Owner::Track(i), f);
                }
            });
        }
        if let Some(r) = &mut self.router {
            r.tie();
        }
        // Tracks tell about their notes where somebody listens to those.
        let mut heard = vec![false; self.sources.len()];
        for s in &mut self.sources {
            s.all(&mut |s| {
                let own = s.modulation.iter().flat_map(|m| m.eavesdrops());
                own.for_each(|k| heard[k] = true);
            });
        }
        let router = self.router.iter_mut().flat_map(|r| r.engines());
        for m in router.chain(self.desk.engine.as_mut()) {
            m.eavesdrops().for_each(|k| heard[k] = true);
        }
        for (s, _) in self.sources.iter_mut().zip(heard).filter(|x| x.1) {
            s.mouth = Some(Box::new(Mouth::new()));
        }
    }
    /// Let followers hear what their tracks played in the last block.
    pub(in crate::audio) fn overhear(&mut self) {
        if std::mem::take(&mut self.heard) {
            return;
        }
        let Self {
            sources,
            mixer,
            router,
            desk,
            ..
        } = self;
        let mut all = |f: &mut dyn FnMut(&mut Engine)| {
            for s in sources.iter_mut() {
                s.all(&mut |s| s.modulation.iter_mut().for_each(|m| f(m)));
            }
        };
        match router {
            Some(r) => {
                all(&mut |m| m.feed(|k| r.track(k)));
                r.overhear();
                let master = desk.engine.iter_mut();
                master.for_each(|m| m.feed(|k| r.track(k)));
            }
            None => {
                all(&mut |m| m.feed(|k| stem(mixer, k)));
                let master = desk.engine.iter_mut();
                master.for_each(|m| m.feed(|k| stem(mixer, k)));
            }
        }
        if sources.iter().all(|s| s.mouth.is_none()) {
            return;
        }
        for i in 0..sources.len() {
            // Lent out, so that the others can be asked. Moves only.
            if let Some(mut m) = sources[i].modulation.take() {
                m.learn(|k| sources[k].mouth.as_deref());
                sources[i].modulation = Some(m);
            }
            if let Some(mut rig) = sources[i].rig.take() {
                for c in &mut rig.cells {
                    c.source.all(&mut |s| {
                        let own = s.modulation.iter_mut();
                        own.for_each(|m| m.learn(|k| sources[k].mouth.as_deref()));
                    });
                }
                sources[i].rig = Some(rig);
            }
        }
        let buses = router.iter_mut().flat_map(|r| r.engines());
        for m in buses.chain(desk.engine.as_mut()) {
            m.learn(|k| sources[k].mouth.as_deref());
        }
        for mouth in sources.iter_mut().filter_map(|s| s.mouth.as_mut()) {
            mouth.told();
        }
    }
    pub(in crate::audio) fn show(&mut self, scope: &Arc<Scope>) {
        for (i, s) in self.sources.iter_mut().enumerate() {
            s.each(Way::default(), &mut |way, s| {
                if let Some(m) = &mut s.modulation {
                    m.seated(way.seat(i));
                    m.show(scope.clone());
                }
            });
        }
        if let Some(r) = &mut self.router {
            r.engines().for_each(|m| m.show(scope.clone()));
        }
        if let Some(m) = &mut self.desk.engine {
            m.show(scope.clone());
        }
    }
    /// Move a setting of a modulator, or the amount of a route.
    pub(in crate::audio) fn tweak(&mut self, owner: Owner, param: &Param, norm: f32) {
        if let Param::Global(_) = param {
            return self.knobs(&mut |l| {
                if l.param == *param {
                    l.move_rest(norm);
                }
            });
        }
        if let Param::Plugin { .. } | Param::Hosted { .. } | Param::Player { .. } = param {
            return self.line(owner, param, |l| l.move_rest(norm));
        }
        let engine = match owner.host() {
            Owner::Track(i) => {
                self.copies(i, &mut |s| s.tweak(param, norm));
                let s = self.sources.get_mut(i);
                return s.into_iter().for_each(|s| s.tweak(param, norm));
            }
            Owner::PROJECT => self.desk.engine.as_mut(),
            owner => {
                let r = self.router.as_mut();
                r.and_then(|r| r.engine(owner))
            }
        };
        if let Some(m) = engine {
            m.tweak(param, norm);
        }
    }
}
impl Graph {
    /// Every reader of a knob of the project.
    pub(in crate::audio) fn knobs(&mut self, f: Visit) {
        for s in &mut self.sources {
            s.all(&mut |s| s.modulation.iter_mut().for_each(|m| m.knobs(f)));
        }
        if let Some(r) = &mut self.router {
            r.engines().for_each(|m| m.knobs(f));
        }
        if let Some(m) = &mut self.desk.engine {
            m.knobs(f);
        }
    }
}
fn stem(mixer: &BlockMixer, k: usize) -> &[f32] {
    mixer.stem(k).unwrap_or(&[])
}

impl Playback {
    /// Outputs of the modulators that are watched.
    pub fn scope(&self) -> &Arc<Scope> {
        &self.scope
    }
    /// Move a setting of a modulator, or an amount, that has no curve, without
    /// preparing anything. `param` must have been there when playback began.
    pub fn tweak_modulator(&self, owner: Owner, param: &Param, norm: f32) {
        let _ = self.changes.send(Update::Tweak(owner, param.clone(), norm));
    }
    /// Where a parameter of a plug-in stands while its curve is not listened to.
    /// Without this it would go back to where it stood when the mix was made.
    pub fn stand(&self, owner: Owner, param: &Param, norm: f32) {
        let _ = self
            .changes
            .send(Update::Tweak(owner.host(), param.clone(), norm));
    }
    /// The settings and amounts that lead from the modulators of one session
    /// to those of another, if nothing else about them differs.
    pub fn changes(old: &Session, new: &Session, owner: Owner) -> Option<Vec<(Param, f32)>> {
        let Owner::Track(i) = owner else {
            return changes(super::all(old, owner)?, super::all(new, owner)?);
        };
        // Those of its chains as well, from the track in.
        let (a, b) = (old.tracks.get(i)?, new.tracks.get(i)?);
        let (a, b) = (a.lane.walk(), b.lane.walk());
        if !a.iter().map(|x| x.0).eq(b.iter().map(|x| x.0)) {
            return None;
        }
        let mut out = vec![];
        for ((way, _, a), (.., b)) in a.into_iter().zip(b) {
            let all = changes(&a.modulation, &b.modulation)?;
            out.extend(all.into_iter().map(|(p, v)| (p.under(way), v)));
        }
        Some(out)
    }
}
/// See `Playback::changes`. Settings that decide how a modulator is built are
/// no such change.
pub fn changes(old: &super::Modulators, new: &super::Modulators) -> Option<Vec<(Param, f32)>> {
    if old.list.len() != new.list.len() {
        return None;
    }
    let mut out = vec![];
    for (a, b) in old.list.iter().zip(&new.list) {
        let bare = |m: &super::Modulator| {
            let mut m = m.clone();
            m.name.clear();
            m.params.clear();
            for r in &mut m.routes {
                r.amount = 0.;
                r.label.clear();
            }
            m
        };
        if bare(a) != bare(b) {
            return None;
        }
        let specs = b.kind.specs();
        for (i, (x, y)) in a.params.iter().zip(&b.params).enumerate() {
            if x != y {
                if specs[i].fixed {
                    return None;
                }
                out.push((b.address(i), specs[i].norm(*y)));
            }
        }
        for (x, y) in a.routes.iter().zip(&b.routes) {
            if x.amount != y.amount {
                let param = Param::Route {
                    modulator: b.id,
                    route: y.id,
                };
                out.push((param, AMOUNT.norm(y.amount)));
            }
        }
    }
    Some(out)
}
