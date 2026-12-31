// SPDX-License-Identifier: GPL-3.0-or-later
//! Tracks that hold clips of both kinds, held against the same clips on two
//! tracks: every edit has to leave each kind as it leaves it there.
use super::*;
use crate::audio::{stage_tests, tests::render};
use crate::session::{
    clips::Looping,
    takes::{Pass, Take},
};
use serde_json::Value;

const BEAT: u64 = 24_000;
const BAR: u64 = BEAT * 4;

pub(in crate::session) fn keys() -> Result<Track> {
    let notes = (0..16).map(|i| (i as u8, 48 + (i * 5 % 24) as u8, 90)).collect();
    let mut t = synth(120, notes, Voice::Saw, 0)?;
    t.adopt()?;
    let c = t.lane.clips[0].clone();
    t.lane.clips = vec![
        Clip {
            len: BEAT * 3,
            ..c.clone()
        },
        Clip {
            start: BAR * 2,
            ..c
        },
    ];
    Ok(t)
}
pub(in crate::session) fn sounds() -> Result<Track> {
    let mut t = create("Sounds".into(), |w| {
        (0..BAR * 4).try_for_each(|i| Ok(w.write_sample((i * 7919 % 2003) as f32 / 4_000.)?))
    })?;
    let c = t.lane.clips[0].clone();
    let part = |start, offset, len| Clip {
        start,
        offset,
        len,
        ..c.clone()
    };
    t.lane.clips = vec![part(BEAT, 5_000, BAR), part(BAR * 2 + 777, 0, BEAT * 3)];
    t.lane.clips[0].fade_in = Some((5_000, 9_000));
    Ok(t)
}
pub(in crate::session) fn song(tracks: Vec<Track>) -> Session {
    Session {
        tracks,
        bpm: 120.into(),
        master: 1.,
        ..Session::default()
    }
}
pub(in crate::session) fn mixed() -> Result<Session> {
    let mut t = keys()?;
    t.join_kinds(sounds()?, 120.into())?;
    Ok(song(vec![t]))
}
pub(in crate::session) fn bytes(s: &Session) -> Result<Vec<u8>> {
    let mut out = vec![];
    s.write_to(&mut out)?;
    Ok(out)
}
/// What stands in the edit list of a project file.
fn list(file: &[u8]) -> Result<Value> {
    let size = u64::from_le_bytes(file[8..16].try_into()?) as usize;
    Ok(serde_json::from_slice(&file[16..16 + size])?)
}
/// The same file with something else in its edit list.
fn relisted(file: &[u8], change: impl FnOnce(&mut Value)) -> Result<Vec<u8>> {
    let size = u64::from_le_bytes(file[8..16].try_into()?) as usize;
    let mut list = list(file)?;
    change(&mut list);
    let text = serde_json::to_vec(&list)?;
    let mut out = file[..8].to_vec();
    out.extend((text.len() as u64).to_le_bytes());
    out.extend(text);
    out.extend(&file[16 + size..]);
    Ok(out)
}
pub(in crate::session) fn opened(file: &[u8]) -> Result<Session> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("mixed.tcs");
    std::fs::write(&path, file)?;
    Session::open(&path)
}
pub(in crate::session) fn told(s: &Session) -> Vec<Kind> {
    let t = &s.tracks[0];
    t.lane.clips.iter().map(|c| t.kind(c)).collect()
}

// ------------------------------------------------------------------ the file

