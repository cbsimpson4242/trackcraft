// SPDX-License-Identifier: GPL-3.0-or-later
//! Older names of commands. Pages that did the same as a newer one are gone,
//! and whatever still names a command of theirs, such as a file with keys, a
//! pinned button, a controller, a script or a message from the network, gets
//! the command that stands in for it. Such a name is never used for anything
//! else again.
use super::{
    commands::{registry, Registry, TAKING},
    keymap::{Chord, Keymap},
    *,
};
use crate::{
    audio::automation::{Owner, Param},
    session::older::Report,
};
use std::collections::BTreeMap;

/// The older name, the one of today, and the key that the older one had.
type Name = (&'static str, &'static str, &'static str);
#[rustfmt::skip]
const NAMES: [Name; 108] = [
    ("go.launch", "go.launcher", "F5"),
    ("launch.slot.scene", "launcher.next", ""),
    ("launch.slot.scene.lower", "launcher.previous", ""),
    ("launch.slot.pin-clip", "launcher.pin", ""),
    ("launch.slot.clear-slot", "launcher.clear", ""),
    ("launch.slot.length", "launcher.set.length", ""),
    ("launch.slot.length.lower", "launcher.set.length.lower", ""),
    ("launch.playback.grid", "launcher.set.default", ""),
    ("launch.playback.grid.lower", "launcher.set.default.lower", ""),
    ("launch.playback.print-on-stop", "launcher.set.print", ""),
    ("launch.playback.midi-pads", "launcher.set.pads", ""),
    ("launch.playback.midi-pads.lower", "sync.send", ""),
    ("launch.playback.clock-in", "sync.follow", ""),
    ("launch.playback.follow", "launcher.set.track-then", ""),
    ("launch.playback.follow.lower", "launcher.set.track-then.lower", ""),
    ("launch.bounce.slot-in-place", "bounce.in-place", ""),
    ("launch.bounce.slot-to-track", "bounce.new-track", ""),
    ("go.mix", "go.mixer", "F6"),
    ("mix.mix.page", "go.inserts", ""),
    ("mix.mix.page.lower", "go.routing", ""),
    ("mix.mix.group", "go.routing", ""),
    ("mix.mix.group.lower", "go.routing", ""),
    ("mix.mix.route", "go.routing", ""),
    ("mix.mix.route.lower", "go.routing", ""),
    ("mix.mix.group-gain", "go.routing", ""),
    ("mix.mix.group-gain.lower", "go.routing", ""),
    ("mix.channel.room-send", "go.routing", ""),
    ("mix.channel.room-send.lower", "go.routing", ""),
    ("mix.channel.tremolo", "go.modulators", ""),
    ("mix.channel.tremolo.lower", "go.modulators", ""),
    ("mix.channel.auto-pan", "go.modulators", ""),
    ("mix.channel.auto-pan.lower", "go.modulators", ""),
    ("mix.channel.period", "go.modulators", ""),
    ("mix.channel.period.lower", "go.modulators", ""),
    ("mix.automation.target", "go.automation", ""),
    ("mix.automation.at-cursor", "go.automation", ""),
    ("mix.automation.at-cursor.lower", "go.automation", ""),
    ("mix.automation.curve", "go.automation", ""),
    ("mix.automation.points", "go.automation", ""),
    ("mix.edit.previous", "go.automation", ""),
    ("mix.edit.next", "go.automation", ""),
    ("mix.edit.remove-point", "go.automation", ""),
    ("mix.edit.clear-lane", "go.automation", ""),
    ("mix.mix.find-plugins", "inserts.files.find-plugins", ""),
    ("mix.mix.file", "inserts.files.file", ""),
    ("mix.mix.file.lower", "inserts.files.file.lower", ""),
    ("mix.mix.trust-run", "inserts.files.trust-run", ""),
    ("mix.mix.trust-run.lower", "inserts.files.trust-run.lower", ""),
    ("mix.plugin.bypass", "inserts.plugin.bypass", ""),
    ("mix.plugin.remove", "inserts.plugin.remove", ""),
    ("mix.plugin.parameter", "inserts.plugin.parameter", ""),
    ("mix.plugin.parameter.lower", "inserts.plugin.parameter.lower", ""),
    ("mix.plugin.value", "inserts.plugin.value", ""),
    ("mix.plugin.value.lower", "inserts.plugin.value.lower", ""),
    ("mix.chain.device", "inserts.chain.device", ""),
    ("mix.chain.device.lower", "inserts.chain.device.lower", ""),
    ("mix.chain.bypass", "inserts.chain.bypass", ""),
    ("mix.chain.move", "inserts.chain.move", ""),
    ("mix.chain.move.lower", "inserts.chain.move.lower", ""),
    ("mix.chain.remove", "inserts.chain.remove", ""),
    ("mix.add.filter", "inserts.add.filter", ""),
    ("mix.add.drive", "inserts.add.drive", ""),
    ("mix.add.delay", "inserts.add.delay", ""),
    ("mix.add.editor", "inserts.add.editor", ""),
    ("mix.add.editor.lower", "inserts.add.editor.lower", ""),
    ("clip.takes.comp-group", "arrange.takes", ""),
    ("clip.takes.comp-group.lower", "arrange.takes", ""),
    ("clip.takes.comp-region", "arrange.takes", ""),
    ("clip.takes.stretch", "clip.length.stretch", ""),
    ("clip.takes.stretch.lower", "clip.length.stretch.lower", ""),
    ("clip.takes.fit-to-bar", "clip.length.fit-to-bar", ""),
    ("sound.route.route", "go.modulators", ""),
    ("sound.route.route.lower", "go.modulators", ""),
    ("sound.route.source", "go.modulators", ""),
    ("sound.route.source.lower", "go.modulators", ""),
    ("sound.route.to-module", "go.modulators", ""),
    ("sound.route.to-module.lower", "go.modulators", ""),
    ("sound.route.to-parameter", "go.modulators", ""),
    ("sound.route.to-parameter.lower", "go.modulators", ""),
    ("sound.amount.depth", "go.modulators", ""),
    ("sound.amount.depth.lower", "go.modulators", ""),
    ("sound.amount.fine-depth", "go.modulators", ""),
    ("sound.amount.fine-depth.lower", "go.modulators", ""),
    ("sound.amount.invert", "go.modulators", ""),
    ("sound.amount.add-or-remove", "sound.value.modulate", ""),
    ("sound.amount.add-or-remove.lower", "sound.value.modulate.lower", ""),
    ("sound.lfo.lfo", "go.modulators", ""),
    ("sound.lfo.shape", "go.modulators", ""),
    ("sound.lfo.shape.lower", "go.modulators", ""),
    ("sound.lfo.rate", "go.modulators", ""),
    ("sound.lfo.rate.lower", "go.modulators", ""),
    ("sound.lfo.phase", "go.modulators", ""),
    ("sound.lfo.phase.lower", "go.modulators", ""),
    ("sound.follower.attack", "go.modulators", ""),
    ("sound.follower.attack.lower", "go.modulators", ""),
    ("sound.follower.release", "go.modulators", ""),
    ("sound.follower.release.lower", "go.modulators", ""),
    ("sound.follower.gain", "go.modulators", ""),
    ("sound.follower.gain.lower", "go.modulators", ""),
    ("sound.random.step", "go.modulators", ""),
    ("sound.random.step.lower", "go.modulators", ""),
    ("sound.random.glide", "go.modulators", ""),
    ("sound.random.glide.lower", "go.modulators", ""),
    ("sound.random.seed", "go.modulators", ""),
    ("sound.random.seed.lower", "go.modulators", ""),
    ("sound.follower.reset-follower", "go.modulators", ""),
    ("sound.random.reset-random", "go.modulators", ""),
    ("sound.track.reset-macros", "go.modulators", ""),
];
/// The same for names of pages.
const PAGES: [(&str, &str); 2] = [("launch", "grid"), ("mix", "mixer")];

/// The name of today for one that is gone.
pub fn now(id: &str) -> Option<&'static str> {
    NAMES.iter().find(|n| n.0 == id).map(|n| n.1)
}
/// The page of today for one that a window was left on.
pub fn page(name: &str) -> &str {
    PAGES.iter().find(|p| p.0 == name).map_or(name, |p| p.1)
}
/// Give the keys of older names to the commands of today, beside those that
/// they have. A key that is taken there, or not allowed, is left out: it was
/// chosen for a page of its own and must not take one away here.
pub fn give(own: &mut BTreeMap<String, Vec<Chord>>, older: BTreeMap<String, Vec<Chord>>) {
    let reg: &Registry = registry();
    for (id, chords) in older {
        let Some((_, to, had)) = NAMES.iter().find(|n| n.0 == id) else {
            continue;
        };
        let Some(i) = reg.find(to) else { continue };
        let c = &reg.list[i];
        let mut keys = own.get(*to).unwrap_or(&c.defaults).clone();
        // Somebody chose others in its place.
        if !own.contains_key(*to) {
            keys.retain(|k| Chord::parse(had) != Some(*k) || chords.contains(k));
        }
        for chord in chords {
            let map = Keymap::with(own.clone());
            if !keys.contains(&chord) && map.free(c, chord) {
                keys.push(chord);
            }
        }
        own.insert(to.to_string(), keys);
    }
}

