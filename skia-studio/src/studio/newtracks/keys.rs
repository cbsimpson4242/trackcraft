// SPDX-License-Identifier: GPL-3.0-or-later
//! Actions that add tracks. None has a key at first. What each does is in
//! `studio/newtracks.rs`.
use super::*;
use crate::session::catalog::usual::Kind;

#[rustfmt::skip]
pub(super) fn tracks(r: &mut Rows) {
    use Run::Call;
    r.section("Track", Context::Global, 0);
    let mut add = |id: &'static str, name, about, run: fn(&mut Studio) -> Result<()>| {
        r.add(id, &[], name, about, Call(run)).when(recording_or_live);
    };
    add("track.new", "New track", "Choose an instrument track, an audio track, a folder or a bus to add", Studio::new_ask);
    add("track.new-instrument", "New instrument track", "Add a track for notes below the selected one, like your default", |a| a.new_track(Kind::Instrument, false));
    add("track.new-audio", "New audio track", "Add a track for audio below the selected one, like your default", |a| a.new_track(Kind::Audio, false));
    add("track.new-folder", "New folder", "Add a folder below the selected track, like your default", |a| a.new_track(Kind::Folder, false));
    add("track.new-bus", "New bus", "Add a bus, like your default", |a| a.new_track(Kind::Bus, false));
    add("track.new-plain", "New plain track", "Add one like the selected row in kind, and leave out your default", Studio::new_plain);
    r.add("track.save-default", &[], "Use as default for new tracks", "Every new track, folder or bus of this kind begins like the selected one", Call(Studio::usual_ask))
        .when(|a| a.usual_reason());
}
