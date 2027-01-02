// SPDX-License-Identifier: GPL-3.0-or-later
//! Hosted plug-ins while the song plays: what they tell, what they are told, and
//! what goes on when one of them fails.
use super::{
    latency_tests::tones,
    live::{self, Instance, Job, Status, Word},
    studio_tests::{close, notes, put, set, song, studio, track},
    tests::setup,
    *,
};
use crate::{
    audio::{simulated::Output as Speakers, tests::render, Playback, RATE},
    session::{Rate, Session},
};
use std::sync::atomic::Ordering::Relaxed;

pub(super) const LONG: Duration = Duration::from_secs(30);
/// Play this many blocks of a device and return the left channel.
pub(super) fn hear(out: &mut Speakers, blocks: usize) -> Vec<f32> {
    let mut all = vec![];
    for _ in 0..blocks {
        all.extend(out.play(512, Instant::now()));
    }
    all
}
pub(super) fn left(pcm: &[f32]) -> Vec<f32> {
    pcm.iter().step_by(2).copied().collect()
}
/// Collect what an instance says until something in it is what we wait for.
pub(super) fn until(i: &Instance, done: impl Fn(&[Word]) -> bool) -> Vec<Word> {
    let end = Instant::now() + LONG;
    let mut all = vec![];
    loop {
        all.extend(i.listen());
        if done(&all) {
            return all;
        }
        assert!(Instant::now() < end, "only heard {all:?}");
        thread::sleep(Duration::from_millis(2));
    }
}
pub(super) fn failed(i: &Instance) -> String {
    let all = until(i, |w| w.iter().any(|w| matches!(w, Word::Failed(_))));
    let Status::Failed(why) = i.status() else {
        panic!("{all:?}");
    };
    why
}
pub(super) fn plugin(s: &Session, seat: crate::session::hosted::Seat) -> &Plugin {
    s.plugin(seat).unwrap()
}

#[test]
fn an_edit_goes_on_with_the_same_instance_and_its_tail() -> Result<()> {
    let _dir = setup();
    let mut s = song(1, 60_000)?;
    s.tracks[0].lane.clips[0].len = 1000;
    let mut late = s.tracks[0].lane.clips[0].clone();
    (late.start, late.offset) = (59_000, 0);
    s.tracks[0].lane.clips.push(late);
    let mut ring = studio("ring");
    ring.set(1000, 480_000.)?;
    let seat = put(&mut s, track(0), &ring)?;
    let (play, mut out) = Playback::simulated(&s, 0, false, RATE)?;
    let first = live::find(plugin(&s, seat).uid()).context("not running")?;
    hear(&mut out, 6);
    // Its tail is all there is now. Another track means another mix.
    s.tracks.push(song(1, 60_000)?.remove_track());
    s.tracks[1].lane.mute = true;
    s.tracks[0].lane.sound.insert(
        None,
        crate::audio::sound::Module::new(crate::audio::sound::Kind::Gain),
    )?;
    let same = Playback::simulated(&s, 0, false, RATE)?;
    // Two at once need two instances, and the first is left alone.
    assert!(Arc::ptr_eq(&first, &live::find(first.uid()).unwrap()));
    drop(same);
    let mut now = s.clone();
    now.tracks.pop();
    assert!(play.replace_graph(&now, false)?);
    out.settle();
    let all = hear(&mut out, 12);
    assert!(
        all[4096..].iter().all(|x| (x - 0.25).abs() < 1e-6),
        "the tail was cut"
    );
    assert!(Arc::ptr_eq(&first, &live::find(first.uid()).unwrap()));
    // It stays for as long as somebody holds on to it, and is used again.
    drop((play, out));
    let (_play, _out) = Playback::simulated(&now, 0, false, RATE)?;
    assert!(Arc::ptr_eq(&first, &live::find(first.uid()).unwrap()));
    Ok(())
}
impl Session {
    fn remove_track(mut self) -> crate::session::Track {
        self.tracks.remove(0)
    }
}

