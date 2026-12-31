// SPDX-License-Identifier: GPL-3.0-or-later
//! Devices with a source of their own, worked like a user does.
use super::*;
use crate::audio::{
    automation::{self as auto, Owner, Param},
    plugins::Tap,
    routing::{self, Key},
    sound::{Kind as Fx, Module, Patch},
};
use crate::session::folders::Place;

/// The device asks for a key, and takes it from here.
pub(super) fn listens(kind: Fx, tap: Option<Tap>) -> Module {
    let mut m = Module::new(kind);
    let (at, on) = kind.key_setting().unwrap();
    m.params[at] = on;
    m.tap = tap;
    m
}
pub(super) fn with(modules: Vec<Module>) -> Patch {
    let mut p = Patch {
        enabled: true,
        ..Patch::default()
    };
    for m in modules {
        p.insert(None, m).unwrap();
    }
    p
}
/// The second track plays to a bus and listens to the first one.
pub(super) fn studio() -> Result<(Studio, u16)> {
    let mut a = Studio::new(None)?;
    a.now.session.tracks.truncate(3);
    let names = ["Kick", "Bass", "Pad"];
    for (t, name) in a.now.session.tracks.iter_mut().zip(names) {
        t.lane.name = name.into();
        t.lane.sound = Patch::default();
    }
    let key = routing::track_key(&mut a.now.session, 0)?;
    let bus = a.now.session.routing.add("Drums")?;
    let bass = &mut a.now.session.tracks[1].lane;
    bass.sound = with(vec![listens(Fx::CompPlus, Tap::at(key))]);
    bass.routing.output = routing::Output::Bus(bus);
    a.now.session.settle_plugins();
    a.now.session.use_phrases_everywhere()?;
    a.now.track = 0;
    Ok((a, bus))
}
/// It fails, says who, and leaves everything as it was.
fn refused(a: &mut Studio, what: &str, f: impl FnOnce(&mut Studio) -> Result<()>) {
    let (was, steps) = (a.now.clone(), a.undo.len());
    let e = f(a).expect_err(what);
    let e = format!("{e:#}");
    assert!(e.contains("would feed back into itself: "), "{what}: {e}");
    assert!(e.contains("Kick") && e.contains(" → "), "{what}: {e}");
    let (now, was_s) = (&a.now.session, &was.session);
    assert!(now.routing == was_s.routing && now.folders == was_s.folders);
    let lanes = |s: &Session| s.tracks.iter().map(|t| t.lane.clone()).collect::<Vec<_>>();
    assert!(lanes(now) == lanes(was_s), "{what}");
    assert_eq!((a.now.id, a.undo.len()), (was.id, steps), "{what}");
    routing::check(&a.now.session).unwrap();
}

