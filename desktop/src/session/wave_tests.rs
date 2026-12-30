// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

const PLAIN: u64 = (u32::MAX as u64 - 60) / FRAME;

fn sample(i: u64) -> f32 {
    (i % 1_000) as f32 / 1_000. - 0.5
}
fn filled(mut w: Writer, frames: u64) -> Result<(u64, u64)> {
    (0..frames * 2).try_for_each(|i| w.write_sample(sample(i)))?;
    assert_eq!(w.frames(), frames);
    w.finalize()
}

/// Until 4 GiB nothing has changed, neither the files nor their heads.
#[test]
fn short_files_are_what_they_always_were() -> Result<()> {
    let old = NamedTempFile::new()?;
    let mut w = WavWriter::new(old.reopen()?, spec())?;
    (0..2_000).try_for_each(|i| w.write_sample(sample(i)))?;
    w.finalize()?;
    let old = std::fs::read(old.path())?;
    let new = NamedTempFile::new()?;
    let (bytes, data) = filled(Writer::new(new.reopen()?, 5)?, 1_000)?;
    assert_eq!(bytes, old.len() as u64);
    assert!(std::fs::read(new.path())? == old);
    assert!(head(1_000)? == old[..data as usize]);
    assert_eq!(frames_in(bytes)?, 1_000);
    let found = open(new.path())?;
    assert_eq!((found.data, found.frames, found.whole()?), (data, 1_000, true));
    // Half a frame is not audio.
    let mut w = Writer::new(new.reopen()?, 0)?;
    w.write_sample(0.)?;
    assert!(w.finalize().is_err());
    Ok(())
}

/// The last file of the old form, the first of the new one, and a whole day.
/// Nothing but their ends is written, so they take no room.
#[test]
fn files_change_their_form_where_a_wav_file_ends() -> Result<()> {
    for (frames, long) in [(PLAIN, false), (PLAIN + 1, true), (MAX_MEDIA, true)] {
        let head = head(frames)?;
        assert_eq!(head.starts_with(b"RF64"), long);
        let bytes = head.len() as u64 + frames * 8;
        assert_eq!(frames_in(bytes)?, frames);
        assert!(head.len().is_multiple_of(4), "samples are mapped as they are");
        let file = NamedTempFile::new()?;
        file.as_file().write_all_at(&head, 0)?;
        file.as_file().set_len(bytes)?;
        let end = [0.25f32, -0.5].map(f32::to_le_bytes).concat();
        file.as_file().write_all_at(&end, bytes - 8)?;
        let found = open(file.path())?;
        assert_eq!((found.data, found.frames), (head.len() as u64, frames));
        assert!(found.whole()?);
        let mut out = [0.; 4];
        media::Reader::plain(found).read(frames - 2, &mut out)?;
        assert_eq!(out, [0., 0., 0.25, -0.5]);
        // Other programs' files of this form are read the same way.
        let made = decode::open(file.path())?.context("a WAV file")?;
        assert_eq!(made.info().frames, Some(frames));
        // One that was cut off says so before anything is made ready for it.
        file.as_file().set_len(bytes - 8)?;
        assert!(!open(file.path())?.whole()?);
        let e = inspect(file.path(), None).err().unwrap();
        assert!(e.to_string().contains("Incomplete stereo audio"), "{e:#}");
    }
    let over = head(MAX_MEDIA + 1)?;
    let file = NamedTempFile::new()?;
    file.as_file().write_all_at(&over, 0)?;
    file.as_file().set_len(over.len() as u64 + (MAX_MEDIA + 1) * 8)?;
    let e = inspect(file.path(), None).err().unwrap();
    assert!(e.to_string().contains("Invalid or empty"), "{e:#}");
    Ok(())
}

/// Sizes that no file can have, and forms that are not ours.
#[test]
fn damaged_long_files_are_refused_without_room_for_them() -> Result<()> {
    let good = head(MAX_MEDIA)?;
    let file = NamedTempFile::new()?;
    let check = |edit: &dyn Fn(&mut Vec<u8>)| -> Result<()> {
        let mut b = good.clone();
        edit(&mut b);
        b.extend([0; 64]);
        std::fs::write(file.path(), &b)?;
        let mut made = None;
        let most = crate::audio::device_tests::largest(|| {
            made = Some(inspect(file.path(), None));
        });
        assert!(made.unwrap().is_err());
        assert!(most < 1 << 20, "{most} bytes at once");
        Ok(())
    };
    check(&|_| ())?;
    check(&|b| b[28..36].fill(0xff))?;
    check(&|b| b[28..36].copy_from_slice(&(MAX_MEDIA * 8).to_le_bytes()))?;
    check(&|b| b[12..16].copy_from_slice(b"JUNK"))?;
    check(&|b| b[16] = 4)?;
    check(&|b| b[52..56].fill(0xff))?;
    check(&|b| b[58] = 1)?;
    check(&|b| b[8] = b'X')?;
    check(&|b| b.truncate(50))?;
    check(&|b| b.truncate(9))?;
    Ok(())
}

