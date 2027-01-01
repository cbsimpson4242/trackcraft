// SPDX-License-Identifier: GPL-3.0-or-later
//! How long what voices need is kept, and what is made ahead of their notes.
use super::*;

/// A tone in memory.
struct Tone(Arc<[f32]>);
impl Ground for Tone {
    fn read(&self, _: bool, from: i64, out: &mut [f32]) {
        for (i, x) in out.iter_mut().enumerate() {
            let at = usize::try_from(from * 2 + i as i64).ok();
            *x = at.and_then(|k| self.0.get(k)).copied().unwrap_or(0.);
        }
    }
    fn key(&self) -> Vec<i64> {
        vec![self.0.as_ptr() as i64]
    }
    fn size(&self) -> usize {
        size_of_val::<[f32]>(&self.0)
    }
}
fn tone() -> Arc<[f32]> {
    (0..48_000)
        .map(|i| ((i / 2) as f32 * 0.03).xsin() * 0.4)
        .collect()
}
fn kit(wave: &Arc<[f32]>, cents: i32) -> Result<Arc<Kit>> {
    made(wave, Mode::Grain, vec![cents])
}
fn made(wave: &Arc<[f32]>, mode: Mode, cents: Vec<i32>) -> Result<Arc<Kit>> {
    let spec = Spec {
        way: (0, 24_000),
        round: None,
        turned: false,
        style: Style {
            mode,
            ..Style::fresh()
        },
        cents,
        ratios: vec![1.],
    };
    Kit::of(Arc::new(Tone(wave.clone())), spec)
}

/// As when a song is stopped, and played again.
#[test]
fn what_was_worked_out_is_there_when_a_song_plays_again() -> Result<()> {
    let wave = tone();
    let one = kit(&wave, 200)?;
    let was = Arc::downgrade(&one);
    drop(one);
    assert!(was.upgrade().is_some(), "let go of at once");
    assert!(Arc::ptr_eq(&kit(&wave, 200)?, &was.upgrade().unwrap()));
    // Another pitch or another recording is something else.
    assert!(!Arc::ptr_eq(&kit(&wave, 300)?, &was.upgrade().unwrap()));
    assert!(!Arc::ptr_eq(&kit(&tone(), 200)?, &was.upgrade().unwrap()));
    Ok(())
}

#[test]
fn what_is_kept_has_room_for_so_much_and_no_more() -> Result<()> {
    let wave = tone();
    let all: Vec<_> = (0..4).map(|i| kit(&wave, 100 * i)).collect::<Result<_>>()?;
    let size = all[0].size();
    assert!(size >= 48_000 * 4, "{size}");
    let mut shelf = Shelf {
        all: vec![],
        last: vec![],
    };
    let most = size * 2 + size / 2;
    assert!(shelf.keep(&all[0], most).is_empty());
    assert!(shelf.keep(&all[1], most).is_empty());
    // The first was asked for again, so the second goes.
    assert!(shelf.keep(&all[0], most).is_empty());
    let gone = shelf.keep(&all[2], most);
    assert_eq!(gone.len(), 1);
    assert!(Arc::ptr_eq(&gone[0], &all[1]));
    // One that is larger than all the room is not kept, nor does it stay.
    assert_eq!(shelf.keep(&all[3], size / 2).len(), 3);
    assert!(shelf.last.is_empty());
    Ok(())
}

/// What a note begins with is made for what plays, and changes no bit of it.
#[test]
fn notes_sound_the_same_with_and_without_what_is_made_ahead() -> Result<()> {
    let wave = tone();
    let cents: Vec<_> = (-12..=12).map(|k| k * 100).collect();
    let kit = made(&wave, Mode::Stretch, cents.clone())?;
    let play = |cents: i32| -> Result<Vec<[f32; 2]>> {
        let mut player = Player::new(std::slice::from_ref(&kit));
        player.begin(&kit, (cents as f32, 1.), 0.);
        let mut out = vec![];
        for at in (0..23_808).step_by(256) {
            player.fill(at, at + 256)?;
            out.extend((at..at + 256).map(|i| player.frame(i as i64)));
        }
        Ok(out)
    };
    let some = [-1_200, -300, 0, 100, 1_200];
    let plain: Vec<_> = some.into_iter().map(play).collect::<Result<_>>()?;
    let there = || {
        (0..cents.len())
            .filter(|i| kit.heads.get(*i).is_some())
            .count()
    };
    assert_eq!(there(), 0, "nobody plays it yet");
    // An instrument and its voices have one each.
    let (_one, _two) = (kit.clone(), kit.clone());
    // Another test may keep the threads from it that do this in the program.
    kit.wants_heads();
    while let Some((which, _)) = kit.claim() {
        kit.make_heads(which);
    }
    crate::audio::tests::wait("no beginnings", || there() == cents.len());
    for (cents, plain) in some.into_iter().zip(plain) {
        assert!(play(cents)? == plain, "{cents} cents");
        assert!(plain.iter().flatten().any(|x| x.abs() > 0.1));
    }
    Ok(())
}