/// Nothing is said about kinds while no track mixes them, and nothing is read
/// into a project that does not say so.
#[test]
fn projects_without_mixed_tracks_are_stored_as_before() -> Result<()> {
    for (name, file) in stage_tests::files()? {
        let mut s = opened(&file)?;
        let before = bytes(&s)?;
        assert!(!s.tracks.iter().any(|t| t.lane.mixed()), "{name}");
        s.settle_kinds();
        let bpm = s.pace();
        for t in &mut s.tracks {
            if !t.takes_notes() {
                // Room for the other kind goes again if nothing comes of it.
                let was = t.lane.has_appended_audio;
                t.make_room(Kind::Notes, bpm)?;
                t.settle_kinds();
                // Without notes this says nothing.
                t.lane.has_appended_audio = was;
            }
        }
        let after = bytes(&s)?;
        assert_eq!(list(&after)?, list(&before)?, "{name}");
        assert!(after == before, "{name}");
        let words = list(&before)?.to_string();
        for word in ["\"tapes\"", "\"audio\":true", "\"past\""] {
            assert!(!words.contains(word), "{name}: {word}");
        }
    }
    Ok(())
}
#[test]
fn a_mixed_track_comes_back_from_its_file() -> Result<()> {
    let s = mixed()?;
    let file = bytes(&s)?;
    let back = opened(&file)?;
    assert_eq!(back.tracks[0].lane, s.tracks[0].lane);
    assert!(bytes(&back)? == file);
    assert!(render(&back)? == render(&s)?);
    // It has the mark that its notes give it, as before.
    assert_eq!(&file[..8], PHRASED);
    let mut plain = song(vec![keys()?]);
    assert_eq!(&bytes(&plain)?[..8], PHRASED);
    // In a slot alone as well.
    let from = sounds()?;
    plain.paste_slot(&from, &from.lane.clips[1], 0, 3)?;
    let back = opened(&bytes(&plain)?)?;
    let l = &back.tracks[0].lane;
    assert!(l.slot(3).unwrap().audio && !l.mixed() || l.mixed());
    assert_eq!(l, &plain.tracks[0].lane);
    Ok(())
}
/// An earlier build refuses words that it does not know. Every mixed project
/// has two of them, each of which is enough, and none of them can be missing.
#[test]
fn an_earlier_build_refuses_a_mixed_project() -> Result<()> {
    // What the edit list and a clip had before there were mixed tracks.
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    #[allow(dead_code)] // Only which words it takes matters, not what they hold.
    struct Before {
        #[serde(default)]
        notes: Option<Value>,
        start: u64,
        offset: u64,
        len: u64,
        #[serde(default)]
        silent: Value,
        #[serde(default)]
        fade_in: Value,
        #[serde(default)]
        fade_out: Value,
        #[serde(default)]
        curves: Value,
        #[serde(default)]
        cue: Value,
        #[serde(default)]
        level: Value,
    }
    let one = song(vec![keys()?]);
    let two = song(vec![keys()?, sounds()?]);
    let old = |s: &Session| -> Result<(Vec<String>, Vec<Value>)> {
        let all = list(&bytes(s)?)?;
        let words = all.as_object().context("no list")?.keys().cloned().collect();
        let mut clips = vec![];
        for t in all["tracks"].as_array().context("no tracks")? {
            clips.extend(t[0]["clips"].as_array().context("no clips")?.clone());
        }
        Ok((words, clips))
    };
    let known = |c: &Value| serde_json::from_value::<Before>(c.clone()).is_ok();
    for s in [&one, &two] {
        assert!(old(s)?.1.iter().all(known));
    }
    let (words, clips) = old(&mixed()?)?;
    let new: Vec<_> = words.iter().filter(|w| !old(&two).unwrap().0.contains(w)).collect();
    assert_eq!(new, ["tapes"]);
    assert_eq!(clips.iter().filter(|c| !known(c)).count(), 2);
    // The list itself refuses any word that it does not know.
    let file = relisted(&bytes(&two)?, |l| {
        l["reels"] = l["tracks"].clone();
    })?;
    assert!(opened(&file).is_err());
    Ok(())
}
#[test]
fn files_that_contradict_themselves_are_refused() -> Result<()> {
    let good = bytes(&mixed()?)?;
    assert!(opened(&relisted(&good, |_| {})?).is_ok());
    type Change = fn(&mut Value);
    let bad: [(&str, Change); 8] = [
        ("no tape", |l| {
            l.as_object_mut().unwrap().remove("tapes");
        }),
        ("a tape of no track", |l| l["tapes"][0][0] = 1.into()),
        ("two of them", |l| {
            let one = l["tapes"][0].clone();
            l["tapes"].as_array_mut().unwrap().push(one);
        }),
        ("one that is too long", |l| l["tapes"][0][1] = u64::MAX.into()),
        ("one that is cut short", |l| l["tapes"][0][1] = 100.into()),
        ("a tape that nothing plays", |l| {
            for c in l["tracks"][0][0]["clips"].as_array_mut().unwrap() {
                c.as_object_mut().unwrap().remove("audio");
            }
        }),
        ("a clip past its end", |l| {
            l["tracks"][0][0]["clips"][1]["offset"] = (BAR * 9).into();
            l["tracks"][0][0]["clips"][2]["offset"] = (BAR * 9).into();
            l["tracks"][0][0]["clips"][3]["offset"] = (BAR * 9).into();
        }),
        ("audio that has notes", |l| {
            for c in l["tracks"][0][0]["clips"].as_array_mut().unwrap() {
                c["audio"] = true.into();
            }
        }),
    ];
    for (what, change) in bad {
        assert!(opened(&relisted(&good, change)?).is_err(), "{what}");
    }
    Ok(())
}

