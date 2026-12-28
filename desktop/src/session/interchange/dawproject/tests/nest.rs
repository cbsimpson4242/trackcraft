// SPDX-License-Identifier: GPL-3.0-or-later
//! Containers in each other, as deep as they go, through a file and a folder.
use super::*;
use crate::{
    audio::modulation::{all_mut_in, assign_in, Home, Kind as Mover, Modulator},
    session::{
        hosted::Player,
        notefx,
        rig::{Kind, Way},
        Voice,
    },
};

/// A container of every kind that can hold another one, up to the limit. Each
/// has one more chain with a hosted plug-in somewhere in it.
fn deep() -> Result<(Session, Vec<Way>)> {
    let seq = Sequence {
        notes: (0..8)
            .map(|i| note(i * 240, 40 + 5 * i as u8, 200, 90))
            .collect(),
        ..Sequence::new(120, 1)
    };
    let mut t = sequence::sequence_track("Deep".into(), seq, Voice::Saw, 0, &[])?;
    let kinds = [Kind::Layers, Kind::Selector, Kind::Corners, Kind::Chain];
    let mut inner = Way::default();
    for n in 0..notefx::nest::DEEP {
        let kind = kinds[n % kinds.len()];
        let mut one = t.inside(inner)?;
        let id = one.enclose(kind)?;
        let mut other = Lane::cell(format!("Beside {n}"));
        other.voice = Voice::Square;
        other.sound.enabled = true;
        let name = format!("Plug-in {n}");
        let state = [n as u8; 30];
        match n % 3 {
            0 => other.plugin = Some(hosted(&name, true, &state)?),
            1 => {
                let m = sound::Module::host(hosted(&name, false, &state)?);
                other.sound.insert(None, m)?;
            }
            _ => {
                let plugin = hosted(&name, true, &state)?;
                other.players.push(Player {
                    plugin,
                    on: true,
                    off: false,
                });
            }
        }
        match kind {
            Kind::Chain => {}
            // This one has its chains already.
            Kind::Corners => {
                let c = &mut one.lane.rig.as_mut().context("none")?.cells[2];
                c.lane = other;
            }
            _ => {
                one.add_cell(Way::default(), Some(id), other)?;
            }
        }
        t = t.outside(inner, one)?;
        inner = inner.then(id);
    }
    let mut s = Session {
        tracks: vec![t],
        master: 1.,
        ..Session::default()
    };
    s.settle_plugins();
    // Curves on the track and a modulator in every chain on the way.
    let owner = Owner::Track(0);
    let mut ways = vec![];
    for n in 1..=notefx::nest::DEEP {
        let way = Way::new(&inner.path()[..n]);
        let to = Param::Volume.under(way);
        let line = vec![
            Point::new(0, 0.2, Shape::Linear),
            Point::new(9_000 + n as u64, 0.7, Shape::Linear),
        ];
        automation::store(&mut s, owner, &to, line)?;
        let m = Modulator::new(Mover::Lfo, Home::Track);
        let all = all_mut_in(&mut s, owner, way).context("no place")?;
        let id = all.add(m)?;
        assign_in(&mut s, owner, way, id, 0, &Param::Balance, 0.3)?;
        ways.push(way);
    }
    // Some of it is deactivated: a container, chains, devices and a player.
    let r = s.tracks[0].lane.rig.as_mut().context("none")?;
    r.cells.last_mut().context("none")?.off = true;
    s.tracks[0].lane.lanes_mut(&mut |l| {
        l.sound.modules.iter_mut().for_each(|m| m.off = true);
        l.players.iter_mut().for_each(|p| p.off = true);
        if let Some(r) = l.rig.as_mut().filter(|r| r.kind == Kind::Selector) {
            (r.off, r.cells[0].off) = (true, true);
        }
    });
    super::super::super::song::check(&s)?;
    Ok((s, ways))
}

#[test]
fn a_deep_tree_returns_exactly() -> Result<()> {
    let dir = tempfile::tempdir()?;
    plugins::use_config(dir.path());
    let (s, ways) = deep()?;
    let all = s.seats();
    assert_eq!(all.len(), 6);
    assert!(all.iter().all(|x| !x.0.way.path().is_empty()));
    // They are switched on, or rest with what they are in.
    assert!(all.iter().all(|x| x.1 || s.plugin_rests(x.0)));
    // Nobody approved these here, so they come back switched off.
    let mut held = s.clone();
    assert_eq!(held.hold_plugins().len(), 6);
    let back = round(&s, dir.path(), |_| {})?;
    same(&held, &back.session);
    let depth = |s: &Session| s.tracks[0].lane.rig.as_ref().map(|r| r.depth());
    assert_eq!(depth(&back.session), Some(notefx::nest::DEEP));
    for way in &ways {
        let p = Param::Volume.under(*way);
        assert!(automation::points(&back.session, Owner::Track(0), &p).is_some());
        let l = back.session.tracks[0]
            .lane
            .within(way.path())
            .context("no chain")?;
        assert_eq!(l.modulation.list[0].routes.len(), 1);
    }
    let folder = dir.path().join("folder");
    super::super::super::write_folder(&s, "A song", &folder, &Progress::default())?;
    let back = super::super::super::open(&folder, &Progress::default())?;
    same(&held, &back.session);
    // And so does a project file, byte for byte.
    let (one, two) = (dir.path().join("a.tcs"), dir.path().join("b.tcs"));
    s.save(&one, false)?;
    let again = Session::open(&one)?;
    same(&s, &again);
    again.save(&two, false)?;
    assert!(std::fs::read(&one)? == std::fs::read(&two)?);
    Ok(())
}
/// Without what TrackCraft added to the file, the notes still arrive.
#[test]
fn a_deep_tree_leaves_its_notes_to_other_programs() -> Result<()> {
    let dir = tempfile::tempdir()?;
    plugins::use_config(dir.path());
    let (mut s, _) = deep()?;
    s.hold_plugins();
    let back = round(&s, dir.path(), |all| all.retain(|e| e.0 != EXTRA))?;
    let notes = |s: &Session| s.tracks[0].sequence().map(|q| q.notes);
    assert_eq!(notes(&back.session)?, notes(&s)?);
    Ok(())
}
