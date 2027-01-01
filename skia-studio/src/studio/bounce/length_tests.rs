// SPDX-License-Identifier: GPL-3.0-or-later
//! A bounce in a song with a modulator that goes by how long the song is.
use super::*;
use crate::audio::{
    automation::Param,
    modulation::{Home, Kind, Modulator},
};

#[test]
fn a_bounce_says_that_its_tail_does_not_count_for_who_follows_the_song() -> Result<()> {
    for follows in [false, true] {
        let mut a = Rig::new()?;
        if follows {
            let mut s = a.now.session.clone();
            let all = &mut s.tracks[0].lane.modulation;
            let id = all.add(Modulator::new(Kind::Song, Home::Track))?;
            all.connect(id, 0, Param::Balance, 0.5, String::new())?;
            a.a = {
                let mut new = Studio::from_session(s, "Song".into());
                new.shelf.root = Some(a.dir.path().into());
                new.live.desk = Some(vec![]);
                new.looping = false;
                new.arrange_refresh();
                new
            };
        }
        let (before, was, end) = (a.bytes()?, sound(&a.now.session)?, a.now.session.end());
        for key in ["bounce.new-track", "bounce.in-place"] {
            (a.now.track, a.now.clip) = (1, 0);
            a.arrange.on = On::Tracks;
            a.perform(commands::index(key))?;
            a.wait()?;
            let s = &a.now.session;
            assert!(s.end() > end, "{key}: no tail");
            assert_eq!(s.course() == end, follows, "{key}");
            assert_eq!(a.status.contains(TAIL), follows, "{key}: {}", a.status);
            near(&sound(s)?[..was.len()], &was, 1e-5);
            assert_eq!(a.undo.len(), 1);
            a.action(Undo)?;
            assert!(a.bytes()? == before, "{key}");
        }
    }
    Ok(())
}
