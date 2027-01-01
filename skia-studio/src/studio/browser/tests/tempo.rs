// SPDX-License-Identifier: GPL-3.0-or-later
//! Files with a tempo of their own are heard in that of the song at once, while
//! nothing of their stretched sound has been written.
use super::*;
use session::{
    library::{Item, Origin, What},
    preset::About,
    stretch::Hold,
    tempo::{parts, Point},
};

/// Four seconds that count eight beats at this tempo.
fn sample(dir: &Path) -> Result<Arc<Item>> {
    let path = dir.join("beat.wav");
    let at = |i: usize| {
        (-((i % 24_000) as f32) / 900.).exp() * if i.is_multiple_of(2) { 0.4 } else { -0.4 }
    };
    let wave: Vec<f32> = (0..192_000).flat_map(|i| [at(i); 2]).collect();
    std::fs::copy(&session::bank::keep(&wave)?.path, &path)?;
    let about = About {
        name: "beat".into(),
        tempo: 120.,
        ..About::default()
    };
    let mut item = Item::new("beat".into(), Origin::File(path), What::Sample, about);
    item.facts.seconds = 4.;
    Ok(Arc::new(item))
}

#[test]
fn a_file_is_heard_in_tempo_before_it_is_stretched() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = open(dir.path())?;
    a.now.session = Session::default();
    let point = |beat, bpm: f64, ramp| Point {
        at: parts(beat),
        bpm: bpm.into(),
        ramp,
    };
    let meters = a.now.session.meters();
    a.now
        .session
        .retime(&[point(0., 100., false), point(4., 80., false)], &meters)?;
    let item = sample(dir.path())?;
    let _hold = Hold::new();
    for fit in [true, false] {
        a.prefs.set.browser.fit = fit;
        a.hear_item(item.clone())?;
        let show = a.browser.hear.made.take().context("nothing to hear")??;
        // Four beats at each of the tempos.
        let want = match fit {
            true => (4. * 60. / 100. + 4. * 60. / 80.) * RATE as f64,
            false => 192_000.,
        };
        assert!(
            (show.frames as f64 - want).abs() < 2.,
            "{} {want}",
            show.frames
        );
        let all = &show.session.tracks;
        assert_eq!(all.iter().any(|t| t.media.pending()), fit);
    }
    // What goes into the project waits for its sound, as before.
    let timed = Some((take::frame_of(&a.now.session), 0));
    let Origin::File(path) = &item.origin else {
        unreachable!()
    };
    let part = take::sample(&item, path, timed, false)?;
    let session::preset::content::Matter::Audio(media) = &part.matter else {
        unreachable!()
    };
    assert!(!media.pending());
    Ok(())
}