// --------------------------------------------------------------------- edits

type Edit = fn(&mut Session, &[(usize, usize)]) -> Result<()>;

/// An edit of all clips of a track leaves the same clips of each kind, and the
/// same sound, as the edit of the same clips on two tracks.
#[test]
fn edits_leave_each_kind_as_on_tracks_of_their_own() -> Result<()> {
    let edits: [(&str, Edit); 14] = [
        ("nothing", |_, _| Ok(())),
        ("moved", |s, all| {
            s.move_clips(all, 12_345, Some, false).map(|_| ())
        }),
        ("copied", |s, all| {
            s.move_clips(all, BAR as i64 * 4, Some, true).map(|_| ())
        }),
        ("cut", |s, all| s.split_clips(all, BEAT * 2).map(|_| ())),
        ("shorter", |s, all| s.resize_clips(all, false, -9_000)),
        ("from later on", |s, all| s.resize_clips(all, true, 6_000)),
        ("slipped", |s, all| s.slip_clips(all, 4_000)),
        ("first ones gone", |s, all| {
            let first = |p: &&(usize, usize)| s.tracks[p.0].lane.clips[p.1].start < BAR;
            let first: Vec<_> = all.iter().filter(first).copied().collect();
            s.delete_clips(&first).map(|_| ())
        }),
        ("a stretch gone", |s, _| s.clear_range((BEAT, BEAT * 3), None).map(|_| ())),
        ("time taken out", |s, _| s.delete_range((BEAT, BEAT * 3), None)),
        ("time put in", |s, _| s.insert_range(BEAT * 2, BAR, None)),
        ("a stretch twice", |s, _| s.duplicate_range((0, BAR), None)),
        ("another tempo", |s, _| {
            s.set_bpm(0, 90.into())?;
            s.refit(&stretch::Progress::default())
        }),
        ("looped", |s, all| s.loop_clips(all, Looping::Shown)),
    ];
    for (what, edit) in edits {
        let mut one = mixed()?;
        let mut two = song(vec![keys()?, sounds()?]);
        let all = |s: &Session| -> Vec<(usize, usize)> {
            let tracks = s.tracks.iter().enumerate();
            tracks.flat_map(|(i, t)| (0..t.lane.clips.len()).map(move |j| (i, j))).collect()
        };
        let (a, b) = (all(&one), all(&two));
        edit(&mut one, &a).with_context(|| what.to_string())?;
        edit(&mut two, &b).with_context(|| what.to_string())?;
        for (kind, i) in [(Kind::Notes, 0), (Kind::Audio, 1)] {
            let half = one.tracks[0].half(kind, 120.into())?;
            let mut want = two.tracks[i].clone();
            want.adopt()?;
            let place = |c: &Clip| (c.start, c.len, c.offset, c.fade_in, c.silent);
            let of = |t: &Track| t.lane.clips.iter().map(place).collect::<Vec<_>>();
            assert_eq!(of(&half), of(&want), "{what}: {kind:?}");
            let alone = |t: Track| {
                let mut s = song(vec![t]);
                s.bpm = one.bpm;
                render(&s)
            };
            let told = || format!("{what}: {kind:?}");
            let (a, b) = (alone(half), alone(want));
            assert!(a.with_context(told)? == b.with_context(told)?, "{}", told());
        }
        opened(&bytes(&one)?).with_context(|| what.to_string())?;
    }
    Ok(())
}
/// Any clip goes to any track. What it holds goes with it.
#[test]
fn clips_go_to_tracks_of_any_kind_and_back() -> Result<()> {
    let mut s = song(vec![keys()?, sounds()?]);
    let before = bytes(&s)?;
    let sound = render(&s)?;
    // Audio among the notes sounds as it did.
    let at = s.move_clips(&[(1, 0)], 0, |_| Some(0), false)?;
    assert_eq!(at, [(0, 2)]);
    let t = &s.tracks[0];
    assert!(t.lane.mixed() && t.sound_at(2) && t.lane.keys(&t.lane.clips[0]));
    assert!(s.tracks[1].tape.is_none() && !s.tracks[1].takes_notes());
    let near = |a: &[f32], b: &[f32]| {
        a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a - b).abs() < 3e-7)
    };
    assert!(near(&render(&s)?, &sound));
    // Back again nothing is left of it but the order of the audio.
    s.move_clips(&at, 0, |_| Some(1), false)?;
    assert!(s.tracks[0].tape.is_none());
    assert_eq!(s.tracks[0].lane, song(vec![keys()?]).tracks[0].lane);
    assert!(render(&s)? == sound);
    // Notes among audio wait for an instrument.
    let mut s = opened(&before)?;
    let at = s.move_clips(&[(0, 0)], 0, |_| Some(1), false)?;
    let t = &s.tracks[1];
    assert!(t.lane.mixed() && t.lane.mute_keys() && t.lane.keys(&t.lane.clips[at[0].1]));
    let mut quiet = opened(&before)?;
    quiet.delete_clips(&[(0, 0)])?;
    assert!(near(&render(&s)?, &render(&quiet)?));
    // An instrument wakes them, whichever way it came.
    let old = s.tracks[1].clone();
    let mut seq = s.tracks[1].sequence()?;
    seq.instrument = Instrument::Drums;
    s.resequence(1, seq, Voice::Saw, 0)?;
    s.tracks[1].wake_keys(&old);
    assert!(!s.tracks[1].lane.mute_keys());
    s.move_clips(&at, 0, |_| Some(0), false)?;
    Ok(())
}

