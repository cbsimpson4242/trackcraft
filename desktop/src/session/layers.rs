//! Curves that are laid over others, as far as a whole project knows of them.

use super::*;
use crate::audio::automation::Curve;

impl Session {
    /// Something in it is news to builds that know one curve for every setting
    /// alone. They refuse its file.
    pub(super) fn layered(&self) -> bool {
        let news = |c: &Curve| c.param.layer().is_some();
        let tracks = self.tracks.iter().map(|t| &t.lane);
        let clips = tracks.clone().flat_map(Lane::all_clips);
        let buses = self.routing.buses.iter();
        let mut curves = (tracks.clone().flat_map(|l| &l.curves))
            .chain(clips.flat_map(|c| &c.curves))
            .chain(buses.flat_map(|b| &b.curves))
            .chain(&self.routing.master.curves)
            .chain(&self.globals.curves);
        let shelves = tracks.map(|l| &l.strands);
        let mut shelves = shelves.chain(self.strands.buses.iter().map(|b| &b.1));
        curves.any(news) || shelves.any(|s| s.params().any(|p| p.layer().is_some()))
    }
}