#[test]
fn a_ring_is_refused_however_it_is_made() -> Result<()> {
    let (mut a, bus) = studio()?;
    let drums = Tap::at(Key::Bus(bus));
    let kick = |s: &mut Session| s.tracks[0].lane.sound.clone();
    // An edit that makes no ring goes on working in between.
    let fine = |a: &mut Studio| -> Result<()> {
        let steps = a.undo.len();
        a.change(|s, _, _| {
            s.tracks[2].lane.volume *= 0.9;
            Ok(())
        })?;
        assert_eq!(a.undo.len(), steps + 1);
        Ok(())
    };
    // The device page: a source, a whole sound that is loaded.
    refused(&mut a, "a source", |a| {
        a.sound_apply(with(vec![listens(Fx::Expander, drums)]))
    });
    fine(&mut a)?;
    // Taps ahead of the fader and of the devices are no way round it.
    for (pre, first) in [(true, false), (true, true)] {
        let tap = drums.map(|t| Tap { pre, first, ..t });
        refused(&mut a, "ahead", |a| {
            a.sound_apply(with(vec![listens(Fx::Vocoder, tap)]))
        });
    }
    // A device that is off asks for nothing, until it is switched on.
    let mut m = listens(Fx::CompPlus, drums);
    m.on = false;
    a.sound_apply(with(vec![m]))?;
    refused(&mut a, "power", |a| {
        let mut p = kick(&mut a.now.session.clone());
        p.modules[0].on = true;
        a.sound_apply(p)
    });
    // So is one that hears itself, until its setting is turned.
    let mut m = listens(Fx::CompPlus, drums);
    let (at, on) = Fx::CompPlus.key_setting().unwrap();
    m.params[at] = 0.;
    a.sound_apply(with(vec![m]))?;
    refused(&mut a, "the setting", |a| {
        let mut p = kick(&mut a.now.session.clone());
        p.modules[0].params[at] = on;
        a.sound_apply(p)
    });
    refused(&mut a, "a controller", |a| {
        let id = a.now.session.tracks[0].lane.sound.modules[0].id;
        let base = a.now.clone();
        let param = Param::Module {
            module: id,
            kind: Fx::CompPlus,
            param: at as u8,
        };
        auto::write(&mut a.now.session, Owner::Track(0), &param, 1.)?;
        a.commit(base);
        a.rebuild()
    });
    // Its chain may be off as a whole.
    let mut p = with(vec![listens(Fx::CompPlus, drums)]);
    p.enabled = false;
    a.sound_apply(p.clone())?;
    refused(&mut a, "the chain", |a| {
        a.sound_apply(Patch { enabled: true, ..p })
    });
    a.sound_apply(Patch::default())?;

    // An output, a send, and both by way of another bus.
    let more = a.now.session.routing.add("Room")?;
    a.now.session.routing.buses[0].effects = with(vec![]);
    a.change(|s, _, _| {
        s.tracks[2].lane.sound = with(vec![listens(Fx::CompPlus, drums)]);
        Ok(())
    })?;
    let pad = |s: &Session| Tap::at(Key::Track(s.tracks[2].lane.routing.id));
    a.change(|s, _, _| {
        routing::track_key(s, 2)?;
        s.routing.buses[1].effects = with(vec![listens(Fx::CompPlus, pad(s))]);
        Ok(())
    })?;
    // Room hears Pad, which hears Drums, where Bass plays, which hears Kick.
    refused(&mut a, "a source of the first one", |a| {
        a.sound_apply(with(vec![listens(Fx::CompPlus, Tap::at(Key::Bus(more)))]))
    });
    a.change(|s, _, _| {
        let bus = &mut s.routing.buses[1];
        bus.sends.clear();
        Ok(())
    })?;
    let send = |bus| routing::Send {
        bus,
        level: 1.,
        pre: true,
    };
    // Kick hears Pad from here on, so that nothing of Kick may get to Pad.
    a.change(|s, _, _| {
        s.tracks[1].lane.sound = Patch::default();
        s.tracks[0].lane.sound = with(vec![listens(Fx::CompPlus, pad(s))]);
        Ok(())
    })?;
    refused(&mut a, "a send", |a| {
        a.change(|s, _, _| {
            s.tracks[0].lane.routing.sends.push(send(bus));
            Ok(())
        })
    });
    refused(&mut a, "an output", |a| {
        a.change(|s, _, _| {
            s.tracks[0].lane.routing.output = routing::Output::Bus(bus);
            Ok(())
        })
    });
    refused(&mut a, "the key of a channel", |a| {
        a.change(|s, _, _| {
            s.tracks[0].lane.routing.output = routing::Output::Bus(more);
            s.tracks[2].lane.routing.dynamics.key = Key::Bus(more);
            s.routing.buses[1].effects = Patch::default();
            Ok(())
        })
    });
    // A folder whose bus somebody hears. Kick may not move in.
    let folder = a.arrange_change("Folder", |s| {
        let to = Place {
            index: s.tracks.len(),
            folder: 0,
        };
        let id = s.add_folder("Rhythm", to)?;
        let bus = s.folder(id).unwrap().bus;
        s.tracks[2].lane.sound = with(vec![listens(Fx::CompPlus, Tap::at(Key::Bus(bus)))]);
        Ok(id)
    })?;
    refused(&mut a, "a folder", |a| {
        a.arrange_change("Move", |s| {
            let to = Place {
                index: s.tracks.len(),
                folder,
            };
            s.move_tracks(&[0], to).map(drop)
        })
    });
    fine(&mut a)?;
    // Each refusal left the steps before it, and they still go back.
    let steps = a.undo.len();
    for _ in 0..steps {
        a.action(Action::Undo)?;
        routing::check(&a.now.session)?;
    }
    assert!(a.undo.is_empty());
    Ok(())
}
