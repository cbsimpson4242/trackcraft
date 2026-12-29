// SPDX-License-Identifier: GPL-3.0-or-later
//! A shared session beside what else listens to the playback: the recording of
//! the master, the cue, the crossfader and bounces.
use super::*;
use crate::audio::master::Side;
use crate::studio::{arrange::On, bounce::Way};

/// Ticks until files and bounces are complete. No time passes in the session.
fn finish(a: &mut Studio) -> Result<()> {
    let begin = Instant::now();
    while a.bounce.is_some() || a.master_ending() {
        assert!(begin.elapsed() < Duration::from_secs(60), "{}", a.status);
        std::thread::sleep(Duration::from_millis(2));
        a.tick()?;
    }
    Ok(())
}
fn pair(mine: Session) -> Result<(Room, usize, usize)> {
    let mut room = Room::new();
    let (a, b) = (room.seat(song(120., 120)?, 20.), room.seat(mine, -20.));
    for k in [a, b] {
        room.join(k);
        room.run(2.)?;
    }
    Ok((room, a, b))
}

#[test]
fn a_recording_of_the_master_is_whole_and_holds_another_tempo_off() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let (mut room, a, b) = pair(song(120., 120)?)?;
    room.app(b).shelf.root = Some(dir.path().into());
    room.app(b).master_toggle()?;
    room.app(b).start_playing()?;
    assert!(room.app(b).master_rolling());
    room.run(4.)?;
    room.app(a).tempo_typed(0, "96")?;
    room.run(4.)?;
    assert_eq!(room.app(b).now.session.bpm, 120);
    let why = "Another tempo waits until the recording ends";
    assert_eq!(room.app(b).status, why);
    assert_eq!(room.app(b).live.desk.as_ref().unwrap().len(), 1);
    // The recording ends and playback goes on, now in the other tempo.
    let place = room.app(b).play.as_ref().unwrap().position();
    room.app(b).master_toggle()?;
    finish(room.app(b))?;
    room.run(3.)?;
    assert_eq!(room.app(b).now.session.bpm, 96);
    assert_eq!(room.app(b).live.desk.as_ref().unwrap().len(), 2);
    assert!(room.off(b).abs() < 1.5, "{} ms", room.off(b));
    // Its file has every frame of the time before that.
    let files: Vec<_> = std::fs::read_dir(dir.path().join("Bounces"))?.collect();
    assert_eq!(files.len(), 1);
    let path = files.into_iter().next().unwrap()?.path();
    let wav = hound::WavReader::open(path)?;
    let frames = u64::from(wav.duration());
    assert!(frames >= place && frames < place + 48_000, "{frames} {place}");
    room.app(b).pause()?;
    room.app(b).master_add()?;
    let mut one = room.app(b).now.session.clone();
    one.tracks.remove(0);
    (one.tracks[0].lane.mute, one.tracks[0].lane.volume) = (false, 1.);
    let sound = crate::audio::tests::render(&one)?;
    let left: Vec<f32> = sound.iter().step_by(2).copied().collect();
    let left = &left[..frames as usize - 1];
    let most = left.windows(2).map(|w| (w[1] - w[0]).abs());
    assert!(most.fold(0., f32::max) < 0.012, "a jump in the file");
    let silent = left.chunks(1_000).skip(1);
    let silent = silent.filter(|c| c.len() == 1_000 && c.iter().all(|x| x.abs() < 1e-3));
    assert_eq!(silent.count(), 0);
    Ok(())
}

#[test]
fn cue_and_crossfader_go_on_through_another_tempo() -> Result<()> {
    // Only the cue has the track, and its side of the crossfader is shut.
    let mut mine = song(120., 120)?;
    let lane = &mut mine.tracks[0].lane;
    (lane.routing.cue, lane.routing.side) = (true, Some(Side::A));
    let desk = &mut mine.routing.master;
    (desk.fade, desk.blend, desk.cue) = (1., 1., 1.);
    let (mut room, a, b) = pair(mine)?;
    for k in [a, b] {
        room.app(k).start_playing()?;
        room.run(3.)?;
    }
    room.app(a).tempo_typed(0, "96")?;
    let before = room.seats[b].heard.len();
    room.run(8.)?;
    assert_eq!(room.app(b).now.session.bpm, 96);
    let desk = &room.app(b).now.session.routing.master;
    assert_eq!((desk.fade, desk.blend), (1., 1.));
    let heard = &room.seats[b].heard[before..];
    assert!(heard.len() > 300_000);
    let gap = heard.chunks(500).filter(|c| c.iter().all(|x| x.abs() < 1e-3));
    assert_eq!(gap.count(), 0, "the cue has stopped");
    // On the mix alone nothing is there.
    room.app(b).desk_set(&crate::audio::automation::Param::CueMix, 0.)?;
    room.run(2.)?;
    let heard = &room.seats[b].heard;
    let last = heard[heard.len() - 20_000..].iter().fold(0f32, |m, x| m.max(x.abs()));
    assert!(last < 1e-6, "{last}");
    Ok(())
}

#[test]
fn a_bounce_never_waits_for_the_bar_line() -> Result<()> {
    let bounce = |a: &mut Studio| -> Result<()> {
        (a.now.track, a.now.clip) = (0, 0);
        a.arrange.on = On::Tracks;
        a.bounce_go(Way::Tracks)?;
        finish(a)
    };
    let print = |a: &Studio| -> Result<Vec<f32>> {
        let mut s = a.now.session.clone();
        assert_eq!(s.tracks.len(), 2, "{}", a.status);
        s.tracks.remove(0);
        crate::audio::tests::render(&s)
    };
    let dir = tempfile::tempdir()?;
    let (mut room, a, b) = pair(song(120., 20)?)?;
    room.app(b).shelf.root = Some(dir.path().join("b"));
    room.app(a).start_playing()?;
    room.run(3.3)?;
    // It has been told to play and waits, silent, for the next bar.
    room.app(b).start_playing()?;
    room.run(0.02)?;
    assert!(room.seats[b].heard.iter().all(|x| *x == 0.));
    bounce(room.app(b))?;
    let within = print(room.app(b))?;
    let mut alone = Studio::from_session(song(120., 20)?, "Test".into());
    alone.shelf.root = Some(dir.path().join("alone"));
    bounce(&mut alone)?;
    assert!(within == print(&alone)?);
    // And the playback is with the others all the same.
    room.run(5.)?;
    assert!(room.off(b).abs() < 1.5, "{} ms", room.off(b));
    Ok(())
}
