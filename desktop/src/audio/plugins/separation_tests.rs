// SPDX-License-Identifier: GPL-3.0-or-later
//! What plugins share their processes with, and what a crash takes along.
use super::{
    live::{self, Instance, Job, Status, Word},
    live_tests::{failed, hear, left, plugin, until, LONG},
    studio_tests::{close, put, set, song, studio, studio_of, track},
    tests::{compile_with, setup},
    *,
};
use crate::{
    audio::{tests::render, Graph, Playback, BLOCK, RATE},
    session::{hosted::Seat, Session},
};
use std::os::unix::process::ExitStatusExt;

/// The studio of another maker, built once for all tests of a run.
fn other(name: &str) -> Plugin {
    static FILE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    let file = FILE.get_or_init(|| {
        let dir = std::env::current_exe()
            .unwrap()
            .with_file_name("other-plugins");
        fs::create_dir_all(&dir).unwrap();
        for old in fs::read_dir(&dir).unwrap().flatten() {
            let _ = fs::remove_file(old.path());
        }
        let name = format!("Other-{}.clap", std::process::id());
        compile_with(&dir, "studio_clap.c", &name, "-DMAKER=\"Somebody else\"")
    });
    studio_of(file, name)
}
fn running(s: &Session, seat: Seat) -> Arc<Instance> {
    let i = live::find(plugin(s, seat).uid()).expect("not running");
    assert!(i.ready(Instant::now() + LONG), "{:?}", i.status());
    i
}
/// Four plug-ins: one that breaks, its neighbour of the same maker, one of the
/// same maker on another track, and a neighbour of another maker.
fn band(s: &mut Session) -> Result<[Seat; 4]> {
    let wide = other("wide");
    Ok([
        put(s, track(0), &studio("break"))?,
        put(s, track(0), &studio("wide"))?,
        put(s, track(1), &studio("wide"))?,
        put(s, track(0), &wide)?,
    ])
}

/// The first 5120 frames of the left channel, as an export has them.
fn start(s: &Session) -> Result<Vec<f32>> {
    let mut mix = Graph::new(s, 0, false)?;
    let mut all = vec![];
    let mut block = [[0.; 2]; BLOCK];
    while all.len() < 5120 {
        mix.block(&mut block)?;
        all.extend(block.iter().map(|f| f[0]));
    }
    all.truncate(5120);
    Ok(all)
}

fn near(a: &[f32], b: &[f32], what: &str) {
    let wrong = a.iter().zip(b).position(|(x, y)| (x - y).abs() > 1e-6);
    if let Some(i) = wrong {
        panic!("{what}, sample {i}: {} and {}", a[i], b[i]);
    }
}

#[test]
fn a_crash_takes_along_what_shares_the_process_and_nothing_else() -> Result<()> {
    // Which of the four go, and what is wrong: a crash, or no answer.
    for (apart, gone) in [
        (Apart::Own, [true, false, false, false]),
        (Apart::Maker, [true, true, true, false]),
        (Apart::Track, [true, true, false, true]),
        (Apart::Together, [true; 4]),
    ] {
        for (how, words) in [(1., "crashed"), (2., "in time")] {
            let _dir = setup();
            Rules::set_all(apart)?;
            let mut s = song(3, 2_000_000)?;
            let seats = band(&mut s)?;
            // It has a state of its own, which has to come back.
            set(&mut s, seats[1], 0, 3.);
            let whole = start(&s)?;
            let (play, mut out) = Playback::simulated(&s, 0, false, RATE)?;
            let all = seats.map(|seat| running(&s, seat));
            for i in &all {
                i.hurry(100);
            }
            near(
                &whole,
                &hear(&mut out, 10),
                &format!("{apart:?} {how} before"),
            );
            all[0].set(1000, how);
            let began = Instant::now();
            while !matches!(all[0].status(), Status::Failed(_)) {
                assert!(began.elapsed() < LONG);
                assert_eq!(hear(&mut out, 1).len(), 512);
            }
            for (n, i) in all.iter().enumerate() {
                if !gone[n] {
                    continue;
                }
                let why = failed(i);
                assert!(why.contains(words), "{apart:?} {n}: {why}");
                assert_eq!(why.contains("Stopped along with Break"), n > 0, "{why}");
                let others = i.others();
                let named = others.iter().all(|o| {
                    gone[seats
                        .iter()
                        .position(|x| plugin(&s, *x).uid() == o.0)
                        .unwrap()]
                });
                assert!(named && others.len() + 1 == gone.iter().filter(|g| **g).count());
                assert_eq!(
                    why.contains("along, in the same process"),
                    n == 0 && !others.is_empty()
                );
            }
            // The rest plays on, and so does the engine.
            hear(&mut out, 20);
            assert!(!play.done());
            for (n, i) in all.iter().enumerate().filter(|(n, _)| !gone[*n]) {
                assert_eq!(i.status(), Status::Running, "{apart:?} {n}");
                assert_eq!(i.others().len(), 0);
            }
            // All of them come back with what the session has.
            for i in all.iter().filter(|i| i.status() != Status::Running) {
                live::retire(i.uid());
            }
            assert!(play.replace_graph(&s, false)?);
            out.settle();
            for (n, seat) in seats.iter().enumerate() {
                assert_eq!(!Arc::ptr_eq(&running(&s, *seat), &all[n]), gone[n]);
            }
            let after = Playback::simulated(&s, 0, false, RATE)?;
            drop((play, out, all));
            let (_play, mut out) = after;
            for seat in seats {
                running(&s, seat).hurry(100);
            }
            near(
                &whole,
                &hear(&mut out, 10),
                &format!("{apart:?} {how} after"),
            );
        }
    }
    Ok(())
}

