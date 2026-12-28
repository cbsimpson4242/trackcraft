// SPDX-License-Identifier: GPL-3.0-or-later
//! Rows of the registry for staying in step with others.
use super::{Run::Call, *};

#[rustfmt::skip]
pub(super) fn sync(r: &mut Rows) {
    r.section("Sync", Context::Global, 0);
    r.add("go.sync", &[], "Go to Sync", "Shared sessions with other copies, and what this one keeps in step with", Call(Studio::open_sync))
        .when(|a| a.capturing().then_some(TAKING));
    r.add("go.sync-midi", &[], "Go to MIDI clock and time code", "Which port is followed and how well, time code, and what each port is sent", Call(Studio::open_sync_midi))
        .when(|a| a.capturing().then_some(TAKING));
    r.add("sync.session", &[], "Shared session on or off", "Keep tempo and beat with other copies on this computer or the local network", Call(Studio::session_toggle))
        .when(|a| a.capturing().then_some(TAKING));
    r.add("sync.together", &[], "Start and stop together", "Start and stop with those in the session who have chosen the same", Call(|a| { a.together_toggle(); Ok(()) }));
    r.add("sync.lead", &[], "This song leads the session", "Let the session follow the tempo map of this song while it plays", Call(|a| { a.leading_here(); Ok(()) }))
        .when(|a| a.now.session.one_tempo().then_some("This song has no tempo map"));
    r.add("sync.follow", &[], "Follow a MIDI port on or off", "Let the clock or the time code of a MIDI port lead the transport", Call(Studio::follow_toggle))
        .when(|a| recording_or_live(a).or_else(|| (!a.following() && a.sync.enabled()).then_some("Stop sending the MIDI clock first")));
    r.add("sync.send", &[], "Send MIDI clock on or off", "Send the clock and what is chosen on the Sync page to the MIDI ports", Call(Studio::sync_toggle))
        .when(|a| a.following().then_some("Stop following a MIDI port first"));
}