#[test]
fn knobs_turned_in_the_plugin_are_told_as_gestures() -> Result<()> {
    let _dir = setup();
    let mut s = song(1, 200_000)?;
    let seat = put(&mut s, track(0), &studio("hand"))?;
    let (_play, mut out) = Playback::simulated(&s, 0, false, RATE)?;
    let i = live::find(plugin(&s, seat).uid()).context("not running")?;
    hear(&mut out, 4);
    i.listen();
    i.set(1000, 1.);
    hear(&mut out, 60);
    let all = until(&i, |w| w.contains(&Word::News(News::End(1001))));
    let news: Vec<_> = all
        .iter()
        .filter_map(|w| match w {
            Word::News(n) => Some(n),
            _ => None,
        })
        .collect();
    assert_eq!(news[0], &News::Begin(1001));
    let values: Vec<f64> = news
        .iter()
        .filter_map(|n| match n {
            News::Set(1001, v) => Some(*v),
            // A meter is nobody's knob.
            News::Set(id, _) => panic!("told about parameter {id}"),
            _ => None,
        })
        .collect();
    assert!(values.windows(2).all(|w| w[0] < w[1]) && values.last() == Some(&5.9));
    assert_eq!(news.last(), Some(&&News::End(1001)));
    // Taking it over does not send it back.
    let p = s.plugin_mut(seat).unwrap();
    p.set(1000, 1.)?;
    p.set(1001, 5.9)?;
    i.follow(p);
    i.order(Job::Save);
    let saved = until(&i, |w| w.iter().any(|w| matches!(w, Word::Saved(..))));
    let Some(Word::Saved(params, state)) = saved.last() else {
        panic!("{saved:?}");
    };
    assert_eq!(params[1].value, 5.9);
    p.absorb(params.clone(), state.clone());
    assert!(p.params().iter().all(|p| p.value == p.base));
    Ok(())
}

#[test]
fn a_new_latency_is_made_up_for_while_playing() -> Result<()> {
    let _dir = setup();
    let mut s = song(2, 400_000)?;
    let plain = left(&render(&s)?);
    let seat = put(&mut s, track(0), &studio("late"))?;
    let (play, mut out) = Playback::simulated(&s, 0, false, RATE)?;
    let i = live::find(plugin(&s, seat).uid()).context("not running")?;
    close(&plain[..5120], &hear(&mut out, 10), 1e-6);
    set(&mut s, seat, 0, 3000.);
    i.follow(plugin(&s, seat));
    let mut at = 5120;
    let end = Instant::now() + LONG;
    while i.latency() != 3000 {
        hear(&mut out, 1);
        at += 512;
        assert!(Instant::now() < end && at < 100_000);
    }
    until(&i, |w| w.contains(&Word::News(News::Latency(3000))));
    s.plugin_mut(seat).unwrap().note(i.has());
    assert!(play.replace_graph(&s, false)?);
    out.settle();
    // The queue still holds the old mix, and the delay line fills up once.
    hear(&mut out, 32);
    at += 512 * 32;
    close(&plain[at..at + 5120], &hear(&mut out, 10), 1e-5);
    Ok(())
}

#[test]
fn a_plugin_that_fails_takes_nothing_with_it() -> Result<()> {
    let _dir = setup();
    for (how, words) in [(1., "crashed"), (2., "in time"), (4., "invalid audio")] {
        let mut s = song(3, 2_000_000)?;
        let own = left(&render(&s)?);
        let bad = put(&mut s, track(0), &studio("break"))?;
        // One more works on, on a track of its own.
        let good = put(&mut s, track(1), &studio("late"))?;
        let (play, mut out) = Playback::simulated(&s, 0, false, RATE)?;
        let i = live::find(plugin(&s, bad).uid()).context("not running")?;
        i.hurry(100);
        hear(&mut out, 10);
        i.set(1000, how);
        let began = Instant::now();
        let mut at = 5120;
        while !matches!(i.status(), Status::Failed(_)) {
            assert!(began.elapsed() < LONG);
            assert_eq!(hear(&mut out, 1).len(), 512);
            at += 512;
        }
        let why = failed(&i);
        assert!(why.contains(words), "{why}");
        // The sound of the track goes on without its half.
        out.settle();
        hear(&mut out, 16);
        at += 512 * 16;
        close(&own[at..at + 5120], &hear(&mut out, 10), 1e-5);
        at += 5120;
        assert!(!play.done());
        let other = live::find(plugin(&s, good).uid()).unwrap();
        assert_eq!(other.status(), Status::Running);
        // It comes back with what the session has.
        live::retire(i.uid());
        assert!(play.replace_graph(&s, false)?);
        out.settle();
        hear(&mut out, 16);
        at += 512 * 16;
        // It loads beside the mix, which does not wait for it.
        let began = Instant::now();
        loop {
            let back = hear(&mut out, 1);
            let mut pairs = back.iter().zip(&own[at..]);
            if pairs.any(|(x, y)| (x - y).abs() > 0.05) {
                break;
            }
            at += back.len();
            assert!(began.elapsed() < LONG, "it did not come back");
            thread::sleep(Duration::from_millis(5));
        }
        let new = live::find(i.uid()).unwrap();
        assert!(!Arc::ptr_eq(&i, &new) && new.status() == Status::Running);
        // Where nobody listens, a missing plug-in is an error.
        set(&mut s, bad, 0, how);
        let error = format!("{:#}", render(&s).unwrap_err());
        assert!(error.contains(words), "{error}");
    }
    Ok(())
}