/// Files that are read while they are written keep their samples in place, and
/// one that gets longer than was thought makes room.
#[test]
fn room_for_real_sizes_is_held_or_made() -> Result<()> {
    let file = NamedTempFile::new()?;
    let (bytes, data) = filled(Writer::steady(file.reopen()?)?, 700)?;
    assert_eq!(bytes, file.path().metadata()?.len());
    let read = |path: &Path| -> Result<Vec<f32>> {
        let mut wav = WavReader::open(path)?;
        Ok(wav.samples::<f32>().collect::<hound::Result<_>>()?)
    };
    let want: Vec<f32> = (0..1_400).map(sample).collect();
    // Anything that knows WAV files can read it.
    assert!(read(file.path())? == want);
    assert_eq!(open(file.path())?.data, data);
    // Make room in a small file, in pieces and in one.
    let file = NamedTempFile::new()?;
    let mut w = Writer::new(file.reopen()?, 0)?;
    (0..1_400).try_for_each(|i| w.write_sample(sample(i)))?;
    w.make_room()?;
    w.flush()?;
    assert!(read(file.path())? == want);
    // Past 4 GiB, with a hole where nobody wrote.
    let file = NamedTempFile::new()?;
    let mut w = Writer::steady(file.reopen()?)?;
    w.write_sample(0.5)?;
    w.write_sample(-0.5)?;
    w.flush()?;
    w.out.seek_relative(PLAIN as i64 * 8)?;
    w.samples += PLAIN * 2;
    w.write_sample(0.25)?;
    w.write_sample(-0.25)?;
    let (bytes, data) = w.finalize()?;
    assert_eq!(bytes, file.path().metadata()?.len());
    let found = open(file.path())?;
    assert_eq!((found.data, found.frames), (data, PLAIN + 2));
    let mut r = media::Reader::plain(found);
    let mut out = [0.; 2];
    r.read(0, &mut out)?;
    assert_eq!(out, [0.5, -0.5]);
    r.read(PLAIN + 1, &mut out)?;
    assert_eq!(out, [0.25, -0.25]);
    let mut all = [0; 104];
    file.as_file().read_exact_at(&mut all, 0)?;
    assert!(all[..] == head(PLAIN + 2)?);
    Ok(())
}

/// Four hours: a source that no plain file holds goes into a project and comes
/// back, and what is behind the old end is heard.
#[test]
#[ignore = "writes a file of eleven gigabytes for a moment"]
fn a_track_of_four_hours_saves_reopens_and_plays() -> Result<()> {
    let frames = u64::from(RATE) * 3600 * 4;
    let file = NamedTempFile::new()?;
    let mut w = Writer::new(file.reopen()?, 0)?;
    // It was not known that it gets so long.
    assert!(!w.room);
    w.flush()?;
    let end: Vec<f32> = (0..4_000).map(sample).collect();
    w.out.seek_relative((frames as i64 - 2_000) * 8)?;
    w.samples += (frames - 2_000) * 2;
    end.iter().try_for_each(|x| w.write_sample(*x))?;
    w.finalize()?;
    let media = Arc::new(inspect(file.path(), None)?);
    assert_eq!(media.frames, frames);
    let mut s = Session::default();
    s.tracks.push(Track::whole("Long".into(), media));
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("long.tcs");
    s.save(&path, false)?;
    let open = Session::open(&path)?;
    std::fs::remove_file(&path)?;
    assert_eq!(open.tracks[0].media.frames, frames);
    assert!(open.tracks[0].media.samples(frames - 2_000, 2_000)? == end);
    assert!(open.tracks[0].media.peaks == s.tracks[0].media.peaks);
    let from = frames - 3_000;
    let a = crate::audio::tests::excerpt(&s, from, 3_000)?;
    let b = crate::audio::tests::excerpt(&open, from, 3_000)?;
    assert!(a == b && a[..1_900].iter().all(|x| *x == 0.));
    assert!(a[2_100..].iter().any(|x| x.abs() > 0.1));
    Ok(())
}
