// SPDX-License-Identifier: GPL-3.0-or-later
//! How the mix waits for plug-ins in other processes: they get a core at once,
//! however urgent the threads of the mix are and however few cores there are,
//! and one that never answers holds up nobody for longer than it may.
//!
//! What needs a machine with few cores runs in a process of its own that keeps
//! to them. Real-time priority is a right that not every machine gives. Where it
//! is missing the same is played with ordinary threads, and that is said.
use super::{
    guest_tests::guest,
    live::{self, Instance, Status},
    live_tests::{failed, hear, left, plugin, LONG},
    rank,
    studio_tests::{notes, put, set, song, studio, track},
    tests::setup,
    *,
};
use crate::{
    audio::{
        pace::{undisturbed, worked},
        pool::{self, Away, Pool, Tasks, FORCED},
        takes::Roll,
        track_number,
        tests::render,
        Playback, RATE,
    },
    session::{LiveMidi, Session},
};
use std::sync::{atomic::Ordering::Relaxed, Barrier};

/// As urgent as the threads that mix.
const AUDIO: i32 = 10;

/// Not kept back for a test that passes, unlike what `eprintln!` says.
fn say(words: &str) {
    let _ = writeln!(std::io::stderr(), "\n{words}");
}
/// Whether this machine lets a thread have real-time priority. Says so if not.
fn allowed(test: &str) -> bool {
    let done = thread::spawn(|| {
        rank::resume(AUDIO);
        rank::relax() == AUDIO
    });
    let done = done.join().unwrap();
    if !done {
        say(&format!(
            "NOT RUN: the real-time part of {test}. This machine does not allow real-time \
             priority, so only the part with ordinary threads ran."
        ));
    }
    done
}

// ---- A process that keeps to a few cores ----------------------------------------

/// The cores that this process may use, and a way to keep to some of them.
fn keep_to(cores: usize) {
    extern "C" {
        fn sched_getaffinity(thread: i32, size: usize, set: *mut u64) -> i32;
        fn sched_setaffinity(thread: i32, size: usize, set: *const u64) -> i32;
    }
    let mut set = [0u64; 16];
    let size = size_of_val(&set);
    // SAFETY: both get a live value and its size.
    assert_eq!(unsafe { sched_getaffinity(0, size, set.as_mut_ptr()) }, 0);
    let mut left = cores;
    // The last ones, as the first have more to do for the system.
    for bit in (0..1024).rev() {
        let (word, bit) = (&mut set[bit / 64], 1 << (bit % 64));
        if *word & bit != 0 {
            match left {
                0 => *word &= !bit,
                _ => left -= 1,
            }
        }
    }
    // SAFETY: as above.
    assert_eq!(unsafe { sched_setaffinity(0, size, set.as_ptr()) }, 0);
}
const PLACE: &str = "TRACKCRAFT_TEST_WAIT";
/// Plays what a test below has saved, on so many cores.
#[test]
fn wait_entry() {
    let Some(dir) = std::env::var_os(PLACE).map(PathBuf::from) else {
        return;
    };
    let read = |name: &str| std::env::var(format!("{PLACE}_{name}")).unwrap();
    let cores = read("CORES").parse().unwrap();
    // The threads and processes that come from this one do the same.
    keep_to(cores);
    use_config(&dir);
    let s = Session::open(&dir.join("song.tcs")).unwrap();
    let done = match &*read("WHAT") {
        "answers" => answers(&s, cores),
        "silence" => silence(&s, cores),
        "hands" => hands(&s, cores),
        "deaf" => undisturbed(Duration::from_millis(1), || deaf(&s, cores)),
        what => panic!("{what}"),
    };
    done.unwrap();
    fs::write(dir.join("done"), "yes").unwrap();
}
fn play_on(cores: usize, what: &str, s: &mut Session, dir: &Path) -> Result<()> {
    let config = dir.join("config");
    for old in ["song.tcs", "done"] {
        let _ = fs::remove_file(config.join(old));
    }
    s.save(&config.join("song.tcs"), false)?;
    let module = module_path!().split_once("::").unwrap().1;
    let words = config.join("words");
    let file = fs::File::create(&words)?;
    let mut child = Command::new(std::env::current_exe()?)
        .args(["--exact", &format!("{module}::wait_entry"), "--nocapture"])
        .env(PLACE, &config)
        .env(format!("{PLACE}_CORES"), cores.to_string())
        .env(format!("{PLACE}_WHAT"), what)
        .stdin(Stdio::null())
        .stdout(file.try_clone()?)
        .stderr(file)
        .spawn()?;
    // Threads that wait for each other on one core may never end by themselves.
    let end = Instant::now() + LONG * 2;
    let status = loop {
        match child.try_wait()? {
            None if Instant::now() < end => thread::sleep(Duration::from_millis(10)),
            status => break status,
        }
    };
    if status.is_none() {
        child.kill()?;
        child.wait()?;
    }
    let all = String::from_utf8_lossy(&fs::read(&words)?).into_owned();
    ensure!(
        status.is_some_and(|s| s.success()) && config.join("done").exists(),
        "{what} on {cores} cores, {status:?}: {all}"
    );
    // What was measured is worth a line where somebody wants to read it.
    for line in all.lines().filter(|l| l.starts_with("MEASURE")) {
        eprintln!("{line}");
    }
    Ok(())
}
fn all(s: &Session) -> Vec<Arc<Instance>> {
    let all = s.seats().into_iter().map(|(seat, ..)| {
        let i = live::find(plugin(s, seat).uid()).expect("not running");
        assert!(i.ready(Instant::now() + LONG), "{:?}", i.status());
        i
    });
    all.collect()
}
/// How urgent a plug-in's thread has to be now.
fn urgency(threads: usize) -> u32 {
    match threads > 1 && pool::granted() == Some(true) {
        true => AUDIO as u32 - 1,
        false => 0,
    }
}