/// A delay goes on in every new mix, and with it all that is beside it. That is
/// no reason to keep a plug-in that has failed.
#[test]
fn a_plugin_beside_a_delay_comes_back_as_well() -> Result<()> {
    use crate::audio::sound::{Kind, Module};
    let _dir = setup();
    let mut s = song(1, 4_000_000)?;
    let mut echo = Module::new(Kind::Echo);
    let mix = Kind::Echo.specs().iter().position(|s| s.name == "Mix");
    echo.params[mix.context("no mix")?] = 0.;
    s.tracks[0].lane.sound.enabled = true;
    s.tracks[0].lane.sound.insert(None, echo)?;
    let bad = put(&mut s, track(0), &studio("break"))?;
    let (play, mut out) = Playback::simulated(&s, 0, false, RATE)?;
    let i = live::find(plugin(&s, bad).uid()).context("not running")?;
    i.hurry(100);
    // It makes everything half as loud, and is heard by that.
    let loud = |x: Vec<f32>| x.iter().fold(0f32, |a, x| a.max(x.abs()));
    hear(&mut out, 10);
    let half = loud(hear(&mut out, 4));
    i.set(1000, 1.);
    let end = Instant::now() + LONG;
    while !matches!(i.status(), Status::Failed(_)) {
        hear(&mut out, 1);
        assert!(Instant::now() < end);
    }
    hear(&mut out, 16);
    assert!(loud(hear(&mut out, 4)) > half * 1.8);
    live::retire(i.uid());
    assert!(play.replace_graph(&s, false)?);
    out.settle();
    while loud(hear(&mut out, 4)) > half * 1.2 {
        assert!(Instant::now() < end, "it did not come back");
        thread::sleep(Duration::from_millis(5));
    }
    Ok(())
}

#[test]
fn a_late_block_is_skipped_and_the_plugin_kept() -> Result<()> {
    let _dir = setup();
    let mut s = song(1, 2_000_000)?;
    let seat = put(&mut s, track(0), &studio("break"))?;
    let (_play, mut out) = Playback::simulated(&s, 0, false, RATE)?;
    let i = live::find(plugin(&s, seat).uid()).context("not running")?;
    hear(&mut out, 4);
    i.hurry(5);
    i.set(1000, 3.);
    let end = Instant::now() + LONG;
    while i.misses.load(std::sync::atomic::Ordering::Relaxed) == 0 {
        hear(&mut out, 1);
        assert!(Instant::now() < end);
    }
    i.hurry(1000);
    // It has done the late one at some time, and is asked again from then on.
    let misses = || i.misses.load(std::sync::atomic::Ordering::Relaxed);
    let end = Instant::now() + LONG;
    let mut before = u64::MAX;
    while before != misses() {
        assert!(Instant::now() < end);
        before = misses();
        hear(&mut out, 1);
    }
    hear(&mut out, 40);
    assert_eq!(i.status(), Status::Running);
    assert_eq!(misses(), before);
    assert!(i.load() > 0.);
    Ok(())
}

#[test]
fn a_plugin_that_does_not_open_leaves_its_track_alone() -> Result<()> {
    let _dir = setup();
    let mut s = song(1, 50_000)?;
    let own = left(&render(&s)?);
    let seat = put(&mut s, track(0), &studio("wide"))?;
    plugin(&s, seat).revoke()?;
    assert!(render(&s).is_err());
    let (_play, mut out) = Playback::simulated(&s, 0, false, RATE)?;
    let i = live::find(plugin(&s, seat).uid()).context("nothing left of it")?;
    assert!(failed(&i).contains("not approved"));
    close(&own[..5120], &hear(&mut out, 10), 1e-6);
    Ok(())
}

/// The mix runs at the rate of the project, and the device's rate is made from
/// it. The fixture refuses any other rate and longer blocks.
#[test]
fn plugins_run_at_the_rate_of_the_engine_on_any_device() -> Result<()> {
    let _dir = setup();
    for rate in [44_100, 48_000, 96_000, 192_000] {
        let mut s = song(1, 100_000)?;
        let seat = put(&mut s, track(0), &studio("place"))?;
        set(&mut s, seat, 0, 9.);
        let (_play, mut out) = Playback::silent_at(&s, 0, false, rate)?;
        let i = live::find(plugin(&s, seat).uid()).context("not running")?;
        assert_eq!(i.status(), Status::Running);
        // Seconds of the song, as the plug-in sees them.
        let pcm: Vec<f32> = out.hear(20_000).iter().map(|f| f[0]).collect();
        let at = pcm.len() - 200;
        let want = at as f32 / rate as f32 / 1000.;
        assert!(
            (pcm[at] - want).abs() < 1e-5,
            "{rate}: {} for {want}",
            pcm[at]
        );
    }
    Ok(())
}

