// SPDX-License-Identifier: GPL-3.0-or-later
//! What goes out by which gesture, without a display: the orders that a display
//! system would get, the news that it would tell, and the files.
use super::super::{
    outgoing::page::Row as Line,
    shell_tests::{self, at, click, find, key, middle, see, steps},
};
use super::*;
use session::{
    create, sequence_track,
    takes::{Pass, Take},
    Clip, Sequence, Track,
};

const LEN: u64 = 96_000;
fn ramp(i: u64) -> [f32; 2] {
    [(i + 1) as f32 / 1e6, -((i + 1) as f32) / 2e6]
}
/// A track of which each frame says which one it is.
fn voice(name: &str) -> Track {
    let track = create(name.into(), |w| {
        (0..LEN).try_for_each(|i| ramp(i).iter().try_for_each(|x| Ok(w.write_sample(*x)?)))
    });
    track.unwrap()
}
/// Two clips of audio on one track and one on another, and a track of notes.
fn project() -> Session {
    let (mut a, b) = (voice("Voice"), voice("Room"));
    let clip = |start, offset, len| Clip {
        start,
        offset,
        len,
        ..Clip::default()
    };
    a.lane.clips = vec![clip(0, 1_000, 30_000), clip(40_000, 50_000, 20_000)];
    a.lane.clips[0].fade_in = Some((1_000, 5_800));
    a.lane.slots = Some(vec![Some(clip(0, 7_000, 9_000)), None]);
    let mut seq = Sequence::new(120, 4);
    seq.notes = vec![session::Note {
        tick: 0,
        key: 60,
        len: 480,
        velocity: 100,
        expression: Default::default(),
        ops: Default::default(),
    }];
    let keys = sequence_track("Keys".into(), seq, session::Voice::Saw, 0, &[]).unwrap();
    Session {
        tracks: vec![a, b, keys],
        bpm: 120.into(),
        master: 1.,
        ..Session::default()
    }
}
fn open(dir: &Path) -> Studio {
    let mut a = Studio::from_session(project(), "Song".into());
    a.load_outgoing(Some(dir.join("cache")));
    a.arrange.focus = true;
    see(&mut a);
    a
}
fn orders(a: &mut Studio) -> Vec<Order> {
    std::iter::from_fn(|| a.out_order()).collect()
}
/// Wait for the files, and return what is to be done then.
fn finish(a: &mut Studio) -> Vec<Order> {
    let began = Instant::now();
    while a.out.busy() {
        assert!(began.elapsed().as_secs() < 30, "the files never come");
        std::thread::sleep(std::time::Duration::from_millis(1));
        let _ = a.tick().map_err(|e| a.status = format!("{e:#}").into());
    }
    orders(a)
}
fn files(all: &[Order]) -> Vec<PathBuf> {
    let found = all.iter().find_map(|o| match o {
        Order::Files(f) | Order::Copy(f) => Some(f.clone()),
        _ => None,
    });
    found.unwrap_or_else(|| panic!("no files in {all:?}"))
}
fn copied(a: &mut Studio, row: Line) -> Result<Vec<PathBuf>> {
    let what = a.row_freight(row);
    a.out_copy(what)?;
    let all = finish(a);
    ensure!(matches!(all[..], [Order::Copy(_)]), "{}", a.status);
    let n = files(&all).len();
    a.out_copied(true, n);
    Ok(files(&all))
}
/// Read by a reader that knows nothing of the program.
fn heard(path: &Path) -> Vec<[f32; 2]> {
    let wav = hound::WavReader::open(path).unwrap();
    let all: Vec<f32> = wav.into_samples().map(|x| x.unwrap()).collect();
    all.as_chunks::<2>().0.to_vec()
}
fn part(from: u64, to: u64) -> Vec<[f32; 2]> {
    (from..to).map(ramp).collect()
}
fn names(files: &[PathBuf]) -> Vec<&str> {
    files
        .iter()
        .map(|f| f.file_name().unwrap().to_str().unwrap())
        .collect()
}
fn whole(s: &Session) -> Vec<u8> {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("a.tcs");
    s.save(&p, false).unwrap();
    std::fs::read(p).unwrap()
}
fn begins(all: &[Order]) -> (String, usize, Sort, bool) {
    let found = all.iter().find_map(|o| match o {
        Order::Begin {
            name,
            count,
            sort,
            held,
        } => Some((name.clone(), *count, *sort, *held)),
        _ => None,
    });
    found.unwrap_or_else(|| panic!("nothing goes out in {all:?}"))
}
/// Press here and move there, as the main loop does.
fn pull(a: &mut Studio, from: (f32, f32), to: (f32, f32)) -> Result<()> {
    let id = a.window_focus();
    a.window_press(from.0, from.1)?;
    for k in 1..=4 {
        let t = k as f32 / 4.;
        a.window_motion(
            id,
            from.0 + (to.0 - from.0) * t,
            from.1 + (to.1 - from.1) * t,
        );
        a.out_follow(false);
    }
    Ok(())
}

