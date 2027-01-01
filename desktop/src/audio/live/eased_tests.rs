// SPDX-License-Identifier: GPL-3.0-or-later
//! Gentle routes, under notes that are played live.
use super::{
    carry_tests::{Act, Player},
    hand_tests::both,
    split_tests::far,
    *,
};
use crate::{
    audio::{
        notes::curve_tests::{session, track},
        sound::{Clock, Follower, Kind, Module, Patch, Random, Route, Source},
    },
    session::Rate,
};

/// A track whose devices are moved by what the sheet of an older project held.
fn moved(kind: Kind, depths: [f32; 4]) -> Result<Session> {
    let mut sound = Patch {
        enabled: true,
        macros: [0.3, 0., 0., 0.],
        follower: Follower {
            gain_db: 12.,
            ..Default::default()
        },
        random: Random {
            clock: Clock::Beats(0.25),
            smooth: 0.5,
            seed: 7,
        },
        ..Default::default()
    };
    sound.insert(None, Module::new(kind)).map_err(anyhow::Error::msg)?;
    let module = sound.modules[0].id;
    let all = [Source::Lfo1, Source::Follower, Source::Random, Source::Macro1];
    for (source, depth) in all.into_iter().zip(depths) {
        sound.routes.push(Route {
            source,
            module,
            param: 0,
            depth,
        });
    }
    let mut s = session(track("Polysynth", Default::default())?);
    s.tracks[0].lane.sound = sound;
    let said = s.bring_up_to_date();
    assert!(said.kept.is_empty(), "{said:?}");
    let gentle = s.tracks[0].lane.modulation.list.iter().flat_map(|m| &m.routes);
    assert_eq!(gentle.filter(|r| r.eased).count(), 4);
    Ok(s)
}

#[test]
fn gentle_routes_move_live_notes_as_those_of_a_clip() -> Result<()> {
    for kind in [Kind::Gain, Kind::EqPlus] {
        for rate in [44_100, 48_000, 96_000] {
            let mut s = moved(kind, [0.1, 0.2, 0.15, 0.1])?;
            s.chosen = Rate::try_from(rate).map_err(anyhow::Error::msg)?;
            both(&format!("{kind:?} {rate}"), s, 57)?;
        }
    }
    Ok(())
}
/// What they add does not jump where a key is held and the project changes, or
/// the song starts.
#[test]
fn gentle_routes_go_on_while_a_key_is_held() -> Result<()> {
    fn nothing(s: &mut Session) {
        s.tracks[0].lane.name.push('x');
    }
    for rate in [48_000, 96_000] {
        let mut s = moved(Kind::Gain, [0., 0.4, 0., 0.1])?;
        s.chosen = Rate::try_from(rate).map_err(anyhow::Error::msg)?;
        let hold = [(10, Act::On(60)), (170, Act::Off(60))];
        let still = Player::new(&s, 256)?.play(200, &hold)?;
        let top = still.heard.iter().fold(0f32, |m, f| m.max(f[0].abs()));
        for (act, what) in [(Act::Edit(nothing), "an edit"), (Act::Start(0), "a start")] {
            let acts = [hold[0], (80, act), hold[1]];
            let p = Player::new(&s, 256)?.play(200, &acts)?;
            let most = far(&still.heard, &p.heard);
            println!("{what} at {rate}: {most} of {top}");
            assert!(top > 0.01 && most < top * 1e-3, "{what} at {rate}: {most} of {top}");
        }
    }
    Ok(())
}