/// Another rate prepares them again, in processes of their own and inside of
/// the program. The number of frames that this one is late stays, which is
/// another time then.
#[test]
fn another_rate_prepares_every_plugin_again() -> Result<()> {
    let _dir = setup();
    for apart in [Apart::Own, Apart::Inside] {
        Rules::set_all(apart)?;
        let (mut s, _) = tones()?;
        let mut bare = s.clone();
        let seat = put(&mut s, track(0), &studio("late"))?;
        set(&mut s, seat, 0, 3_000.);
        for rate in [3, 0, 1].map(|i| Rate::ALL[i]) {
            s.run_at(rate);
            let what = format!("{apart:?} {}", rate.name());
            let first = Playback::simulated(&s, 0, false, rate.hz())?;
            let i = live::find(plugin(&s, seat).uid()).context("not running")?;
            assert!(i.ready(Instant::now() + LONG), "{what}: {:?}", i.status());
            assert_eq!((i.rate(), i.latency()), (rate, 3_000), "{what}");
            let has = i.has();
            s.plugin_mut(seat).unwrap().note_at(has, rate);
            assert_eq!(plugin(&s, seat).latency(rate), 3_000, "{what}");
            let turns = i.turns.load(Relaxed);
            assert!(turns <= 1, "{what}: {turns}");
            // What is heard is not to depend on how busy the computer is.
            i.hurry(2000);
            drop(first);
            // In step with the tracks beside it, and as it is exported.
            let (_play, mut out) = Playback::simulated(&s, 0, false, rate.hz())?;
            let i = live::find(plugin(&s, seat).uid()).context("not running")?;
            assert!(i.ready(Instant::now() + LONG));
            let got = hear(&mut out, 40);
            // Nothing of it was for another rate in between.
            assert_eq!(i.turns.swap(0, Relaxed), turns, "{what}");
            bare.run_at(rate);
            let want = left(&render(&s.at_own())?);
            // It was prepared just now, and may still fade in from that.
            let faded = rate.of(256);
            close(&want[faded..got.len()], &got[faded..], 1e-5);
            let want = left(&render(&bare.at_own())?);
            close(&want[4_000..got.len()], &got[4_000..], 1e-5);
        }
    }
    Ok(())
}
/// Whoever is not made for a rate says so, the rest goes on, and it is back as
/// soon as the project is.
#[test]
fn a_plugin_that_refuses_a_rate_says_so_and_comes_back() -> Result<()> {
    let _dir = setup();
    let mut s = song(1, 60_000)?;
    let seat = put(&mut s, track(0), &studio("place"))?;
    for (k, refused) in [(1, false), (3, true), (1, false)] {
        s.run_at(Rate::ALL[k]);
        let (_play, mut out) = Playback::simulated(&s, 0, false, s.chosen.hz())?;
        let i = live::find(plugin(&s, seat).uid()).context("not running")?;
        assert_eq!(i.ready(Instant::now() + LONG), !refused, "{:?}", i.status());
        if let Status::Failed(why) = i.status() {
            assert!(why.contains("cannot run at 96 kHz"), "{why}");
        }
        assert!(!hear(&mut out, 4).is_empty());
    }
    Ok(())
}

#[test]
fn values_come_in_the_words_of_the_plugin() -> Result<()> {
    let _dir = setup();
    let mut s = song(1, 10_000)?;
    let seat = put(&mut s, track(0), &studio("many"))?;
    let i = Instance::start(plugin(&s, seat), Wanted::default());
    let uid = i.uid();
    let wait = |id, value| {
        let end = Instant::now() + LONG;
        loop {
            if let Some(text) = live::text(uid, id, value) {
                return text;
            }
            assert!(Instant::now() < end);
            thread::sleep(Duration::from_millis(1));
        }
    };
    assert_eq!(wait(1010, 2.), "Saw");
    assert_eq!(wait(1003, 0.25), "0.25 units");
    // Every page of the program shows them, as they all ask the same way.
    let crate::session::hosted::Spot::Module(module) = seat.spot else {
        panic!("no module");
    };
    use crate::audio::automation::{info, Param as Auto};
    let scale = info(&s, track(0), &Auto::Hosted { module, id: 1010 })
        .unwrap()
        .scale;
    assert_eq!((scale.show(0.5), scale.steps()), ("Saw".into(), 4));
    // Words that are typed in are understood by the plug-in.
    i.order(Job::Say(1003, "0.75 units".into()));
    until(&i, |w| w.contains(&Word::News(News::Set(1003, 0.75))));
    i.order(Job::Say(1003, "nothing".into()));
    until(&i, |w| w.iter().any(|w| matches!(w, Word::Problem(_))));
    // One more parameter than before, and the curves on the others stay.
    i.set(1005, 1.);
    let (_play, mut out) = Playback::simulated(&s, 0, false, RATE)?;
    let i = live::find(uid).unwrap();
    i.set(1005, 1.);
    hear(&mut out, 8);
    until(&i, |w| w.contains(&Word::News(News::Rescan)));
    i.order(Job::Params);
    let all = until(&i, |w| w.iter().any(|w| matches!(w, Word::Params(_))));
    let Some(Word::Params(params)) = all.last() else {
        panic!("no parameters");
    };
    assert_eq!((params.len(), params[2000].id), (2001, 3000));
    Ok(())
}