// ----------------------------------------------------------------- recording

fn struck(start: u64, len: u64, keys: &[u8]) -> Pass {
    let note = |(k, key): (usize, &u8)| Note {
        tick: k as u32 * PPQ,
        key: *key,
        len: PPQ / 2,
        velocity: 90,
        expression: Default::default(),
        ops: Default::default(),
    };
    Pass {
        start,
        len,
        take: Take {
            notes: keys.iter().enumerate().map(note).collect(),
            ..Take::default()
        },
        over: false,
    }
}
fn heard(s: &mut Session, start: u64, len: u64, x: f32) -> Result<Pass> {
    let fill = |_, out: &mut [f32]| {
        out.fill(x);
        Ok(())
    };
    let from = s.tracks[0].append_audio(len, fill)?;
    Ok(Pass {
        start,
        len,
        take: Take {
            from: Some(from),
            ..Take::default()
        },
        over: false,
    })
}
/// Notes and audio of one recording become two clips. Each has its own takes,
/// which are chosen from without the other.
#[test]
fn both_kinds_are_recorded_at_once_and_comped_apart() -> Result<()> {
    let mut empty = keys()?;
    empty.lane.clips = vec![Clip::blank()];
    let mut s = song(vec![empty]);
    for (x, played) in [(0.25, [60, 62, 64, 65]), (0.5, [48, 50, 52, 53])] {
        let sound = heard(&mut s, 0, BAR, x)?;
        let laid = s.lay_passes(0, &[struck(0, BAR, &played), sound])?;
        assert_eq!(laid, [0, 1]);
    }
    assert_eq!(told(&s), Kind::ALL);
    let place = |s: &Session, kind| Place::Clip(s.tracks[0].lane.nth(kind, 0).unwrap());
    let level = |s: &Session| -> Result<Vec<f32>> {
        let mut t = s.tracks[0].half(Kind::Audio, 120.into())?;
        (t.lane.volume, t.lane.pan) = (1., -1.);
        let all = render(&song(vec![t]))?;
        Ok([BEAT, BEAT * 3].map(|at| all[at as usize * 2]).to_vec())
    };
    let struck = |s: &Session| -> Result<Vec<u8>> {
        let seq = s.content(0, place(s, Kind::Notes))?;
        Ok(seq.notes.iter().map(|n| n.key).collect())
    };
    for kind in Kind::ALL {
        assert_eq!(s.takes(0, place(&s, kind))?.takes.len(), 2);
    }
    let flat = level(&s)?;
    assert_eq!(flat[0], flat[1]);
    assert_eq!(struck(&s)?, [48, 50, 52, 53]);
    // The first half of the audio from its first take.
    let choose = |t: &mut crate::session::takes::Takes| {
        t.choose(0, BAR / 2, Some(0))?;
        Ok(vec![(0, BAR / 2)])
    };
    let at = place(&s, Kind::Audio);
    s.edit_takes(0, at, choose)?;
    let now = level(&s)?;
    assert_eq!((now[0] * 2., now[1]), (flat[1], flat[1]));
    assert_eq!(struck(&s)?, [48, 50, 52, 53]);
    // And that of the notes.
    let at = place(&s, Kind::Notes);
    s.edit_takes(0, at, choose)?;
    assert_eq!(struck(&s)?, [60, 62, 52, 53]);
    assert_eq!(level(&s)?, now);
    let back = opened(&bytes(&s)?)?;
    assert_eq!(back.tracks[0].lane, s.tracks[0].lane);
    // Written out or taken out of one of them, the other still has both.
    s.flatten_takes(0, at)?;
    assert!(s.takes(0, place(&s, Kind::Notes))?.flat);
    assert!(!s.takes(0, place(&s, Kind::Audio))?.flat);
    s.drop_takes(0, at)?;
    assert!(s.takes(0, place(&s, Kind::Notes)).is_err());
    assert_eq!(s.takes(0, place(&s, Kind::Audio))?.takes.len(), 2);
    Ok(())
}
#[test]
fn a_slot_takes_one_kind_at_a_time() -> Result<()> {
    let mut s = song(vec![keys()?]);
    let sound = heard(&mut s, 0, BAR, 0.5)?;
    s.lay_in_slot(0, 2, std::slice::from_ref(&sound), false)?;
    let l = &s.tracks[0].lane;
    assert!(l.slot(2).unwrap().audio && l.keys(&l.clips[0]));
    s.lay_in_slot(0, 3, &[struck(0, BAR, &[60])], false)?;
    let l = &s.tracks[0].lane;
    assert!(l.keys(l.slot(3).unwrap()) && l.slot(2).unwrap().audio);
    let both = [sound, struck(0, BAR, &[60])];
    assert!(s.lay_in_slot(0, 4, &both, false).is_err());
    Ok(())
}
/// Clips behind the devices stay there as one clip. One clip cannot go both
/// ways.
#[test]
fn joined_clips_go_the_way_that_they_all_went() -> Result<()> {
    use crate::audio::sound::{Kind as Device, Module};
    for track in [sounds()?, mixed()?.tracks.remove(0)] {
        let mut s = song(vec![track]);
        let sound = &mut s.tracks[0].lane.sound;
        sound.insert(None, Module::new(Device::Gain))?;
        sound.modules[0].params[0] = 0.2;
        sound.enabled = true;
        let t = &s.tracks[0];
        let own: Vec<usize> = (0..t.lane.clips.len()).filter(|j| t.sound_at(*j)).collect();
        assert_eq!(own.len(), 2);
        let join = |s: &mut Session| -> Result<Vec<usize>> {
            let what = join::Pieces::Clips(own.clone());
            let done = s.join(0, &what, &Default::default())?;
            let new = done.clips.clone();
            s.place_joined(done)?;
            Ok(new)
        };
        s.tracks[0].lane.clips[own[0]].past = true;
        assert!(join(&mut s.clone()).is_err());
        s.tracks[0].lane.clips[own[1]].past = true;
        let was = render(&s)?;
        let new = join(&mut s)?;
        let c = &s.tracks[0].lane.clips[new[0]];
        assert!(new.len() == 1 && c.past && s.tracks[0].sound_at(new[0]));
        let now = render(&s)?;
        for (i, (a, b)) in was.iter().zip(&now).enumerate() {
            assert!((a - b).abs() < 1e-6, "frame {}: {a} and {b}", i / 2);
        }
        opened(&bytes(&s)?)?;
    }
    Ok(())
}
/// A clip is stretched again and again, first as notes and then as the audio
/// that it became. Its last render makes way for the next one.
#[test]
fn a_clip_is_stretched_more_than_once() -> Result<()> {
    let mut s = song(vec![keys()?]);
    s.use_phrases_everywhere()?;
    let start = s.tracks[0].lane.clips[0].start;
    let mut sizes = vec![];
    for cents in [100, 200, 300, 400] {
        s.elastic(0, 0, elastic::Edit::Pitch(cents))?;
        let t = &s.tracks[0];
        assert!(t.sound_at(0) && t.takes_notes() && t.lane.clips[0].start == start);
        sizes.push(t.media_for(Kind::Audio).frames);
    }
    assert!(sizes.windows(2).all(|w| w[0] == w[1]), "{sizes:?}");
    s.check_whole()
}
