// SPDX-License-Identifier: GPL-3.0-or-later
//! The strip with the whole song, for songs of many tracks.
use super::*;
use crate::{session::RATE, studio::shell_tests::*};
use anyhow::Result;
use skia_safe::{surfaces, PictureRecorder, Rect as Area};

/// Tracks that are full of short clips, in many colours, some of them muted.
fn song(tracks: usize) -> Result<crate::studio::Studio> {
    let mut a = wide(tracks)?;
    for (i, t) in song_in(&mut a).tracks.iter_mut().enumerate() {
        let mut c = t.lane.clips[0].clone();
        c.len = c.len.min(RATE as u64 / 4);
        t.lane.clips = (0..40)
            .map(|k| {
                let mut c = c.clone();
                c.start = (k * 7 + i as u64 % 5) * RATE as u64 / 3;
                c
            })
            .collect();
        t.lane.mute = i % 7 == 3;
    }
    Ok(a)
}
const SIZE: (i32, i32) = (1100, 24);
/// What is seen of the tracks at a scale, drawn in one way or the other.
fn seen(a: &crate::studio::Studio, scale: f32, sheet: bool) -> Vec<u8> {
    let fonts = fonts();
    let (w, h) = ((SIZE.0 as f32 * scale) as i32, (SIZE.1 as f32 * scale) as i32);
    let mut surface = surfaces::raster_n32_premul((w, h)).unwrap();
    let canvas = surface.canvas();
    canvas.scale((scale, scale));
    let mut hits = vec![];
    let mut d = Draw {
        canvas,
        fonts: &fonts,
        hits: &mut hits,
        sx: scale,
        sy: scale,
    };
    let v = a.view();
    let (left, wide, tall) = (40., 1000., 17.);
    let end = v.studio.strip_end() as f64;
    let at = |f: f64| left + (f / end) as f32 * wide;
    d.clip(left, 3., wide, tall);
    match sheet {
        true => material(&mut d, &v, 3., tall, wide, &at),
        false => rows(&mut d, &v, (3., tall, wide), &at, None),
    }
    d.restore();
    let image = surface.image_snapshot();
    image.peek_pixels().unwrap().bytes().unwrap().to_vec()
}
#[test]
fn many_tracks_look_as_if_each_was_drawn() -> Result<()> {
    for tracks in [3, 30, 90, 400] {
        let a = song(tracks)?;
        for scale in [1., 1.25, 1.5, 2.] {
            let (one, other) = (seen(&a, scale, true), seen(&a, scale, false));
            let apart = one.chunks(4).zip(other.chunks(4)).filter(|(a, b)| a != b);
            assert_eq!(apart.count(), 0, "{tracks} tracks at {scale}");
            assert!(one.iter().any(|b| *b != one[0]), "Something is drawn");
        }
    }
    Ok(())
}
/// What has to be drawn for a window follows what can be seen in it. Each of a
/// thousand tracks used to be drawn on the dozen rows of the strip.
#[test]
fn a_picture_takes_no_longer_for_more_tracks() -> Result<()> {
    let fonts = fonts();
    let strokes = |tracks: usize| -> Result<usize> {
        let a = song(tracks)?;
        let mut recorder = PictureRecorder::new();
        let canvas = recorder.begin_recording(Area::from_wh(1440., 900.), false);
        let mut hits = vec![];
        let mut d = Draw {
            canvas,
            fonts: &fonts,
            hits: &mut hits,
            sx: 1.,
            sy: 1.,
        };
        crate::workspace::draw(&mut d, &a.view(), 1440., 900.);
        let picture = recorder.finish_recording_as_picture(None).unwrap();
        Ok(picture.approximate_op_count())
    };
    let (few, many) = (strokes(40)?, strokes(1_000)?);
    assert!(many < few * 3, "{few} strokes for 40 tracks and {many} for 1000");
    Ok(())
}