#[test]
fn presets_come_from_inside_and_from_files() -> Result<()> {
    let dir = setup();
    let mut s = song(1, 10_000)?;
    let seat = put(&mut s, track(0), &studio("presets"))?;
    assert!(plugin(&s, seat).has().presets);
    let i = Instance::start(plugin(&s, seat), Wanted::default());
    i.order(Job::Presets);
    let all = until(&i, |w| w.iter().any(|w| matches!(w, Word::Presets(_))));
    let Some(Word::Presets(list)) = all.last() else {
        panic!("no presets");
    };
    let names: Vec<_> = list.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["Soft", "Loud"]);
    let value = |s: &mut Session, job: Job| {
        i.order(job);
        i.order(Job::Save);
        let all = until(&i, |w| w.iter().any(|w| matches!(w, Word::Saved(..))));
        let Some(Word::Saved(params, state)) = all.last() else {
            panic!("not saved");
        };
        s.plugin_mut(seat)
            .unwrap()
            .absorb(params.clone(), state.clone());
        params[0].value
    };
    assert_eq!(value(&mut s, Job::Preset(list[1].clone())), 3.);
    let file = dir.path().join("Own.level");
    fs::write(&file, "level 2.5")?;
    let own = match i.preset_of(&file)? {
        presets::Loaded::Own(p) => p,
        _ => panic!("the plug-in reads this kind of file"),
    };
    assert_eq!(value(&mut s, Job::Preset(own)), 2.5);
    // A file of ours is the plug-in's state, and goes in the same way.
    let p = plugin(&s, seat).clone();
    let ours = dir.path().join("Ours.clap-preset");
    fs::write(&ours, p.preset_file(None)?)?;
    let presets::Loaded::State(state) = p.read_preset(&ours)? else {
        panic!("a state");
    };
    assert_eq!(value(&mut s, Job::Preset(list[0].clone())), 0.5);
    assert_eq!(value(&mut s, Job::Load(State::new(&state), vec![])), 2.5);
    Ok(())
}
impl Instance {
    fn preset_of(&self, path: &Path) -> Result<presets::Loaded> {
        let p = Plugin {
            path: file_of(self),
            ..Plugin::default()
        };
        p.read_preset(path)
    }
}
fn file_of(_: &Instance) -> PathBuf {
    "any.clap".into()
}

#[test]
fn keys_played_by_hand_reach_an_instrument() -> Result<()> {
    let _dir = setup();
    let mut s = song(0, 0)?;
    s.tracks.push(notes(&[(0, 1, 1, 1)])?);
    put(&mut s, track(0), &studio("octave"))?;
    put(&mut s, track(0), &studio("midi"))?;
    s.master = 0.25;
    let (play, mut out) = Playback::simulated(&s, 0, false, RATE)?;
    hear(&mut out, 4);
    play.midi(0, [0xb0, 1, 127]);
    play.midi(0, [0xd0, 127, 0]);
    let end = Instant::now() + LONG;
    while (hear(&mut out, 1)[511] - 0.75).abs() > 1e-6 {
        assert!(Instant::now() < end);
    }
    Ok(())
}

#[test]
fn notes_of_a_note_effect_can_be_recorded() -> Result<()> {
    let _dir = setup();
    let mut s = song(0, 0)?;
    s.tracks
        .push(notes(&[(240, 40, 240, 100), (960, 50, 120, 90)])?);
    put(&mut s, track(0), &studio("octave"))?;
    put(&mut s, track(0), &studio("midi"))?;
    let (play, mut out) = Playback::simulated(&s, 0, false, RATE)?;
    play.board
        .recording
        .store(true, std::sync::atomic::Ordering::Release);
    hear(&mut out, 180);
    let sent = play.board.sent();
    let tick = |t: u64| t * 96_000 / u64::from(crate::session::BAR);
    let on: Vec<_> = sent.iter().filter(|m| m.data[0] >> 4 == 9).collect();
    let first = on.iter().find(|m| m.data[1] == 52);
    let last = on.iter().find(|m| m.data[1] == 62).context("not heard")?;
    assert_eq!((last.frame, last.data[2], last.track), (tick(960), 90, 0));
    // The very first blocks were made before anyone asked for them.
    assert!(first.is_none_or(|m| m.frame == tick(240)));
    Ok(())
}

