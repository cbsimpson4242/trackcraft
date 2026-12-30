// SPDX-License-Identifier: GPL-3.0-or-later
//! Plug-ins that hear and give more than their chain, and the ports of the
//! clock, in the list of what is in use.
use super::*;
use crate::{
    audio::plugins::{studio_tests::studio as plugin, tests::setup},
    studio::hosted::tests::project,
};

fn rows(a: &Studio, group: &str) -> Vec<(String, String)> {
    let all = a.wires_tools().into_iter().filter(|t| t.group == group);
    all.map(|t| (t.label, t.value)).collect()
}
fn press(a: &mut Studio, group: &str, name: &str, d: i32) -> Result<()> {
    a.refresh_tools(900.);
    let mut all = a.panel.tools.iter();
    let at = all.position(|t| t.group == group && t.label == name);
    a.adjust(at.with_context(|| format!("no {group} {name}"))?, d)
}

#[test]
fn plugins_that_hear_and_give_more_are_listed_with_where() -> Result<()> {
    let _dir = setup();
    let mut a = project(&["listen"])?;
    a.open_face(Face::Used)?;
    assert_eq!(rows(&a, PLUGINS), [("None".to_string(), "–".to_string())]);
    press(&mut a, PLUGINS, "None", 1)?;
    // An instrument with further outputs on the second track, which the
    // effect on the first one listens to.
    let own = auto::Owner::Track(1);
    a.now.session.tracks[1] = session::synth(120, vec![(4, 40, 100)], session::Voice::Sine, 0)?;
    a.plugin_place(own, plugin("multi"), false)?;
    let names = [0, 1].map(|i| a.now.session.tracks[i].lane.name.clone());
    a.now.session.spread_outputs(1)?;
    let key = audio::routing::track_key(&mut a.now.session, 1)?;
    let (seat, ..) = a.now.session.seats()[0];
    a.now.session.plugin_mut(seat).context("no plug-in")?.key = Some(audio::plugins::Tap {
        key,
        pre: true,
        first: false,
    });
    a.rebuild()?;
    a.open_face(Face::Used)?;
    let all = rows(&a, PLUGINS);
    let outs = a.now.session.outs_of(1);
    assert!(outs > 0);
    assert_eq!(all.len(), 1 + outs, "{all:?}");
    assert!(all[0].0.starts_with(&names[0]) && all[0].0.ends_with(": side input"), "{all:?}");
    assert_eq!(all[0].1, format!("Hears {} before its fader", names[1]));
    let further = &a.now.session.tracks[2].lane.name;
    assert!(all[1].0.starts_with(&names[1]), "{all:?}");
    assert_eq!(all[1].1, format!("Heard on {further}"));
    // A row leads to the plug-in, or to the track that has the output.
    press(&mut a, PLUGINS, &all[1].0, 1)?;
    assert_eq!(a.now.track, 2);
    a.open_face(Face::Used)?;
    press(&mut a, PLUGINS, &all[0].0, 1)?;
    assert_eq!(a.now.track, 0);
    assert!(a.status.contains("Hears"), "{}", a.status);
    // The other button takes the side input away. An output has its track.
    a.open_face(Face::Used)?;
    assert!(press(&mut a, PLUGINS, &all[1].0, -1).is_err());
    press(&mut a, PLUGINS, &all[0].0, -1)?;
    assert_eq!(rows(&a, PLUGINS).len(), outs);
    a.action(Action::Undo)?;
    a.open_face(Face::Used)?;
    assert_eq!(rows(&a, PLUGINS), all);
    // What is switched off uses nothing.
    a.now.session.tracks[0].lane.sound.enabled = false;
    assert_eq!(rows(&a, PLUGINS).len(), outs);
    Ok(())
}

#[test]
fn the_ports_of_the_clock_are_listed_and_lead_to_the_sync_page() -> Result<()> {
    let mut r = control::tests::Rig::new(
        Studio::new(None)?,
        &[("drums", "Drums"), ("tape", "Tape"), ("keys", "Keys")],
    )?;
    r.tick()?;
    r.tick()?;
    r.a.open_face(Face::Used)?;
    assert_eq!(rows(&r.a, PORTS), [("None".to_string(), "–".to_string())]);
    r.control.ports.setup_mut("drums").roles.clock_out = true;
    r.control.ports.setup_mut("tape").roles.clock_in = true;
    let ways = r.sync.prefs.ports.entry("drums".into()).or_default();
    (ways.to.clock, ways.to.transport, ways.to.code) = (true, true, false);
    let all = rows(&r.a, PORTS);
    assert_eq!(all[0], ("Drums".into(), "Sent: clock, start and stop".into()));
    assert!(all[1].0 == "Tape" && all[1].1.starts_with("Followed: "), "{all:?}");
    assert_eq!(all.len(), 2);
    // Nothing is chosen from here, but the page that does so is opened.
    assert!(press(&mut r.a, PORTS, "Drums", -1).is_err());
    press(&mut r.a, PORTS, "Tape", 1)?;
    assert_eq!(r.sheet(), Some(controls::Sheet::SyncMidi));
    r.a.refresh_tools(900.);
    let shown = |r: &Studio, name: &str| {
        let found = r.panel.tools.iter().find(|t| t.label == name);
        found.map(|t| t.value.clone()).unwrap_or_default()
    };
    assert_eq!(shown(&r.a, "For port"), "Tape");
    assert_eq!(shown(&r.a, "Direction"), "Following");
    Ok(())
}
