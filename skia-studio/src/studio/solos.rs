// SPDX-License-Identifier: GPL-3.0-or-later
//! What a solo does to other solos. By a setting of the program each one ends
//! all others, unless a key is held or a command is used that adds to them.
//! Strips that solos never silence are heard in either way.
use super::{mixer::Lane, settings::Solos, *};
use crate::{
    audio::automation::{self as auto, Param},
    session::rig::Way,
};

/// Solo just these tracks and this bus, or nothing if that is how it is.
/// Whether they are soloed now.
pub(super) fn only(s: &mut Session, tracks: &[usize], bus: Option<u16>) -> bool {
    let want = |i: usize| tracks.contains(&i);
    let own = |id: u16| Some(id) == bus;
    let mut each = s.tracks.iter().enumerate();
    let alone = each.all(|(i, t)| t.lane.solo == want(i))
        && s.routing.buses.iter().all(|b| b.solo == own(b.id));
    for (i, t) in s.tracks.iter_mut().enumerate() {
        t.lane.solo = !alone && want(i);
    }
    for b in &mut s.routing.buses {
        b.solo = !alone && own(b.id);
    }
    !alone
}

impl Studio {
    /// Whether a solo that is given now ends all others.
    pub(super) fn solo_ends(&self) -> bool {
        self.prefs.set.solos == Solos::Alone && !self.manners.adding
    }
    /// Do something whose solos join the others, whatever the setting says.
    pub(super) fn solo_adding<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        let was = std::mem::replace(&mut self.manners.adding, true);
        let out = f(self);
        self.manners.adding = was;
        out
    }
    /// Whether this is a solo button of any kind.
    pub(super) fn solo_button(&self, a: Action) -> bool {
        use nest::{page::Knob, Part as N};
        matches!(
            a,
            Solo(_)
                | Strip(mixer::Part::Solo(_))
                | Action::Nest(N::Strip(_, Knob::Solo))
                | Action::Sampler(sampler::Part::Strip(_, sampler::Fader::Solo))
        )
    }
    /// Solo a track of any place in the list, or a bus, or end that.
    pub(super) fn solo_set(
        &mut self,
        track: Option<usize>,
        bus: Option<u16>,
        on: bool,
    ) -> Result<()> {
        if on && self.solo_ends() {
            return self.solo_only(track, bus);
        }
        self.solo_adding(|a| match (track, bus) {
            (Some(i), _) => a.action(Solo(i)),
            (_, Some(id)) => a.bus_change(id, "Solo bus", |b| {
                b.solo = on;
                Ok(())
            }),
            _ => Ok(()),
        })
    }
    /// The selected track joins the tracks on solo, or leaves them.
    pub fn solo_add_here(&mut self) -> Result<()> {
        self.solo_adding(|a| a.action(Solo(a.now.track)))
    }
    /// The same for the strip with the focus in the mixer.
    pub fn solo_add_strip(&mut self) -> Result<()> {
        self.solo_adding(|a| a.mixer_do(mixer::Key::Solo))
    }
    /// Solo a layer of the selected track, or end that.
    pub(super) fn solo_layer(&mut self, way: Way, id: u16) -> Result<()> {
        let lane = Lane::Layer(self.now.track, way.then(id));
        self.solo_inside(lane, self.solo_ends())
    }
    /// The same for something whose solo is a setting of the track, beside
    /// others that have such a one.
    pub(super) fn solo_beside(&mut self, own: &Param, all: &[Param]) -> Result<()> {
        let on = |p: &Param| self.nest_value(p) >= 0.5;
        let alone = all.iter().all(|p| on(p) == (p == own));
        let owner = self.nest_owner();
        self.arrange_change("Solo layer", |s| {
            for p in all {
                let v = f32::from(u8::from(!alone && p == own));
                if auto::read(s, owner, p) != Some(v) {
                    auto::write(s, owner, p, v)?;
                }
            }
            Ok(())
        })
    }
}

#[cfg(test)]
#[path = "solo_tests.rs"]
mod tests;
