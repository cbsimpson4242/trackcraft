// SPDX-License-Identifier: GPL-3.0-or-later
//! Recordings of the master that begin and end while nothing plays, with
//! several runs in them, and what their files are called.
use super::super::master::Holds;
use super::*;
use crate::studio::control::read_at;

/// The frames of a file, left and right.
fn read(path: &Path) -> Result<Vec<[f32; 2]>> {
    let mut t = session::import(path)?;
    t.lane.volume = 1.;
    let all = sound(&Session {
        tracks: vec![t],
        master: 1.,
        ..Session::default()
    })?;
    Ok(all.chunks_exact(2).map(|f| [f[0], f[1]]).collect())
}
fn name(path: &Path) -> String {
    path.file_name().unwrap().to_string_lossy().into()
}
fn shown(a: &Studio) -> String {
    a.master_row().value
}

#[test]
fn it_begins_and_ends_while_nothing_plays() -> Result<()> {
    let mut a = Rig::new()?;
    // On and off again, without a sound: nothing is left behind.
    a.master_toggle()?;
    assert!(a.play.is_none() && a.master_told().0);
    assert_eq!(shown(&a), "Waits for Play");
    a.master_toggle()?;
    a.wait()?;
    assert_eq!((a.files("Bounces").len(), a.files("Takes").len()), (0, 0));
    // Two runs with some time between them.
    a.master_toggle()?;
    a.cursor = 0;
    a.start_playing()?;
    let one = a.play(20_000)?;
    a.pause()?;
    let paused = Instant::now();
    assert!(!a.master_rolling() && !a.master_ending() && a.master_told().0);
    assert!(shown(&a).ends_with(", waits"), "{}", shown(&a));
    // Controllers are told, too, and how long it is.
    let long = a.master_told().1;
    assert!(long.starts_with("0:00.") && long != "0:00.0", "{long}");
    let on = read_at(&mut a.a, "transport.master");
    assert_eq!(read_at(&mut a.a, "transport.master_time"), long);
    // A crash now would cost neither of them.
    assert_eq!((a.files("Bounces").len(), a.files("Takes").len()), (1, 1));
    std::thread::sleep(Duration::from_millis(300));
    a.tick()?;
    a.cursor = 10_000;
    a.start_playing()?;
    let least = paused.elapsed().as_secs_f64();
    let two = a.play(15_000)?;
    a.pause()?;
    // It ends without the transport, too.
    a.master_toggle()?;
    assert!(a.master_ending() && !a.master_told().0);
    assert_ne!(read_at(&mut a.a, "transport.master"), on);
    assert_eq!(read_at(&mut a.a, "transport.master_time"), "");
    a.wait()?;
    assert!(a.status.starts_with("Recorded 0:01.") && a.status.contains("in 2 runs"), "{}", a.status);
    let files = a.files("Bounces");
    assert_eq!((files.len(), a.files("Takes").len()), (1, 0));
    assert_eq!(name(&files[0]), "Song master 1.wav");
    let all = read(&files[0])?;
    let left: Vec<f32> = all.iter().map(|f| f[0]).collect();
    near(&left[..19_000], &one[..19_000], 1e-4);
    // The pause is as long as it was, and silent.
    let quiet = left[19_000..].windows(4_000).position(|w| w.iter().all(|x| *x == 0.));
    let quiet = 19_000 + quiet.context("no pause")?;
    let still = left[quiet..].iter().take_while(|x| **x == 0.).count();
    let wait = still as f64 / f64::from(RATE);
    assert!(wait > 0.25 && wait < least + 0.5, "{wait} s of {least}");
    let from = quiet + still;
    let begins = two.iter().position(|x| *x != 0.).context("silence")?;
    near(&left[from..from + 10_000], &two[begins..begins + 10_000], 1e-4);
    // It goes where the first run began.
    a.master_add()?;
    let l = &a.now.session.tracks[2].lane;
    assert_eq!((l.clips[0].start, l.clips[0].len), (0, all.len() as u64));
    Ok(())
}

#[test]
fn pauses_can_be_left_out_and_each_run_can_have_a_file() -> Result<()> {
    let mut a = Rig::new()?;
    let run = |a: &mut Rig| -> Result<()> {
        a.cursor = 0;
        a.start_playing()?;
        a.play(12_000)?;
        a.pause()?;
        std::thread::sleep(Duration::from_millis(120));
        Ok(())
    };
    let holds = |a: &Rig| a.bouncer().holds;
    a.perform(commands::index("master.holds"))?;
    assert_eq!(holds(&a), Holds::Tight);
    a.master_toggle()?;
    run(&mut a)?;
    run(&mut a)?;
    a.master_toggle()?;
    a.wait()?;
    let left: Vec<f32> = read(&a.files("Bounces")[0])?.iter().map(|f| f[0]).collect();
    let still = left.windows(4_000).filter(|w| w.iter().all(|x| *x == 0.));
    assert_eq!(still.count(), 0, "no pause is in it");
    // Choosing files for each run ends what was open.
    a.master_toggle()?;
    run(&mut a)?;
    assert!(!a.master_ending());
    a.perform(commands::index("master.holds"))?;
    assert_eq!(holds(&a), Holds::Run);
    a.wait()?;
    assert_eq!(a.files("Bounces").len(), 2);
    run(&mut a)?;
    a.wait()?;
    run(&mut a)?;
    a.wait()?;
    assert_eq!((a.files("Bounces").len(), a.files("Takes").len()), (4, 0));
    a.master_holds(-1)?;
    a.master_holds(-1)?;
    assert_eq!(holds(&a), Holds::All);
    // Closing the window waits for what is open.
    run(&mut a)?;
    a.saved = a.now.id;
    assert!(!a.quit()?);
    a.wait()?;
    a.tick()?;
    assert!(a.finished());
    assert_eq!((a.files("Bounces").len(), a.files("Takes").len()), (5, 0));
    Ok(())
}

#[test]
fn it_is_called_like_an_export() -> Result<()> {
    let mut a = Rig::new()?;
    a.a.now.session.add_flag(5_000, "Second verse")?;
    a.a.shelf.settings.export.files = "{project}, {marker}".into();
    let record = |a: &mut Rig, at: u64| -> Result<()> {
        a.master_toggle()?;
        a.cursor = at;
        a.start_playing()?;
        a.play(6_000)?;
        a.pause()?;
        a.master_toggle()?;
        a.wait()
    };
    // Ahead of the first marker there is none, and behind it there is.
    record(&mut a, 0)?;
    record(&mut a, 7_000)?;
    record(&mut a, 7_000)?;
    let mut all: Vec<_> = a.files("Bounces").iter().map(|p| name(p)).collect();
    all.sort();
    let want = ["Song, Second verse 2.wav", "Song, Second verse.wav", "Song.wav"];
    assert_eq!(all, want);
    // Names that cannot be read never keep the music from being recorded.
    a.a.shelf.settings.export.files = "{nothing}".into();
    record(&mut a, 0)?;
    let all: Vec<_> = a.files("Bounces").iter().map(|p| name(p)).collect();
    assert!(all.len() == 4 && all.contains(&"Song master 1.wav".into()), "{all:?}");
    Ok(())
}