#[test]
fn every_row_of_the_page_goes_out_as_what_it_says() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = open(dir.path());
    let (before, n) = (whole(&a.now.session), steps(&a));
    // Clips, one file each.
    a.arrange.clips = vec![(0, 0), (0, 1)];
    let all = copied(&mut a, Line::Clips)?;
    assert_eq!(all.len(), 2);
    assert!(heard(&all[0]) == part(1_000, 31_000), "without the fade");
    assert!(heard(&all[1]) == part(50_000, 70_000));
    assert!(
        a.status.contains("2 files on the clipboard"),
        "{}",
        a.status
    );
    // With the fade.
    a.out_audio();
    let all = copied(&mut a, Line::Clips)?;
    let got = heard(&all[0]);
    assert!(got[0][0].abs() < 1e-6 && got[20_000] == ramp(21_000));
    a.out_audio();
    // Tracks, with the silence between.
    a.now.track = 0;
    a.arrange.tracks = vec![0, 1];
    let all = copied(&mut a, Line::Tracks)?;
    let got = heard(&all[0]);
    assert!(all.len() == 2 && got.len() == 60_000);
    // Put together they have their fades in any case.
    assert!(got[0][0].abs() < 1e-6 && got[4_800..30_000] == part(5_800, 31_000));
    assert!(got[40_000..] == part(50_000, 70_000));
    assert!(got[30_000..40_000].iter().all(|x| *x == [0.; 2]));
    assert!(heard(&all[1]) == part(0, LEN));
    // The loop of the chosen tracks.
    a.arrange.cycle = Some((10_000, 45_000));
    let all = copied(&mut a, Line::Loop)?;
    let got = heard(&all[0]);
    assert!(all.len() == 2 && got.len() == 35_000);
    assert!(got[..20_000] == part(11_000, 31_000) && got[30_000..] == part(50_000, 55_000));
    assert!(heard(&all[1]) == part(10_000, 45_000));
    // Notes.
    a.pick_tracks(vec![2]);
    a.now.track = 2;
    let all = copied(&mut a, Line::Tracks)?;
    assert_eq!(names(&all), ["Song - Keys.mid"]);
    let bytes = std::fs::read(&all[0])?;
    let smf = midly::Smf::parse(&bytes)?;
    let on = |e: &&midly::TrackEvent| {
        let midly::TrackEventKind::Midi { message, .. } = e.kind else {
            return false;
        };
        matches!(message, midly::MidiMessage::NoteOn { vel, .. } if vel > 0)
    };
    assert_eq!(smf.tracks.iter().flatten().filter(on).count(), 1);
    // A preset, as the browser reads it.
    let all = copied(&mut a, Line::Preset)?;
    session::preset::Preset::read(&all[0])?;
    // An export, as it is, from where it is.
    let made = dir.path().join("mix.wav");
    std::fs::write(&made, "a mix")?;
    assert!(copied(&mut a, Line::Made(0)).is_err());
    a.out_made([made.clone()]);
    assert_eq!(copied(&mut a, Line::Made(0))?, [made]);
    // Nothing of it was a change.
    assert!(whole(&a.now.session) == before);
    assert_eq!(steps(&a), n);
    Ok(())
}
/// What a clip holds says what its file is, and a track with both kinds gives
/// one of each, which are as long as each other.
#[test]
fn a_track_with_notes_and_audio_gives_a_file_of_each() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = open(dir.path());
    let voice = a.now.session.tracks[0].clone();
    let bpm = a.now.session.pace();
    a.now.session.tracks[2].join_kinds(voice, bpm)?;
    a.pick_tracks(vec![2]);
    a.now.track = 2;
    let endings = |all: &[PathBuf]| -> Vec<String> {
        let one = |p: &PathBuf| p.extension().unwrap().to_string_lossy().into_owned();
        all.iter().map(one).collect()
    };
    let t = a.now.session.tracks[2].clone();
    a.arrange.clips = (0..t.lane.clips.len()).map(|j| (2, j)).collect();
    let all = copied(&mut a, Line::Clips)?;
    let want = |c| match t.keys(c) {
        true => "mid",
        false => "wav",
    };
    let want: Vec<&str> = t.lane.clips.iter().map(want).collect();
    assert_eq!(endings(&all), want);
    assert!(want.contains(&"mid") && want.contains(&"wav"));
    let all = copied(&mut a, Line::Tracks)?;
    assert_eq!(endings(&all), ["mid", "wav"]);
    assert!(names(&all).iter().all(|n| n.starts_with("Song - Keys")));
    let from = t.lane.clips.iter().map(|c| c.start).min().unwrap();
    let to = t.lane.clips.iter().map(session::Clip::end).max().unwrap();
    assert_eq!(heard(&all[1]).len() as u64, to - from);
    // Of a loop with one kind in it there is one file.
    let own = &mut a.now.session.tracks[2].lane.clips;
    own.iter_mut().filter(|c| t.keys(c)).for_each(|c| c.len = 24_000);
    a.arrange.cycle = Some((24_000, 60_000));
    assert_eq!(endings(&copied(&mut a, Line::Loop)?), ["wav"]);
    a.window_release()?;
    Ok(())
}
#[test]
fn what_note_plugins_do_is_missed_aloud() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = open(dir.path());
    let plugin = crate::audio::plugins::Plugin::received(
        dir.path().join("octave.clap"),
        "org.example.octave".into(),
        "Octave".into(),
        vec![],
        &[],
        true,
    )?;
    let player = session::hosted::Player {
        plugin,
        on: true,
        off: false,
    };
    a.now.session.tracks[2].lane.players.push(player);
    for row in [Line::Clips, Line::Tracks] {
        for (track, played, told) in [(2, false, false), (2, true, true), (0, true, false)] {
            a.now.track = track;
            a.arrange.tracks = vec![track];
            a.arrange.clips = vec![(track, 0)];
            a.shelf.settings.outgoing.effects = played;
            copied(&mut a, row)?;
            let says = a.status.contains("note plug-ins");
            assert_eq!(says, told, "{track} {played}: {}", a.status);
        }
    }
    Ok(())
}
#[test]
fn a_take_and_a_file_of_the_browser() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = open(dir.path());
    assert!(copied(&mut a, Line::Take).is_err(), "no takes yet");
    let s = &mut a.now.session;
    s.tracks[1].lane.clips = vec![Clip::blank()];
    for x in [0.25f32, 0.5] {
        let from = s.tracks[1].append_audio(9_000, |_, out| {
            out.fill(x);
            Ok(())
        })?;
        let take = Take {
            from: Some(from),
            ..Take::default()
        };
        let pass = Pass {
            start: 4_000,
            len: 9_000,
            take,
            over: false,
        };
        s.lay_passes(1, &[pass])?;
    }
    (a.now.track, a.now.clip) = (1, 0);
    a.arrange.clips = vec![(1, 0)];
    see(&mut a);
    a.lanes_toggle()?;
    for (k, x) in [0.25f32, 0.5].into_iter().enumerate() {
        a.arrange.lanes_of.take = k;
        let all = copied(&mut a, Line::Take)?;
        assert!(heard(&all[0]) == vec![[x; 2]; 9_000], "take {k}");
        // The take lanes have the keys, so this is what a copy means.
        let all = a.focus_out()?;
        assert!(matches!(all.items[..], [Item::Piece(Piece::Take(1, _, t))] if t == k));
    }
    // A file is its own, wherever it lies.
    std::fs::copy(
        &a.now.session.tracks[0].media.path,
        dir.path().join("beat.wav"),
    )?;
    let one = Freight::file(dir.path().join("beat.wav"));
    assert_eq!((one.name.as_str(), one.sort), ("beat.wav", Sort::Sound));
    a.out_copy(Ok(one))?;
    assert_eq!(files(&finish(&mut a)), [dir.path().join("beat.wav")]);
    Ok(())
}
#[test]
fn a_clip_goes_out_at_the_edge_and_lies_where_it_was() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = open(dir.path());
    let (before, n) = (whole(&a.now.session), steps(&a));
    let from = at(&a, 10_000, 0);
    let away = (from.0 + 150., from.1);
    pull(&mut a, from, away)?;
    assert_eq!(orders(&mut a), [Order::Watch], "inside nothing is written");
    assert!(!a.out.busy() && whole(&a.now.session) != before);
    // Outside.
    a.out_news(News::Left);
    assert!(a.out_away() && whole(&a.now.session) == before);
    let all = orders(&mut a);
    assert_eq!(begins(&all), ("Voice".into(), 1, Sort::Sound, false));
    let all = files(&finish(&mut a));
    assert!(heard(&all[0]) == part(1_000, 31_000));
    // Inside once more it is moved as before, and outside again it is the same.
    a.out_news(News::Back(None));
    a.window_motion(a.window_focus(), away.0, away.1);
    a.out_follow(false);
    assert!(whole(&a.now.session) != before);
    a.out_news(News::Left);
    assert!(whole(&a.now.session) == before);
    assert!(orders(&mut a).is_empty(), "nobody has to be told twice");
    // Let go outside, and taken a little later.
    a.out_alone();
    a.out_news(News::End(End::Taken));
    assert_eq!(a.status, "Handed over 1 file");
    assert!(whole(&a.now.session) == before && steps(&a) == n);
    assert_eq!(orders(&mut a), [Order::Idle]);
    assert!(!a.out_holds() && a.drag.is_none());
    // The next drag is one inside of the program, as ever.
    see(&mut a);
    pull(&mut a, from, away)?;
    a.window_release()?;
    a.out_home();
    assert!(whole(&a.now.session) != before);
    assert_eq!(steps(&a), n + 1);
    assert_eq!(orders(&mut a), [Order::Watch, Order::Idle]);
    Ok(())
}
#[test]
fn the_view_does_not_stay_scrolled_after_the_way_out() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = open(dir.path());
    let from = at(&a, 10_000, 0);
    let first = a.now.session.tracks[0].lane.clips[0].start;
    let view = (a.start, a.first);
    let field = a.field().unwrap();
    let edge = (field.x + field.w - 2., from.1);
    let scroll = |a: &mut Studio| {
        let began = Instant::now();
        while a.start < view.0 + a.span / 10 {
            assert!(began.elapsed().as_secs() < 20, "it does not scroll");
            a.arrange_tick();
        }
    };
    pull(&mut a, from, edge)?;
    scroll(&mut a);
    a.out_news(News::Left);
    assert_eq!((a.start, a.first), view);
    // Back inside the clip lies below the pointer, wherever it was before.
    let by = 80.;
    a.out_news(News::Back(None));
    a.window_motion(a.window_focus(), from.0 + by, from.1);
    a.arrange_tick();
    a.window_release()?;
    a.out_home();
    let moved = a.now.session.tracks[0].lane.clips[0].start - first;
    let want = by as f64 * a.span as f64 / field.w as f64;
    let step = a.span as f64 / 40.;
    assert!((moved as f64 - want).abs() < step, "{moved} for {want}");
    // The same if it never comes back.
    a.action(Action::Undo)?;
    see(&mut a);
    let view = (a.start, a.first);
    let from = at(&a, 10_000, 0);
    pull(&mut a, from, edge)?;
    scroll(&mut a);
    a.out_news(News::Left);
    a.out_news(News::End(End::Refused));
    assert_eq!((a.start, a.first), view);
    Ok(())
}
#[test]
fn every_end_of_a_drag_leaves_the_project_alone_and_says_why() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = open(dir.path());
    let (before, n) = (whole(&a.now.session), steps(&a));
    let from = at(&a, 10_000, 0);
    for (end, say) in [
        (End::Refused, "takes files"),
        (End::Cancelled, "Cancelled"),
        (End::Vanished, "went away"),
        (End::Silent, "no answer"),
        (End::Failed, "display system"),
    ] {
        for up in [true, false] {
            see(&mut a);
            pull(&mut a, from, (from.0 + 90., from.1))?;
            a.out_news(News::Left);
            if up {
                a.out_alone();
            }
            // The files are still on their way for some of them.
            assert!(!a.out_news(News::End(end.clone())));
            assert!(a.status.contains(say), "{end:?}: {}", a.status);
            assert!(whole(&a.now.session) == before && steps(&a) == n, "{end:?}");
            assert!(!a.out_holds() && a.drag.is_none());
            let status = a.status.clone();
            finish(&mut a);
            assert_eq!(a.status, status, "a file that nobody wants says nothing");
        }
    }
    Ok(())
}
#[test]
fn escape_and_the_keys_that_take_it_out_at_once() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = open(dir.path());
    let before = whole(&a.now.session);
    let from = at(&a, 10_000, 0);
    let to = (from.0 + 90., from.1);
    pull(&mut a, from, to)?;
    // Inside, Escape is what it was.
    assert!(!a.out_escape());
    shell_tests::hold(&mut a, "Ctrl Alt");
    a.window_motion(a.window_focus(), to.0 + 5., to.1);
    a.out_follow(false);
    assert!(begins(&orders(&mut a)).3, "it stays out over the windows");
    assert!(a.out_away() && whole(&a.now.session) == before);
    shell_tests::hold(&mut a, "");
    let escape = keymap::Chord::parse("Esc").unwrap();
    a.window_key(escape, false)?;
    let all = finish(&mut a);
    assert!(all.contains(&Order::Cancel), "{all:?}");
    a.out_news(News::End(End::Cancelled));
    assert!(a.drag.is_none() && whole(&a.now.session) == before);
    // The display system may be first. The same key does nothing else then.
    let focus = a.arrange.clips.clone();
    a.window_key(escape, false)?;
    assert_eq!(a.arrange.clips, focus);
    // With Shift as well these keys mean something else.
    see(&mut a);
    orders(&mut a);
    pull(&mut a, from, to)?;
    shell_tests::hold(&mut a, "Ctrl Alt Shift");
    a.out_follow(false);
    assert_eq!(orders(&mut a), [Order::Watch]);
    a.window_release()?;
    Ok(())
}
#[test]
fn heads_of_tracks_slots_scenes_and_rows_go_out() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = open(dir.path());
    let before = whole(&a.now.session);
    let go = |a: &mut Studio, action: Action| -> Result<Vec<PathBuf>> {
        see(a);
        orders(a);
        let from = middle(find(a, action));
        pull(a, from, (from.0 + 3., from.1 + 40.))?;
        a.out_news(News::Left);
        begins(&orders(a));
        let all = files(&finish(a));
        a.out_alone();
        a.out_news(News::End(End::Taken));
        assert!(!a.arrange.carries_row() && a.live.grab.is_none() && a.out.press.is_none());
        Ok(all)
    };
    let all = go(&mut a, Select(0))?;
    assert_eq!(names(&all), ["Song - Voice.wav"]);
    assert_eq!(heard(&all[0]).len(), 60_000);
    // Rows of the page. They are clicked as well.
    a.open_outgoing()?;
    let k = Line::FIRST.iter().position(|r| *r == Line::Tracks).unwrap();
    assert_eq!(go(&mut a, Action::Tool(k))?, all);
    click(&mut a, Action::Tool(k))?;
    assert_eq!(files(&finish(&mut a)), all);
    // The launcher.
    a.perform(commands::index("go.launcher"))?;
    let all = go(&mut a, Action::Grid(launch::Part::Cell(0, 0)))?;
    assert!(heard(&all[0]) == part(7_000, 16_000));
    let scene = go(&mut a, Action::Grid(launch::Part::Scene(0)))?;
    assert_eq!((scene.len(), &scene[0]), (3, &all[0]), "one for each track");
    assert!(whole(&a.now.session) == before);
    // An empty slot is nothing that could go out.
    see(&mut a);
    orders(&mut a);
    let from = middle(find(&a, Action::Grid(launch::Part::Cell(0, 1))));
    pull(&mut a, from, (from.0, from.1 + 40.))?;
    a.out_news(News::Left);
    let all = orders(&mut a);
    assert!(
        !all.iter().any(|o| matches!(o, Order::Begin { .. })),
        "{all:?}"
    );
    a.window_release()?;
    Ok(())
}
#[test]
fn a_saved_project_has_a_folder_beside_it() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = open(dir.path());
    a.arrange.clips = vec![(0, 0)];
    let first = copied(&mut a, Line::Clips)?;
    let cache = dir.path().join("cache/trackcraft/dragged-out");
    assert_eq!(first[0].parent(), Some(cache.as_path()));
    a.file = Some(dir.path().join("Album.tcs"));
    let own = dir.path().join("Album dragged out");
    let second = copied(&mut a, Line::Clips)?;
    assert_eq!(second[0].parent(), Some(own.as_path()));
    assert_eq!(copied(&mut a, Line::Clips)?, second, "the same file again");
    // Names of one's own, and none that make no sense.
    assert!(a.out_names_set("{nonsense}").is_err());
    a.out_names_set("{marker} of {project}")?;
    assert_eq!(names(&copied(&mut a, Line::Clips)?), ["Voice of Song.wav"]);
    a.out_names_set(folder::USUAL)?;
    assert_eq!(a.wishes(), &Wishes::default());
    // Both folders are counted, and emptied by the second press.
    a.open_outgoing()?;
    finish(&mut a);
    let value = |a: &Studio, label: &str| {
        let all = a.outgoing_tools();
        all.into_iter().find(|t| t.label == label).unwrap().value
    };
    assert!(value(&a, "Open folder").starts_with("3 files"));
    a.out_empty()?;
    finish(&mut a);
    assert!(own.is_dir() && value(&a, "Empty") == "Sure?");
    a.out_empty()?;
    finish(&mut a);
    assert_eq!(a.status, "Deleted 3 files");
    assert!(!own.exists() && !cache.exists());
    assert_eq!(value(&a, "Open folder"), "Empty");
    assert!(a.out_folder().is_err());
    Ok(())
}
#[test]
fn the_limit_deletes_the_oldest_and_never_what_was_just_handed_over() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = open(dir.path());
    a.shelf.settings.outgoing.limit = 1;
    // Each clip has more than half of a megabyte.
    a.now.session.tracks[0].lane.clips[0].len = 80_000;
    a.now.session.tracks[0].lane.clips[1].offset = 5_000;
    a.now.session.tracks[0].lane.clips[1].len = 81_000;
    a.arrange.clips = vec![(0, 0)];
    let one = copied(&mut a, Line::Clips)?;
    a.arrange.clips = vec![(0, 1)];
    let two = copied(&mut a, Line::Clips)?;
    // What lies on the clipboard is safe until something else does.
    a.arrange.clips = vec![(1, 0)];
    let three = copied(&mut a, Line::Clips)?;
    assert_eq!(
        [&one[0], &two[0], &three[0]].map(|f| f.is_file()),
        [false, true, true]
    );
    // The choices go round, and come to none.
    let mut seen = vec![];
    for _ in 0..7 {
        a.out_limit(1);
        seen.push(a.wishes().limit);
    }
    seen.sort_unstable();
    assert_eq!(seen, [0, 250, 500, 1_000, 2_000, 5_000, 10_000]);
    Ok(())
}
#[test]
fn what_cannot_be_written_is_said_and_the_others_go_out() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = open(dir.path());
    let there = dir.path().join("there.wav");
    std::fs::write(&there, "x")?;
    let mut some = Freight::file(there.clone());
    some.items.push(Item::File(dir.path().join("gone.wav")));
    a.out_copy(Ok(some.clone()))?;
    assert_eq!(files(&finish(&mut a)), [there]);
    a.out_copied(true, 1);
    assert!(
        a.status.contains("1 of 2 files could not be written"),
        "{}",
        a.status
    );
    some.items.remove(0);
    a.out_copy(Ok(some))?;
    assert!(finish(&mut a).is_empty());
    assert!(a.status.contains("gone.wav is not there"), "{}", a.status);
    // Without a folder a drag ends, and says so once.
    a.load_outgoing(None);
    let from = at(&a, 10_000, 0);
    pull(&mut a, from, (from.0 + 90., from.1))?;
    a.out_news(News::Left);
    assert!(finish(&mut a).contains(&Order::Failed));
    let why = a.status.clone();
    assert!(why.contains("no folder"), "{why}");
    a.out_news(News::End(End::Failed));
    assert_eq!(a.status, why);
    // The clipboard may be missing altogether.
    a.out_copied(false, 1);
    assert!(a.status.contains("took no files"));
    Ok(())
}
#[test]
fn the_page_is_worked_with_the_keyboard() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = open(dir.path());
    a.arrange.clips = vec![(0, 1)];
    a.perform(commands::index("go.files-out"))?;
    assert_eq!(a.sheet(), Some(controls::Sheet::Outgoing));
    finish(&mut a);
    see(&mut a);
    a.focus_panel();
    a.panel.focus = Some(0);
    key(&mut a, "Tab")?;
    assert_eq!(a.panel.focus, Some(1));
    key(&mut a, "Shift+Tab")?;
    assert_eq!(a.panel.focus, Some(0));
    key(&mut a, "Enter")?;
    let all = files(&finish(&mut a));
    assert!(heard(&all[0]) == part(50_000, 70_000));
    // The same from the palette, for the row with the focus.
    a.perform(commands::index("out.copy"))?;
    assert_eq!(files(&finish(&mut a)), all);
    // The keys leave the page as they do others.
    a.action(Action::Tab(Tab::Tools(0)))?;
    assert_ne!(a.sheet(), Some(controls::Sheet::Outgoing));
    Ok(())
}
#[test]
fn the_sound_goes_on_and_knows_nothing_of_the_files() -> Result<()> {
    let dir = tempfile::tempdir()?;
    // The same stretch of the song, with files on their way out and without.
    let mut played = vec![];
    for busy in [false, true] {
        let mut a = open(dir.path());
        let (p, mut out) = Playback::simulated(&a.now.session, 0, false, RATE)?;
        a.play = Some(p);
        // The first block is made ready before anybody listens.
        let mut data = [0f32; 960];
        out.waits(480);
        out.fill(&mut data);
        let mut heard = data.to_vec();
        let (mut took, mut written) = (0, 0);
        for k in 0..150 {
            if busy && k % 50 == 0 {
                // Another name each time, so that all of it is written.
                written += finish(&mut a).len();
                a.now.session.tracks[1].lane.name = format!("Room {k}");
                a.out_copy(a.tracks_out(&[0, 1, 2]))?;
            }
            out.waits(480);
            took += audio::device_tests::allocations(|| out.fill(&mut data));
            heard.extend(data);
        }
        written += finish(&mut a).len();
        assert_eq!(written, if busy { 3 } else { 0 });
        played.push((heard, took));
    }
    let [(still, usual), (busy, took)] = &played[..] else {
        unreachable!()
    };
    assert_eq!(
        (usual, took),
        (&0, &0),
        "memory asked for by the thread that plays"
    );
    assert!(still.iter().any(|x| *x != 0.));
    assert!(still
        .iter()
        .zip(busy)
        .all(|(a, b)| a.to_bits() == b.to_bits()));
    Ok(())
}
#[test]
fn a_file_is_dragged_out_of_the_browser_and_shown_in_its_folder() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let (more, config) = (dir.path().join("more"), dir.path().join("config"));
    std::fs::create_dir_all(&more)?;
    std::fs::create_dir_all(&config)?;
    let kick = more.join("Kick.wav");
    std::fs::copy(&voice("Kick").media.path, &kick)?;
    let listed = serde_json::json!({ "folders": [more] });
    std::fs::write(config.join("library.json"), serde_json::to_vec(&listed)?)?;
    let mut a = open(dir.path());
    browser::tests::begin(&mut a, dir.path());
    a.browser_panel()?;
    browser::tests::settle(&mut a)?;
    browser::tests::search(&mut a, "Kick")?;
    see(&mut a);
    let row = (a.browser.at - a.browser.top) as u16;
    let from = middle(find(&a, Action::Library(browser::Part::Row(row))));
    pull(&mut a, from, (from.0 - 30., from.1 + 10.))?;
    a.out_news(News::Left);
    let all = finish(&mut a);
    assert_eq!(begins(&all), ("Kick.wav".into(), 1, Sort::Sound, false));
    assert_eq!(
        files(&all)[..],
        *std::slice::from_ref(&kick),
        "the file itself, not a copy"
    );
    a.out_alone();
    a.out_news(News::End(End::Taken));
    assert!(a.browser.carry.is_none());
    // By keyboard, as the browser has the keys.
    a.perform(commands::index("out.copy"))?;
    assert_eq!(files(&finish(&mut a)), [kick]);
    // Its folder opens in the program for folders, and nothing else does.
    let (tool, told) = (dir.path().join("opener"), dir.path().join("told"));
    std::fs::write(
        &tool,
        format!("#!/bin/sh\necho \"$@\" > '{}'\n", told.display()),
    )?;
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755))?;
    a.front.opener = Some(tool);
    a.perform(commands::index("out.show"))?;
    assert!(finish(&mut a).is_empty());
    assert_eq!(a.status, format!("Opened {}", more.display()));
    let began = Instant::now();
    while std::fs::read_to_string(&told)
        .unwrap_or_default()
        .is_empty()
    {
        assert!(began.elapsed().as_secs() < 20);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let told = std::fs::read_to_string(&told)?;
    assert_eq!(told.trim_end(), more.to_str().unwrap());
    // Without such a program the list of files of this one shows it.
    a.front.opener = None;
    a.perform(commands::index("out.show"))?;
    finish(&mut a);
    assert_eq!(a.sheet(), Some(controls::Sheet::Files), "{}", a.status);
    Ok(())
}