/// Each block is answered in time, and the sound is that of an export to the bit.
fn answers(s: &Session, cores: usize) -> Result<()> {
    let want = left(&render(s)?);
    for threads in [1, 2, 3, 4, 8] {
        FORCED.set(threads);
        let (_play, mut out) = Playback::simulated(s, 0, false, RATE)?;
        let all = all(s);
        all.iter().for_each(|i| i.hurry(100));
        // Whatever was not ready for the first blocks is no matter of time.
        let missed = || all.iter().map(|i| i.misses.load(Relaxed)).sum::<u64>();
        let mut urgent = false;
        let got: Vec<f32> = (0..60)
            .flat_map(|_| {
                let heard = hear(&mut out, 1);
                urgent |= all
                    .iter()
                    .all(|i| i.held.1.load(Relaxed) == urgency(threads));
                heard
            })
            .collect();
        let held = all.iter().map(|i| i.held.0.load(Relaxed)).max();
        let held = held.unwrap_or(0) as f64 / 1000.;
        let count = all.len();
        eprintln!(
            "MEASURE {cores} cores, {threads} threads, {count} plug-ins, urgency {}: \
             at most {held} ms",
            urgency(threads)
        );
        assert_eq!(missed(), 0, "{threads} threads, at most {held} ms");
        let same = |(a, b): (&f32, &f32)| a.to_bits() == b.to_bits();
        let wrong = got.iter().zip(&want).position(|x| !same(x));
        assert_eq!(wrong, None, "{threads} threads");
        assert!(urgent, "{threads} threads");
    }
    Ok(())
}
#[test]
fn a_plugin_answers_in_time_on_a_single_core() -> Result<()> {
    allowed("a_plugin_answers_in_time_on_a_single_core");
    let dir = setup();
    let mut s = song(3, 40_000)?;
    put(&mut s, track(1), &studio("wide"))?;
    play_on(1, "answers", &mut s, dir.path())?;
    // Two that wait for each other, beside one that does not.
    put(&mut s, track(1), &studio("late"))?;
    put(&mut s, track(2), &studio("wide"))?;
    play_on(1, "answers", &mut s, dir.path())?;
    play_on(2, "answers", &mut s, dir.path())
}
#[test]
fn many_plugins_answer_in_time_on_few_cores() -> Result<()> {
    allowed("many_plugins_answer_in_time_on_few_cores");
    let dir = setup();
    let mut s = song(12, 40_000)?;
    for i in 0..12 {
        put(&mut s, track(i), &studio("wide"))?;
    }
    play_on(1, "answers", &mut s, dir.path())?;
    play_on(2, "answers", &mut s, dir.path())?;
    // The same where all of them live in one process.
    Rules::set_all(Apart::Together)?;
    play_on(1, "answers", &mut s, dir.path())
}
/// Its own threads are as urgent as the one that waits for them.
#[test]
fn a_plugin_with_threads_of_its_own_answers_in_time() -> Result<()> {
    allowed("a_plugin_with_threads_of_its_own_answers_in_time");
    let dir = setup();
    let mut s = song(3, 40_000)?;
    for i in 0..3 {
        put(&mut s, track(i), &guest("crew"))?;
    }
    play_on(2, "answers", &mut s, dir.path())?;
    play_on(3, "answers", &mut s, dir.path())
}