/// Invalid sound is no crash: the process goes on for the others.
#[test]
fn a_plugin_that_only_fails_leaves_its_process_to_the_others() -> Result<()> {
    let _dir = setup();
    Rules::set_all(Apart::Together)?;
    let mut s = song(2, 2_000_000)?;
    let seats = band(&mut s)?;
    let (_play, mut out) = Playback::simulated(&s, 0, false, RATE)?;
    let all = seats.map(|seat| running(&s, seat));
    all[0].set(1000, 4.);
    let end = Instant::now() + LONG;
    while !matches!(all[0].status(), Status::Failed(_)) {
        hear(&mut out, 1);
        assert!(Instant::now() < end);
    }
    let why = failed(&all[0]);
    assert!(why.contains("invalid audio"), "{why}");
    // Time for whoever would end the process on its account. None is to come,
    // so there is nothing to wait for.
    thread::sleep(Duration::from_millis(200));
    hear(&mut out, 40);
    for i in &all[1..] {
        assert_eq!(i.status(), Status::Running);
    }
    Ok(())
}

/// Any way to keep them apart gives the same sound, live and in an export, and
/// each plug-in can have another one.
#[test]
fn the_sound_is_the_same_wherever_plugins_run() -> Result<()> {
    let _dir = setup();
    let mut s = song(3, 60_000)?;
    let [_, a, b, c] = band(&mut s)?;
    let late = put(&mut s, track(1), &studio("late"))?;
    let hand = put(&mut s, track(2), &studio("hand"))?;
    set(&mut s, late, 0, 1234.);
    set(&mut s, a, 0, 0.7);
    s.settle_plugins();
    let want = render(&s)?;
    let mixed = [
        Rules::set_own(plugin(&s, late), Some(Apart::Inside))?,
        Rules::set_own(plugin(&s, hand), Some(Apart::Together))?,
        Rules::set_own(plugin(&s, c), Some(Apart::Maker))?,
    ];
    assert_eq!(mixed[2].of(plugin(&s, late)), Apart::Inside);
    assert_eq!(mixed[2].of(plugin(&s, b)), Apart::Own);
    let check = |what: &str| -> Result<()> {
        assert_eq!(render(&s)?, want, "{what}, export");
        let (_play, mut out) = Playback::simulated(&s, 0, false, RATE)?;
        for seat in [a, b, c, late, hand] {
            running(&s, seat).hurry(100);
        }
        assert_eq!(hear(&mut out, 60), left(&want)[..30720], "{what}, live");
        Ok(())
    };
    check("mixed")?;
    for p in [late, hand, c] {
        Rules::set_own(plugin(&s, p), None)?;
    }
    assert_eq!(Rules::load(), Rules::default());
    for apart in Apart::ALL {
        Rules::set_all(apart)?;
        check(apart.name())?;
    }
    Ok(())
}

/// Everything around the sound works the same for a plug-in that is called
/// directly: settings, values in its own words, news and a new latency.
#[test]
fn a_plugin_inside_of_the_program_is_asked_like_any_other() -> Result<()> {
    let _dir = setup();
    Rules::set_all(Apart::Inside)?;
    let mut s = song(2, 400_000)?;
    let plain = left(&render(&s)?);
    let late = put(&mut s, track(0), &studio("late"))?;
    let hand = put(&mut s, track(1), &studio("hand"))?;
    let (play, mut out) = Playback::simulated(&s, 0, false, RATE)?;
    let (i, h) = (running(&s, late), running(&s, hand));
    assert!(i.inside() && h.inside());
    i.hurry(100);
    h.hurry(100);
    close(&plain[..5120], &hear(&mut out, 10), 1e-6);
    h.set(1000, 1.);
    let mut at = 5120;
    let mut news = vec![];
    let end = Instant::now() + LONG;
    while !news.contains(&Word::News(News::End(1001))) {
        news.extend(h.listen());
        hear(&mut out, 1);
        at += 512;
        assert!(Instant::now() < end, "{news:?}");
        thread::sleep(Duration::from_millis(1));
    }
    assert!(news.contains(&Word::News(News::Begin(1001))));
    assert!(news.contains(&Word::News(News::Set(1001, 5.9))));
    h.set(1000, 0.);
    h.set(1001, 1.);
    // Another latency, and the mix makes up for it.
    set(&mut s, late, 0, 3000.);
    i.follow(plugin(&s, late));
    while i.latency() != 3000 {
        hear(&mut out, 1);
        at += 512;
        assert!(Instant::now() < end);
    }
    s.plugin_mut(late).unwrap().note(i.has());
    assert!(play.replace_graph(&s, false)?);
    out.settle();
    hear(&mut out, 32);
    at += 512 * 32;
    close(&plain[at..at + 5120], &hear(&mut out, 10), 1e-5);
    // It reports its settings while nothing plays as well.
    drop((play, out));
    i.set(1000, 77.);
    i.order(Job::Save);
    let saved = until(&i, |w| w.iter().any(|w| matches!(w, Word::Saved(..))));
    let mut said = saved.iter().rev();
    let Some(Word::Saved(params, _)) = said.find(|w| matches!(w, Word::Saved(..))) else {
        panic!("{saved:?}");
    };
    assert_eq!(params[0].value, 77.);
    Ok(())
}