impl Studio {
    /// Turn what is from older releases into what does the same now.
    pub(super) fn renew_project(&mut self) -> Result<()> {
        if let Some(why) = self.renew_refusal() {
            bail!(why);
        }
        let base = self.now.clone();
        let said = self.now.session.bring_up_to_date();
        self.renew_places(&said);
        if !said.done.is_empty() {
            self.saying = Some(say("Bring project up to date").into());
            self.commit(base);
            self.rebuild()?;
        }
        self.renew_told(&said);
        Ok(())
    }
    /// Say it in a line, and keep all of it with the results of imports.
    pub(super) fn renew_told(&mut self, said: &Report) {
        self.status = said.line().into();
        self.exchange.last = Some((say("What became of older parts").into(), said.results()));
        self.exchange.top = 0;
        self.renew_shown();
    }
    /// What the editor shows and holds of an old setting is its successor now.
    fn renew_shown(&mut self) {
        let owner = self.curve_owner();
        let s = &self.now.session;
        let to = |owner: Owner, p: &mut Param| *p = s.of_today(owner, p.clone(), 0.).0;
        to(owner, &mut self.envelope.param);
        let l = &mut self.arrange.strands;
        l.at.iter_mut().for_each(|x| to(x.owner, &mut x.param));
        l.chosen.iter_mut().for_each(|x| to(x.owner, &mut x.param));
        let pairs = l.marked.iter_mut().chain(&mut l.into).chain(&mut l.touched);
        pairs.for_each(|(owner, p)| to(*owner, p));
    }
    pub(super) fn renew_refusal(&self) -> Option<&'static str> {
        if self.capturing() || self.live.running {
            return Some(TAKING);
        }
        (!self.now.session.has_old_parts()).then_some("Nothing in this project is from an older release")
    }
    /// Tracks have become one. What was chosen on one of them is on that now.
    fn renew_places(&mut self, said: &session::older::Report) {
        if said.merged.is_empty() {
            return;
        }
        for all in &said.merged {
            let at = self.now.track;
            let at = if all.contains(&at) { all[0] } else { at };
            self.now.track = at - all[1..].iter().filter(|i| **i < at).count();
        }
        let at = self.cursor;
        let clips = self.now.session.tracks.get(self.now.track).map(|t| &t.lane.clips);
        let here = clips.and_then(|c| c.iter().position(|c| (c.start..c.end()).contains(&at)));
        self.now.clip = here.unwrap_or(0);
        self.arrange.tracks.clear();
    }
    /// The same for an edit that changed such a part, in the step of that edit.
    pub(super) fn renew_changed(&mut self, before: &Session) {
        let said = self.now.session.follow_old_parts(before);
        self.renew_places(&said);
        if !said.is_empty() {
            self.mix.renewed = Some(said);
        }
    }
}

#[cfg(test)]
#[path = "older_tests.rs"]
mod tests;
