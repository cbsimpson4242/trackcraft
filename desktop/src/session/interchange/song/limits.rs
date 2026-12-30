// SPDX-License-Identifier: GPL-3.0-or-later
//! What does not fit into a project is left out, and the report says so.
use super::*;

fn lost(report: &Report, text: &str) -> bool {
    report.0.contains(&(Fate::Dropped, text.into()))
}
fn build(song: Song) -> Result<(Session, Report)> {
    let mut report = Report::default();
    let mut fetch = |_: &str| anyhow::bail!("There is no audio");
    let s = Builder {
        fetch: &mut fetch,
        progress: &Progress::default(),
        report: &mut report,
        pieces: 0,
    }
    .build(song)?;
    Ok((s, report))
}

#[test]
fn what_is_left_out_of_a_long_list_is_told() -> Result<()> {
    let song = |count: usize| Song {
        meter: (0..count).map(|i| (i as f64 * 4., 4, 4)).collect(),
        keys: (0..count).map(|i| (i as f64 * 4., None)).collect(),
        breaks: (0..count).map(|i| i as f64 * 4.).collect(),
        ..Song::default()
    };
    let all = ["Time signatures", "Bar lines", "Key changes"];
    let all = all.map(|x| format!("{x} after the first {MAX_EVENTS}"));
    for (count, told) in [(MAX_EVENTS, false), (MAX_EVENTS + 1, true)] {
        let mut report = Report::default();
        settle(&mut Session::default(), &song(count), &mut report)?;
        for text in &all {
            assert_eq!(lost(&report, text), told, "{count} {text}");
        }
    }
    Ok(())
}
#[test]
fn scenes_beyond_the_limit_are_told() -> Result<()> {
    let tone = Tone {
        at: 0.,
        len: 1.,
        key: 60,
        velocity: 100,
        channel: 0,
        expression: Default::default(),
        ops: Default::default(),
    };
    let notes = Body::Notes(Arc::new(vec![tone]));
    let song = |scenes: usize| Song {
        strips: vec![Strip {
            clips: vec![Piece::new(0., 4., notes.clone())],
            ..Strip::new("Keys")
        }],
        scenes: (0..scenes)
            .map(|i| Scene {
                name: format!("Scene {}", i + 1),
                ..Scene::default()
            })
            .collect(),
        ..Song::default()
    };
    let most = launcher::MAX_SCENES;
    let text = format!("Scenes after the first {most}");
    let (s, report) = build(song(most))?;
    assert_eq!(s.launcher.scenes.len(), most);
    assert!(!lost(&report, &text));
    let (s, report) = build(song(most + 1))?;
    assert_eq!(s.launcher.scenes.len(), most);
    assert!(lost(&report, &text));
    Ok(())
}
/// A report has room for so many lines. It says so when there were more.
#[test]
fn a_report_that_is_full_says_so() {
    for (count, over) in [(200, 0), (203, 3)] {
        let mut report = Report::default();
        (0..count).for_each(|i| report.lost(format!("Thing {i}")));
        // What was said already takes no room.
        report.lost("Thing 0");
        report.sort();
        assert_eq!(report.0.len(), 200 + usize::from(over > 0));
        let text = format!("{over} more things that this report has no room for");
        assert_eq!(lost(&report, &text), over > 0);
    }
}