#[test]
fn a_floating_editor_opens_and_closes_while_playing() -> Result<()> {
    let Some(_screen) = tests::Screen::open() else {
        return Ok(());
    };
    let _dir = setup();
    let mut s = song(1, 2_000_000)?;
    let seat = put(&mut s, track(0), &studio("float"))?;
    let (_play, mut out) = Playback::simulated(&s, 0, false, RATE)?;
    let i = live::find(plugin(&s, seat).uid()).context("not running")?;
    hear(&mut out, 2);
    let place = Place {
        at: None,
        scale: Some(1.5),
        ..Place::default()
    };
    i.order(Job::Editor(place, "Float".into()));
    until(&i, |w| w.contains(&Word::Editor(Ok(()))));
    // It closes by itself, and had been told its scale.
    until(&i, |w| w.contains(&Word::News(News::Closed(None))));
    i.order(Job::Save);
    let all = until(&i, |w| w.iter().any(|w| matches!(w, Word::Saved(..))));
    let Some(Word::Saved(params, _)) = all.last() else {
        panic!("not saved");
    };
    assert_eq!(params[0].value, 1.5);
    assert!(!hear(&mut out, 4).is_empty());
    Ok(())
}

/// On Wayland an editor that can have a window there gets one, also where there
/// is no X display at all. Elsewhere it is not asked for that.
#[test]
fn an_editor_with_a_wayland_window_needs_no_x11() -> Result<()> {
    let dir = setup();
    let flag = "-DEDITOR_API=\"wayland\"";
    let path = tests::compile_with(dir.path(), "studio_clap.c", "Own.clap", flag);
    let mut own = Plugin::inspect(&path, Some("org.trackcraft.studio.float"), true)?.remove(0);
    own.renew();
    let mut s = song(1, 2_000_000)?;
    let seat = put(&mut s, track(0), &own)?;
    let (_play, mut out) = Playback::simulated(&s, 0, false, RATE)?;
    let i = live::find(plugin(&s, seat).uid()).context("not running")?;
    hear(&mut out, 2);
    i.order(Job::Editor(Place::default(), "Own".into()));
    until(&i, |w| w.iter().any(|w| matches!(w, Word::Editor(Err(_)))));
    let place = Place {
        wayland: true,
        ..Place::default()
    };
    i.order(Job::Editor(place, "Own".into()));
    until(&i, |w| w.contains(&Word::Editor(Ok(()))));
    until(&i, |w| w.contains(&Word::News(News::Closed(None))));
    assert!(!hear(&mut out, 4).is_empty());
    Ok(())
}

