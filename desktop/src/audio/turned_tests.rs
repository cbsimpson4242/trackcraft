// SPDX-License-Identifier: GPL-3.0-or-later
//! What a hand turns while the song plays: faders, the one of the master too,
//! pan, mute, solo, sends and outputs. Each goes over in a moment, whoever has
//! the fader and however many threads there are, and then it is what an export
//! of the same song has.
use super::{
    edited_tests::{song, SONG},
    pool::Pool,
    reshape_tests::steepest,
    routing::{Output, Send},
    *,
};
use crate::session::Rate;

/// Blocks before the change and behind it.
const PARTS: usize = 12;
type Change = (&'static str, fn(&mut Session));

/// Two tones on tracks, in the master alone or by way of a bus with a send to
/// another one.
fn plain() -> Result<Session> {
    let mut s = song(Rate::FILE)?;
    for t in &mut s.tracks {
        t.lane.volume = 0.5;
    }
    Ok(s)
}
fn bused() -> Result<Session> {
    let mut s = plain()?;
    let (group, back) = (s.routing.add("Group")?, s.routing.add("Return")?);
    s.routing.add("Free")?;
    let own = &mut s.tracks[0].lane.routing;
    own.output = Output::Bus(group);
    own.sends = vec![Send { bus: back, level: 0.5, pre: false }];
    Ok(s)
}
pub(super) fn blocks(graph: &mut Graph, count: usize, out: &mut Vec<f32>) -> Result<()> {
    let mut buf = [[0.; 2]; BLOCK];
    for _ in 0..count {
        let n = graph.block(&mut buf)?;
        out.extend(buf[..n].iter().flatten());
    }
    Ok(())
}
/// Hand the song over to another graph, as playback does.
pub(super) fn hand_over(graph: &mut Graph, mut next: Graph, out: &mut Vec<f32>) -> Result<Graph> {
    let turning = next.marks.against(&graph.marks);
    let leaps = graph.finish(&mut next);
    if !turning.is_empty() || leaps {
        graph.veil(&turning, [1., 0.]);
        blocks(graph, 1, out)?;
    }
    let place = graph.cursor.position();
    next.adopt(graph);
    let found = next.cursor.seek(place);
    found.map_err(|_| anyhow!("Lost the place"))?;
    next.adopt_router(graph);
    next.inherit(graph);
    next.follow_strips(graph);
    next.follow_inserts(graph);
    next.veil(&turning, [0., 1.]);
    Ok(next)
}
/// Each of them, over and over on the same graphs: a change and its way back.
/// `live` is the way of the mixer, which needs no new graph.
fn without_a_click(s: &Session, changes: &[Change], live: bool) -> Result<()> {
    let own = steepest(&tests::excerpt(s, 70_003, 4000)?);
    for (name, change) in changes {
        let mut b = s.clone();
        change(&mut b);
        let own = own.max(steepest(&tests::excerpt(&b, 70_003, 4000)?));
        let mut heard: Vec<Vec<f32>> = vec![];
        for threads in [1, 2, 4] {
            let mut graph = Graph::new(s, 70_003, false)?;
            graph.pool = Pool::offline(threads);
            let mut out = vec![];
            blocks(&mut graph, PARTS, &mut out)?;
            for to in [&b, s] {
                let seam = out.len();
                if live {
                    graph.master = to.master;
                    for (i, t) in to.tracks.iter().enumerate() {
                        let l = &t.lane;
                        graph.set_controls(
                            i,
                            Controls { volume: l.volume, pan: l.pan, mute: l.mute, solo: l.solo },
                        );
                    }
                } else {
                    graph = hand_over(&mut graph, Graph::new(to, 0, false)?, &mut out)?;
                    graph.pool = Pool::offline(threads);
                }
                blocks(&mut graph, PARTS, &mut out)?;
                let step = steepest(&out[seam - 64..]);
                assert!(step < own * 1.6, "{name}: {} times as steep", step / own);
                // It is the other song from there on. A filter takes along what
                // it holds, which dies away.
                let filters = |s: &Session| !s.tracks[0].lane.chain.is_empty();
                let (early, near) = match filters(s) {
                    true => (PARTS, 1e-6),
                    false => (4, 0.),
                };
                // An echo that comes soon says again what was played before the
                // part that is compared.
                let echo = |d: &session::Device| d.enabled && d.fx == Fx::Delay && d.amount < 0.1;
                if to.tracks[0].lane.chain.iter().any(echo) {
                    continue;
                }
                let from = 70_003 + out.len() as u64 / 2 - (early * BLOCK) as u64;
                let whole = tests::excerpt(to, from, early * BLOCK)?;
                let last = out[..].iter().rev().zip(whole.iter().rev()).take(8 * BLOCK);
                let off = last.map(|(a, b)| (a - b).abs()).fold(0., f32::max);
                assert!(off <= near, "{name}, {threads} threads: {off} off");
            }
            heard.push(out);
        }
        assert!(heard[1..].iter().all(|o| *o == heard[0]), "{name} on several threads");
    }
    Ok(())
}

const STRIPS: [Change; 7] = [
    ("master down", |s| s.master = 0.2),
    ("fader down", |s| s.tracks[0].lane.volume = 0.1),
    ("fader to nothing", |s| s.tracks[0].lane.volume = 0.),
    ("pan to one side", |s| s.tracks[0].lane.pan = -1.),
    ("mute", |s| s.tracks[0].lane.mute = true),
    ("solo of this one", |s| s.tracks[0].lane.solo = true),
    ("solo of another", |s| s.tracks[1].lane.solo = true),
];
const WAYS: [Change; 12] = [
    ("bus down", |s| s.routing.buses[0].gain = 0.2),
    ("bus muted", |s| s.routing.buses[0].mute = true),
    ("bus soloed", |s| s.routing.buses[1].solo = true),
    ("send up", |s| s.tracks[0].lane.routing.sends[0].level = 1.5),
    ("send taken away", |s| s.tracks[0].lane.routing.sends.clear()),
    ("another send", |s| {
        let bus = s.routing.buses[2].id;
        s.tracks[0].lane.routing.sends.push(Send { bus, level: 1., pre: false });
    }),
    ("a send ahead of the fader", |s| {
        let bus = s.routing.buses[2].id;
        s.tracks[1].lane.routing.sends.push(Send { bus, level: 1., pre: true });
    }),
    ("to the master", |s| s.tracks[0].lane.routing.output = Output::Master),
    ("to nowhere", |s| s.tracks[1].lane.routing.output = Output::Off),
    ("bus to another bus", |s| {
        s.routing.buses[0].output = Output::Bus(s.routing.buses[2].id);
    }),
    ("bus gone", |s| {
        let id = s.routing.buses[1].id;
        s.routing.buses.remove(1);
        s.tracks[0].lane.routing.sends.retain(|x| x.bus != id);
    }),
    ("all buses gone", |s| {
        s.routing.buses.clear();
        s.tracks[0].lane.routing.output = Output::Master;
        s.tracks[0].lane.routing.sends.clear();
    }),
];

/// Of a track that has a filter which is on, and a drive and an echo that are
/// not.
const INSERTS: [Change; 8] = [
    ("filter off", |s| s.tracks[0].lane.chain[0].enabled = false),
    ("filter opened", |s| s.tracks[0].lane.chain[0].amount = 5_000.),
    ("drive on", |s| s.tracks[0].lane.chain[1].enabled = true),
    ("echo on", |s| s.tracks[0].lane.chain[2].enabled = true),
    ("an echo that comes soon", |s| {
        let d = &mut s.tracks[0].lane.chain[2];
        (d.enabled, d.amount) = (true, 0.07);
    }),
    ("the other way round", |s| {
        s.tracks[0].lane.chain[1].enabled = true;
        s.tracks[0].lane.chain.swap(0, 1);
    }),
    ("all of them gone", |s| s.tracks[0].lane.chain.clear()),
    ("the quick one", |s| s.tracks[0].lane.fx = Fx::Drive),
];

#[test]
fn inserts_come_and_go_without_a_click() -> Result<()> {
    let mut s = plain()?;
    s.tracks[0].lane.chain = [Fx::Filter, Fx::Drive, Fx::Delay].map(session::Device::new).into();
    for (d, on) in s.tracks[0].lane.chain.iter_mut().zip([true, false, false]) {
        d.enabled = on;
    }
    s.tracks[0].lane.chain[0].amount = 300.;
    without_a_click(&s, &INSERTS, false)
}
#[test]
fn strips_are_turned_without_a_click() -> Result<()> {
    assert!(SONG > 100_000);
    for live in [true, false] {
        without_a_click(&plain()?, &STRIPS, live)?;
        without_a_click(&bused()?, &STRIPS, live)?;
    }
    Ok(())
}
#[test]
fn sends_and_outputs_change_without_a_click() -> Result<()> {
    without_a_click(&bused()?, &WAYS, false)
}
