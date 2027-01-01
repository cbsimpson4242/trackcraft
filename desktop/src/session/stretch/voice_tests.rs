// SPDX-License-Identifier: GPL-3.0-or-later
//! How long what voices need is kept.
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
    (0..48_000).map(|i| ((i / 2) as f32 * 0.03).xsin() * 0.4).collect()
}
fn kit(wave: &Arc<[f32]>, cents: i32) -> Result<Arc<Kit>> {
    let spec = Spec {
        way: (0, 24_000),
        round: None,
        turned: false,
        style: Style {
            mode: Mode::Grain,
            ..Style::fresh()
        },
        cents: vec![cents],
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
    assert!(Arc::ptr_eq(&gone[0].1, &all[1]));
    // One that is larger than all the room is not kept, nor does it stay.
    assert_eq!(shelf.keep(&all[3], size / 2).len(), 3);
    assert!(shelf.last.is_empty());
    Ok(())
}