/// The same in the other format: side-chain, further outputs, controllers, notes
/// that come back, programs, and knobs that the plug-in turns itself.
#[test]
fn vst3_plugins_do_all_of_this_as_well() -> Result<()> {
    use crate::audio::{
        automation::{self, Param as Auto, Point, Shape},
        routing::{self, Output},
    };
    let dir = setup();
    let path = tests::compile(dir.path(), "studio_vst3.c", "Studio.vst3");
    let mut found = Plugin::approve_all(&path)?;
    let names: Vec<_> = found.iter().map(Plugin::name).collect();
    assert_eq!(names, ["Listen", "Multi", "Hand", "Sides", "Speak"]);
    let (hand, multi, listen) = (found.remove(2), found.remove(1), found.remove(0));

    let mut s = song(2, 4000)?;
    s.tracks[0].lane.routing.output = Output::Off;
    let mut other = s.clone();
    other.tracks[0].lane.routing.output = Output::Master;
    let sum = render(&other)?;
    let seat = put(&mut s, track(1), &listen)?;
    let key = routing::track_key(&mut s, 0)?;
    s.plugin_mut(seat).unwrap().key = Some(Tap {
        key,
        pre: false,
        first: false,
    });
    close(&sum, &render(&s)?, 1e-6);

    // Notes for every output, and a wheel that moves.
    assert!(multi.instrument() && multi.has().sends && !multi.plays_notes());
    let outs: Vec<_> = multi.has().outs.iter().map(|o| o.name.as_str()).collect();
    assert_eq!(outs, ["Kick", "Snare"]);
    assert_eq!(multi.params()[0].group, "Voice");
    // The program is chosen elsewhere.
    assert!(multi.params().iter().all(|p| p.name != "Program"));
    let mut s = song(0, 0)?;
    let bar = crate::session::BAR;
    s.tracks.push(notes(&[
        (0, 60, bar, 127),
        (0, 61, bar, 127),
        (0, 62, bar, 127),
    ])?);
    let seat = put(&mut s, track(0), &multi)?;
    let p = s.plugin_mut(seat).unwrap();
    p.controls = vec![(1, 0), (129, 64), (128, 0)];
    p.set(1, 0.5)?;
    assert_eq!(render(&s)?[1000], 0.5);
    s.spread_outputs(0)?;
    let step = |at, v| Point::new(at, v, Shape::Hold);
    let wheel = vec![step(0, 0.), step(1003, 1.)];
    automation::store(&mut s, track(0), &Auto::Control(1), wheel)?;
    let pcm = render(&s)?;
    let near = |x: f32, y: f32| assert!((x - y).abs() < 1e-3, "{x} and {y}");
    // Main, the mono one on both sides, and the third.
    near(pcm[1002 * 2], 0.5 + 0.5 + 0.5);
    near(pcm[1003 * 2], 1.5 + 1.);
    near(pcm[1003 * 2 + 1], 0.504 + 0.5 + 0.25);
    let i = Instance::start(s.plugin(seat).unwrap(), Wanted::default());
    i.order(Job::Presets);
    let all = until(&i, |w| w.iter().any(|w| matches!(w, Word::Presets(_))));
    let Some(Word::Presets(list)) = all.last() else {
        panic!("no programs");
    };
    let names: Vec<_> = list.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["Soft", "Medium", "Full"]);
    // Presets are files of the format's own.
    let file = dir.path().join("Half.vstpreset");
    fs::write(&file, multi.preset_file(None)?)?;
    assert!(
        matches!(multi.read_preset(&file)?, presets::Loaded::State(x) if x == multi.state().bytes()?)
    );
    assert!(hand.read_preset(&file).is_err());

    let (play, mut out) = Playback::simulated(&s, 0, false, RATE)?;
    play.board
        .recording
        .store(true, std::sync::atomic::Ordering::Release);
    let i = live::find(s.plugin(seat).unwrap().uid()).unwrap();
    i.order(Job::Preset(list[0].clone()));
    hear(&mut out, 4);
    play.midi(0, [0x90, 70, 100]);
    play.midi(0, [0xc0, 0, 0]);
    hear(&mut out, 40);
    let sent = play.board.sent();
    assert!(sent.iter().any(|m| m.data == [0x90, 82, 100]), "{sent:?}");
    assert!(sent.iter().any(|m| m.data == [0xb0, 1, 100]), "{sent:?}");
    drop((play, out));

    // Its own hand on its knob, a new state, and another latency.
    assert_eq!(hand.rings(Rate::FILE), u64::from(RATE) * 10);
    let mut s = song(1, 300_000)?;
    let own = left(&render(&s)?);
    let seat = put(&mut s, track(0), &hand)?;
    s.plugin_mut(seat).unwrap().ring = 0;
    let uid = s.plugin(seat).unwrap().uid();
    let (play, mut out) = Playback::simulated(&s, 0, false, RATE)?;
    let i = live::find(uid).unwrap();
    close(&own[..2048], &hear(&mut out, 4), 1e-6);
    i.set(1, 1.);
    hear(&mut out, 8);
    let all = until(&i, |w| w.contains(&Word::News(News::Dirty)));
    let told: Vec<_> = all.iter().filter(|w| matches!(w, Word::News(_))).collect();
    let want = [
        News::Begin(2),
        News::Set(2, 0.75),
        News::End(2),
        News::Dirty,
    ]
    .map(Word::News);
    assert_eq!(told, want.iter().collect::<Vec<_>>());
    s.plugin_mut(seat).unwrap().set(1, 1.)?;
    s.plugin_mut(seat).unwrap().set(2, 0.75)?;
    s.plugin_mut(seat).unwrap().set(3, 0.5)?;
    i.follow(s.plugin(seat).unwrap());
    let mut at = 512 * 12;
    let end = Instant::now() + LONG;
    while i.latency() != 500 {
        hear(&mut out, 1);
        at += 512;
        assert!(Instant::now() < end);
    }
    // The mix hears of it first. What it has is known with the news.
    until(&i, |w| w.contains(&Word::News(News::Latency(500))));
    s.plugin_mut(seat).unwrap().note(i.has());
    assert!(play.replace_graph(&s, false)?);
    out.settle();
    hear(&mut out, 24);
    at += 512 * 24;
    let louder: Vec<f32> = own[at..at + 2048].iter().map(|x| x * 1.5).collect();
    close(&louder, &hear(&mut out, 4), 1e-5);
    assert_eq!(live::text(uid, 9, 0.), None);
    let end = Instant::now() + LONG;
    while live::text(uid, 2, 0.75).as_deref() != Some("75 %") {
        assert!(Instant::now() < end);
        thread::sleep(Duration::from_millis(1));
    }
    Ok(())
}