/// Plays with a plug-in inside, in a process of its own that ends with it.
#[test]
fn program_entry() {
    let Some(dir) = std::env::var_os("TRACKCRAFT_TEST_PROGRAM") else {
        return;
    };
    use_config(Path::new(&dir));
    // Made by the test that starts this, along with the plug-ins.
    let s = Session::open(&Path::new(&dir).join("song.tcs")).unwrap();
    let seats: Vec<_> = s.seats().iter().map(|x| x.0).collect();
    let (_play, mut out) = Playback::simulated(&s, 0, false, RATE).unwrap();
    let all: Vec<_> = seats.iter().map(|seat| running(&s, *seat)).collect();
    hear(&mut out, 10);
    fs::write(Path::new(&dir).join("played"), "yes").unwrap();
    all[0].set(1000, 1.);
    hear(&mut out, 10);
    fs::write(Path::new(&dir).join("survived"), "no").unwrap();
}
#[test]
fn a_crash_inside_of_the_program_ends_the_program() -> Result<()> {
    let dir = setup();
    let config = dir.path().join("config");
    Rules::set_all(Apart::Inside)?;
    let mut s = song(2, 200_000)?;
    band(&mut s)?;
    s.save(&config.join("song.tcs"), false)?;
    let module = module_path!().split_once("::").unwrap().1;
    let mut child = Command::new(std::env::current_exe()?);
    child
        .args(["--exact", &format!("{module}::program_entry")])
        .env("TRACKCRAFT_TEST_PROGRAM", &config)
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let status = child.status()?;
    assert!(config.join("played").exists(), "it did not play at all");
    assert_eq!(status.signal(), Some(6), "{status}");
    assert!(!config.join("survived").exists());
    Ok(())
}

/// Called by the mix itself, a plug-in still costs it no allocation: with notes
/// that move, automation, controllers, a side-chain and news.
#[test]
fn a_plugin_inside_of_the_program_plays_without_allocating() -> Result<()> {
    use crate::audio::{
        automation::{self, Param as Auto, Point, Shape},
        device_tests::allocations,
        routing, Graph, BLOCK,
    };
    let dir = setup();
    Rules::set_all(Apart::Inside)?;
    let clap = super::tests::build(dir.path(), "clap", &["-DSYNTH=0"]);
    let bent = super::tests::build(dir.path(), "vst3", &["-DSYNTH=0", "-DFEEL=2"]);
    let mut s = song(3, 200_000)?;
    for name in ["late", "hand", "listen"] {
        put(&mut s, track(0), &studio(name))?;
    }
    let key = routing::track_key(&mut s, 1)?;
    let ears = put(&mut s, track(2), &studio("listen"))?;
    s.plugin_mut(ears).unwrap().key = Some(Tap { key, pre: true, first: false });
    let keys: Vec<_> = (0..60u8)
        .map(|n| (u32::from(n) * 28, 40 + n % 30, 200, 90))
        .collect();
    for file in [&clap, &bent] {
        let mut t = super::studio_tests::notes(&keys)?;
        t.lane.name = format!("Keys {}", s.tracks.len());
        s.tracks.push(t);
        let i = s.tracks.len() - 1;
        put(&mut s, track(i), Plugin::approve_all(file)?.last().unwrap())?;
        let line = vec![
            Point::new(0, 0.2, Shape::Linear),
            Point::new(190_000, 0.9, Shape::Linear),
        ];
        let plugin = s.tracks[i].lane.plugin.as_ref().unwrap().id().to_string();
        automation::store(&mut s, track(i), &Auto::Plugin { plugin, id: 7 }, line)?;
    }
    let tenant = live::fresh();
    let _held = crate::audio::hosted::load(&s);
    let stage = live::Stage::enter(tenant);
    let mut g = Graph::new(&s, 0, false)?;
    drop(stage);
    for (_, on, p) in s.seats() {
        assert!(on && live::find(p.uid()).unwrap().ready(Instant::now() + LONG));
    }
    let mut out = [[0f32; 2]; BLOCK];
    for _ in 0..100 {
        g.block(&mut out)?;
    }
    let mut loud = false;
    let count = allocations(|| {
        for _ in 0..200 {
            g.block(&mut out).unwrap();
            loud |= out.iter().any(|x| x[0].abs() > 0.01);
        }
    });
    assert!(loud);
    assert_eq!(count, 0);
    Ok(())
}