/// The first plug-in keeps its core busy and never answers. The mix goes on after
/// the time that it may wait, the others play on, and the plug-in is ended.
fn silence(s: &Session, cores: usize) -> Result<()> {
    for threads in [2, 4] {
        FORCED.set(threads);
        let (play, mut out) = Playback::simulated(s, 0, false, RATE)?;
        let all = all(s);
        let (bad, rest) = all.split_first().unwrap();
        rest.iter().for_each(|i| i.hurry(1000));
        bad.hurry(100);
        hear(&mut out, 10);
        assert_eq!(bad.misses.load(Relaxed), 0);
        bad.hurry(20);
        bad.held.0.store(0, Relaxed);
        bad.set(1000, 2.);
        let began = Instant::now();
        let mut blocks = 0u32;
        let mut looks = Duration::ZERO;
        while !matches!(bad.status(), Status::Failed(_)) {
            let late = bad.misses.load(Relaxed) > 0;
            if late {
                // It has lost what it had, so that it cannot stop the rest.
                assert_eq!(bad.held.1.load(Relaxed), 0);
            }
            let now = Instant::now();
            hear(&mut out, 1);
            // A look at whether it has answered at last does not take time.
            looks += if late { now.elapsed() } else { Duration::ZERO };
            blocks += 1;
            assert!(began.elapsed() < LONG);
            thread::sleep(Duration::from_millis(5));
        }
        let took = began.elapsed();
        assert!(failed(bad).contains("in time"));
        let held = Duration::from_micros(bad.held.0.load(Relaxed));
        eprintln!(
            "MEASURE {cores} cores, {threads} threads, no answer: held up for at most \
             {held:?}, ended after {took:?}, {blocks} blocks meanwhile of {:?} each",
            looks / blocks
        );
        // Nothing ordinary delays an urgent thread that wakes up. An ordinary
        // one can have to wait for the rest of a loaded machine.
        let room = if urgency(threads) > 0 { 30 } else { 500 };
        assert!(held < Duration::from_millis(20 + room), "{held:?}");
        // Two blocks of the mix each, and less than those last.
        assert!(urgency(threads) == 0 || looks / blocks < Duration::from_millis(10));
        assert!(took < Duration::from_secs(10), "{took:?}");
        assert!(!play.done());
        hear(&mut out, 20);
        for i in rest {
            assert_eq!(i.status(), Status::Running);
            assert_eq!(i.misses.load(Relaxed), 0);
        }
        live::retire(bad.uid());
    }
    Ok(())
}
#[test]
fn a_plugin_that_never_answers_holds_up_nobody_else() -> Result<()> {
    allowed("a_plugin_that_never_answers_holds_up_nobody_else");
    let dir = setup();
    let mut s = song(3, 2_000_000)?;
    put(&mut s, track(0), &studio("break"))?;
    let quiet = put(&mut s, track(1), &studio("wide"))?;
    set(&mut s, quiet, 0, 0.5);
    put(&mut s, track(2), &studio("wide"))?;
    play_on(1, "silence", &mut s, dir.path())?;
    play_on(2, "silence", &mut s, dir.path())
}

// ---- The parts of it --------------------------------------------------------------