/// The very instance that plays shows its window, and several do so at once.
/// Closed and opened again, a window is where it was.
#[test]
fn windows_belong_to_the_instances_that_play() -> Result<()> {
    let Some(_screen) = tests::Screen::open() else {
        return Ok(());
    };
    for (kind, flags) in [("clap", &[][..]), ("vst3", &[]), ("vst3", &["-DSINGLE"])] {
        let dir = setup();
        // One walks through everything an editor asks of a host, sets the gain
        // and closes its window. The other stays open until it is closed.
        let walks = tests::editable(&dir, kind, 1, flags)?;
        let other = dir.path().join("stays");
        fs::create_dir(&other)?;
        let stays = Plugin::approve(&tests::build(
            &other,
            kind,
            &[&["-DEDITOR=5"], flags].concat(),
        ))?;
        let mut s = song(1, 2_000_000)?;
        let first = put(&mut s, track(0), &walks)?;
        let second = put(&mut s, track(0), &stays)?;
        let (_play, mut out) = Playback::simulated(&s, 0, false, RATE)?;
        let one = live::find(plugin(&s, first).uid()).context("not running")?;
        let two = live::find(plugin(&s, second).uid()).context("not running")?;
        let place = Place {
            at: Some((120, 80)),
            scale: None,
            ..Place::default()
        };
        two.order(Job::Editor(place, "Stays".into()));
        until(&two, |w| w.contains(&Word::Editor(Ok(()))));
        one.order(Job::Editor(Place::default(), "Walks".into()));
        let mut heard = vec![];
        let end = Instant::now() + LONG;
        while !heard
            .iter()
            .any(|w| matches!(w, Word::News(News::Closed(_))))
        {
            assert!(
                Instant::now() < end,
                "{kind}: {heard:?}, {:?}",
                one.status()
            );
            // It takes the new gain over only while it plays.
            hear(&mut out, 1);
            heard.extend(one.listen());
            thread::sleep(Duration::from_millis(1));
        }
        one.order(Job::Save);
        let all = until(&one, |w| w.iter().any(|w| matches!(w, Word::Saved(..))));
        let Some(Word::Saved(params, _)) = all.last() else {
            panic!("not saved");
        };
        assert_eq!(params[0].value, params[0].max / 2., "{kind} {flags:?}");
        // Asked for again, the open one comes to the front.
        two.order(Job::Editor(place, "Stays".into()));
        until(&two, |w| w.contains(&Word::Editor(Ok(()))));
        assert!(two.editing.load(std::sync::atomic::Ordering::Relaxed));
        two.order(Job::CloseEditor);
        let all = until(&two, |w| {
            w.iter().any(|w| matches!(w, Word::News(News::Closed(_))))
        });
        let closed = Word::News(News::Closed(Some((120, 80))));
        assert!(all.contains(&closed), "{kind}: {all:?}");
        assert_eq!(
            (one.status(), two.status()),
            (Status::Running, Status::Running)
        );
        hear(&mut out, 4);
    }
    Ok(())
}
/// A deactivated plug-in is not even started, adds no latency, and comes back
/// with the state that it had.
#[test]
fn a_deactivated_plugin_does_not_run_and_keeps_its_state() -> Result<()> {
    let _dir = setup();
    let mut s = song(2, 20_000)?;
    let plain = render(&s)?;
    let seat = put(&mut s, track(0), &studio("late"))?;
    set(&mut s, seat, 0, 700.);
    let mut gain = crate::audio::sound::Module::new(crate::audio::sound::Kind::Gain);
    gain.params[0] = -6.;
    s.tracks[0].lane.sound.insert(None, gain)?;
    let (whole, kept) = (render(&s)?, plugin(&s, seat).clone());
    let crate::session::hosted::Spot::Module(id) = seat.spot else {
        bail!("not among the devices");
    };
    let at = s.tracks[0].lane.sound.index_of(id).context("no device")?;
    for all in [false, true] {
        let off = |s: &mut Session, off: bool| match all {
            true => s.tracks[0].lane.rest.track = off,
            false => s.tracks[0].lane.sound.modules[at].off = off,
        };
        off(&mut s, true);
        let delay = |s: &Session| crate::audio::Graph::new(s, 0, false).map(|g| g.delay());
        assert_eq!(delay(&s)?, 0);
        let (_play, mut out) = Playback::simulated(&s, 0, false, RATE)?;
        hear(&mut out, 4);
        assert!(live::find(kept.uid()).is_none());
        assert_eq!(render(&s)? == whole, !all, "it only comes later");
        off(&mut s, false);
        let back = plugin(&s, seat);
        assert!(back.params() == kept.params());
        assert_eq!(back.state().bytes()?, kept.state().bytes()?);
        assert!(delay(&s)? >= 700 && render(&s)? == whole);
    }
    assert!(plain.len() == whole.len());
    Ok(())
}