/// The thread that hands out the work leaves its core while another one waits
/// for a plug-in, wakes up for what turns up meanwhile, and is there at the end.
/// Somebody plays the first track, which is a plug-in, while the mix is busy
/// with the plug-ins of all others. Gives how often that one was late, for how
/// many milliseconds it was waited for at most, and what was heard.
fn played(s: &Session, threads: usize) -> Result<(u64, f64, Vec<f32>)> {
    FORCED.set(threads);
    let roll = Roll {
        live: vec![0],
        ..Roll::default()
    };
    let (play, mut out) = Playback::simulated_roll(s, 0, false, RATE, None, roll)?;
    let all = all(s);
    all.iter().for_each(|i| i.hurry(100));
    let own = live::find(s.tracks[0].lane.plugin.as_ref().unwrap().uid()).unwrap();
    // The callback of a device is as urgent as the mix where that is allowed.
    rank::resume(AUDIO);
    let block = Duration::from_secs_f64(256. / RATE as f64);
    let began = Instant::now();
    let (mut heard, mut before) = (vec![], 0);
    for k in 0..200 {
        let at = began + block * k;
        let on = k % 20 < 10;
        if k % 10 == 0 {
            let (channel, key) = (0, 60);
            let m = match on {
                true => LiveMidi::On { channel, key, velocity: 100 },
                false => LiveMidi::Off { channel, key },
            };
            assert!(play.strike(track_number(s, 0), m, at));
        }
        heard.extend(out.play(256, at));
        if k == 10 {
            own.held.0.store(0, Relaxed);
            before = own.misses.load(Relaxed);
        }
    }
    rank::relax();
    let late = all[1..].iter().filter(|i| i.misses.load(Relaxed) > 0).count();
    ensure!(late == 0, "{threads} threads: {late} others were late");
    let held = own.held.0.load(Relaxed) as f64 / 1000.;
    Ok((own.misses.load(Relaxed) - before, held, heard))
}
fn hands(s: &Session, cores: usize) -> Result<()> {
    // Whoever else has the core at this moment says nothing about this.
    let most = Duration::from_millis(1);
    let (.., want) = undisturbed(most, || played(s, 1))?;
    assert!(want.iter().any(|x| x.abs() > 0.01));
    for threads in [1, 2, 4] {
        undisturbed(most, || {
            let (missed, held, got) = played(s, threads)?;
            eprintln!("MEASURE {cores} cores, {threads} threads, under keys: at most {held} ms");
            // An ordinary thread may have to wait for the rest of a loaded machine.
            if pool::granted() == Some(true) {
                ensure!(missed == 0, "{threads} threads, {missed} late, at most {held} ms");
                let same = |(a, b): (&f32, &f32)| a.to_bits() == b.to_bits();
                assert_eq!(got.iter().zip(&want).position(|x| !same(x)), None, "{threads}");
            }
            Ok(())
        })?;
    }
    Ok(())
}
/// What is played never answers. It is silent then, and the callback waits no
/// longer than it may.
fn deaf(s: &Session, cores: usize) -> Result<()> {
    FORCED.set(2);
    let roll = Roll {
        live: vec![0, 1],
        ..Roll::default()
    };
    let (play, mut out) = Playback::simulated_roll(s, 0, false, RATE, None, roll)?;
    let all = all(s);
    let (bad, rest) = all.split_first().unwrap();
    rest.iter().for_each(|i| i.hurry(1000));
    bad.hurry(100);
    hear(&mut out, 10);
    // `undisturbed` judges this as well, with plug-ins that start anew.
    let early = bad.misses.load(Relaxed);
    if early > 0 {
        all.iter().for_each(|i| live::retire(i.uid()));
        bail!("late {early} times while it still answered");
    }
    // So long in the mix, and no longer than a block in the callback.
    bad.hurry(20);
    bad.held.0.store(0, Relaxed);
    bad.set(1000, 2.);
    rank::resume(AUDIO);
    let block = Duration::from_secs_f64(256. / RATE as f64);
    let began = Instant::now();
    let mut blocks = 0;
    while !matches!(bad.status(), Status::Failed(_)) {
        out.play(256, Instant::now());
        blocks += 1;
        assert!(began.elapsed() < LONG);
        thread::sleep(Duration::from_millis(5));
    }
    let held = Duration::from_micros(bad.held.0.load(Relaxed));
    eprintln!("MEASURE {cores} cores, no answer under keys: held up for at most {held:?}, {blocks} blocks");
    let room = if pool::granted() == Some(true) { 10 } else { 500 };
    // The other one is heard all the same.
    let (channel, key, velocity) = (0, 60, 100);
    let on = LiveMidi::On { channel, key, velocity };
    assert!(play.strike(track_number(s, 1), on, Instant::now()));
    let sound = hear(&mut out, 20);
    rank::relax();
    assert!(sound.iter().any(|x| x.abs() > 0.01));
    let others: Vec<_> = rest.iter().map(|i| (i.status(), i.misses.load(Relaxed))).collect();
    let well = others.iter().all(|o| *o == (Status::Running, 0));
    live::retire(bad.uid());
    if !well {
        rest.iter().for_each(|i| live::retire(i.uid()));
        bail!("the others: {others:?}");
    }
    ensure!(held < block + Duration::from_millis(room), "held up for {held:?}");
    Ok(())
}
#[test]
fn a_plugin_that_never_answers_does_not_hold_up_who_plays() -> Result<()> {
    allowed("a_plugin_that_never_answers_does_not_hold_up_who_plays");
    let dir = setup();
    let mut s = song(3, 2_000_000)?;
    for t in &mut s.tracks[..2] {
        *t = notes(&[])?;
    }
    put(&mut s, track(0), &studio("break"))?;
    put(&mut s, track(2), &studio("wide"))?;
    play_on(1, "deaf", &mut s, dir.path())?;
    play_on(2, "deaf", &mut s, dir.path())
}
#[test]
fn a_plugin_under_the_hands_answers_while_the_mix_is_busy() -> Result<()> {
    allowed("a_plugin_under_the_hands_answers_while_the_mix_is_busy");
    let dir = setup();
    let mut s = song(7, 200_000)?;
    for i in 1..7 {
        put(&mut s, track(i), &studio("wide"))?;
    }
    s.tracks[0] = notes(&[])?;
    s.tracks[0].lane.plugin = Some(studio("multi"));
    s.settle_plugins();
    play_on(1, "hands", &mut s, dir.path())?;
    play_on(2, "hands", &mut s, dir.path())?;
    play_on(4, "hands", &mut s, dir.path())
}
#[test]
fn the_mix_keeps_no_core_busy_while_it_waits_for_a_plugin() {
    let mut pool = Pool::live(2).unwrap();
    // Two at once. Behind the first come two more that need not wait for the
    // second, and behind all of them the last one.
    let needs = [vec![], vec![], vec![0], vec![0], vec![1, 2, 3]];
    let tasks = Tasks::new(&needs).unwrap();
    for turn in 0..5 {
        let both = Barrier::new(2);
        let caller = thread::current().id();
        let done = Mutex::new(vec![]);
        let before = worked();
        let began = Instant::now();
        pool.run(&tasks, &|i| {
            if i < 2 {
                both.wait();
                // Whichever is not on the calling thread.
                if thread::current().id() != caller {
                    let _away = Away::begin();
                    thread::sleep(Duration::from_millis(100));
                }
            }
            locked(&done).push(i);
        });
        assert!(began.elapsed() >= Duration::from_millis(100));
        let spent = worked() - before;
        assert!(spent < Duration::from_millis(30), "{turn}: {spent:?}");
        let done = locked(&done);
        assert_eq!((done.len(), done.last()), (5, Some(&4)));
    }
}
/// Many short waits in every order, so that nobody misses being woken.
#[test]
fn nobody_who_parks_in_the_middle_of_a_block_is_forgotten() {
    let mut roll = 7u64;
    let mut dice = |n: u64| {
        roll = roll.wrapping_mul(6364136223846793005).wrapping_add(1);
        (roll >> 33) % n
    };
    for threads in [2, 3, 8] {
        let mut pool = Pool::live(threads).unwrap();
        for _ in 0..1000 {
            let count = 1 + dice(12) as usize;
            let mut needs = vec![];
            for i in 0..count {
                let before = (0..dice(3).min(i as u64)).map(|_| dice(i as u64) as usize);
                needs.push(before.collect::<Vec<_>>());
            }
            let naps: Vec<_> = (0..count).map(|_| dice(4) * 15).collect();
            let done = std::sync::atomic::AtomicUsize::new(0);
            pool.run(&Tasks::new(&needs).unwrap(), &|i| {
                if naps[i] > 0 {
                    let _away = Away::begin();
                    thread::sleep(Duration::from_micros(naps[i]));
                }
                done.fetch_add(1, Relaxed);
            });
            assert_eq!(done.load(Relaxed), count);
        }
    }
}
/// One step below whoever waits, an ordinary thread again when it is late, and
/// nothing that is started from there is urgent, too.
#[test]
fn a_thread_is_as_urgent_as_who_waits_for_it_less_one_step() {
    use std::sync::mpsc;
    let right = allowed("a_thread_is_as_urgent_as_who_waits_for_it_less_one_step");
    let (tell, told) = mpsc::channel();
    let (go, wait) = mpsc::channel::<()>();
    let other = thread::spawn(move || {
        tell.send(rank::number()).unwrap();
        while wait.recv().is_ok() {
            // What a thread that is started now begins as.
            tell.send(thread::spawn(rank::relax).join().unwrap())
                .unwrap();
        }
    });
    let number = told.recv().unwrap();
    assert!(number > 0);
    let waits = thread::spawn(move || {
        let mut rank = rank::Rank::new(&number.to_ne_bytes());
        for mine in [0, AUDIO, 0, 80, AUDIO, 1] {
            rank::relax();
            rank::resume(mine);
            rank.raise();
            let want = if right { (mine - 1).max(0) } else { 0 };
            assert_eq!(rank.now(), Some(want), "{mine}");
            go.send(()).unwrap();
            assert_eq!(told.recv().unwrap(), 0, "{mine}");
            rank.lower();
            assert_eq!(rank.now(), Some(0));
        }
        // One that nobody can name is left alone, and the program knows.
        rank::Rank::new(&[]).raise();
    });
    waits.join().unwrap();
    other.join().unwrap();
}
