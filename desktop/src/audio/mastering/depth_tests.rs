// SPDX-License-Identifier: GPL-3.0-or-later
//! Several stretches from one run, names and tags of stems, tags read back
//! from every format, and the encoder program for AAC and ALAC, with one of our
//! own in its place.
use super::{
    super::tests::fixture,
    names::{plan, Clash, Facts, Scheme},
    parts::{render_parts, Labels, Part},
    ranges::stretches,
    tags::{takes, Tag, Tags, Told},
    tests::codecs,
    *,
};
use crate::session::key::{Key, Mark};
use std::{collections::BTreeMap, fs};

/// Notes, noise and a delay, with a marker at every tenth of a second.
fn song() -> Result<Session> {
    let mut s = Session::demo()?;
    for t in &mut s.tracks {
        t.lane.clips[0].len = t.lane.clips[0].len.min(20_161);
    }
    let name = |s: &mut Session, i: usize, n: &str| s.tracks[i].lane.name = n.into();
    name(&mut s, 0, "Kick");
    s.tracks[2].lane.chain.push(session::Device::new(Fx::Delay));
    for (at, name) in [(4_801, "Verse"), (9_600, ""), (14_407, "Chorus")] {
        s.add_flag(at, name)?;
    }
    Ok(s)
}
fn with(format: Format, rate: u32, bits: u16) -> Spec {
    Spec {
        format,
        rate,
        bits,
        dither: Dither::Off,
        quality: *format.qualities().last().unwrap_or(&Quality::Kbps(320)),
    }
}
fn part(path: PathBuf, (from, to): (u64, u64)) -> Part {
    Part {
        path,
        from,
        to,
        tail: 0,
        tags: Tags::default(),
    }
}
fn pcm(path: &Path) -> Result<Vec<f32>> {
    let wav = hound::WavReader::open(path)?;
    Ok(wav.into_samples().collect::<hound::Result<_>>()?)
}

#[test]
fn stretches_from_one_run_are_what_each_alone_would_be() -> Result<()> {
    let s = song()?;
    let end = s.end();
    let quiet = Progress::default();
    for (spec, target) in [
        (with(Format::Wav, 48_000, 32), None),
        (with(Format::Wav, 44_100, 24), None),
        (with(Format::Flac, 96_000, 16), None),
        (with(Format::Wav, 44_100, 24), Some(-20)),
    ] {
        let mut spec = spec;
        if spec.bits == 16 {
            spec.dither = Dither::Shaped;
        }
        let dir = tempfile::tempdir()?;
        let ext = spec.format.extension();
        let opts = Options {
            spec,
            target,
            ..Options::default()
        };
        // Parts that overlap, touch and are out of order, one with a tail.
        let ranges = match target {
            None => vec![(9_600, end), (0, 4_801), (4_801, 9_600), (3_000, 12_000)],
            // Loudness needs more than that to be told.
            Some(_) => vec![(0, end), (100, end)],
        };
        let mut parts: Vec<Part> = vec![];
        for (k, r) in ranges.iter().enumerate() {
            parts.push(part(dir.path().join(format!("{k}.{ext}")), *r));
        }
        parts[0].tail = 1;
        let made = render_parts(&s, &parts, opts, &quiet)?;
        for (p, r) in parts.iter().zip(made) {
            let alone = p.path.with_extension(format!("alone.{ext}"));
            let one = Options {
                range: Some((p.from, p.to)),
                tail: p.tail,
                ..opts
            };
            let want = render(&s, &alone, one, &quiet)?;
            assert!(
                fs::read(&p.path)? == fs::read(&alone)?,
                "{spec} {:?}",
                p.path
            );
            assert_eq!(
                (r.frames, r.gain, r.peak),
                (want.frames, want.gain, want.peak)
            );
        }
        if spec.bits == 32 {
            // Side by side they are the song again.
            let whole = dir.path().join("whole.wav");
            render(&s, &whole, Options { tail: 1, ..opts }, &quiet)?;
            let mut all = pcm(&parts[1].path)?;
            all.extend(pcm(&parts[2].path)?);
            all.extend(pcm(&parts[0].path)?);
            assert!(all.iter().any(|x| x.abs() > 0.01));
            assert_eq!(all, pcm(&whole)?);
        }
    }
    Ok(())
}

#[test]
fn several_files_are_made_together_or_not_at_all() -> Result<()> {
    let s = song()?;
    let dir = tempfile::tempdir()?;
    let at = |n: &str| dir.path().join(n);
    let quiet = Progress::default();
    let opts = Options::default();
    let two = |a: &str, b: &str| [part(at(a), (0, 5_000)), part(at(b), (5_000, 9_000))];
    let go = |parts: &[Part], p: &Progress| render_parts(&s, parts, opts, p);
    let e = go(&two("a.wav", "a.wav"), &quiet).unwrap_err();
    assert!(e.to_string().contains("Two files"), "{e}");
    assert!(go(&two("a.wav", "b.flac"), &quiet).is_err() && go(&[], &quiet).is_err());
    fs::write(at("there.wav"), "mine")?;
    assert!(go(&two("a.wav", "there.wav"), &quiet).is_err());
    let stopped = Progress::default();
    stopped.cancel();
    assert!(go(&two("a.wav", "b.wav"), &stopped).is_err());
    let left: Vec<_> = fs::read_dir(dir.path())?.collect::<Result<_, _>>()?;
    assert_eq!(left.len(), 1);
    // A name that is taken while the song is rendered.
    let long = {
        let mut s = song()?;
        let c = s.tracks[0].lane.clips[0].clone();
        for i in 1..30 {
            let mut c = c.clone();
            c.start += c.len * i;
            s.tracks[0].lane.clips.push(c);
        }
        s
    };
    let parts = two("a.wav", "b.wav");
    let shared = Progress::default();
    let done = thread::scope(|scope| {
        let job = scope.spawn(|| {
            render_parts(
                &long,
                &[parts[0].clone(), {
                    let mut p = parts[1].clone();
                    p.to = long.end();
                    p
                }],
                opts,
                &shared,
            )
        });
        while shared.percent.load(Relaxed) == 0 && !job.is_finished() {
            thread::sleep(Duration::from_millis(1));
        }
        fs::write(at("b.wav"), "theirs").unwrap();
        job.join().unwrap()
    });
    assert!(done.is_err() && !at("a.wav").exists());
    assert_eq!(fs::read(at("b.wav"))?, b"theirs");
    Ok(())
}

/// Every file of an export by its name.
fn files(dir: &Path) -> Result<BTreeMap<PathBuf, Vec<u8>>> {
    let (mut open, mut all) = (vec![dir.to_owned()], BTreeMap::new());
    while let Some(d) = open.pop() {
        for e in fs::read_dir(d)? {
            let p = e?.path();
            match p.is_dir() {
                true => open.push(p),
                false => drop(all.insert(p.strip_prefix(dir)?.to_owned(), fs::read(&p)?)),
            }
        }
    }
    Ok(all)
}
/// Stretches and stems of a song with names and tags, with so many threads.
fn everything(s: &Session, spec: Spec, threads: usize) -> Result<BTreeMap<PathBuf, Vec<u8>>> {
    let dir = tempfile::tempdir()?;
    let mut opts = Options {
        spec,
        ..Options::default()
    };
    let facts = Facts {
        project: "Evening".into(),
        ..Facts::default()
    };
    let list = stretches(s, false)?;
    let ext = spec.format.extension();
    let scheme = Scheme::read("{number} {project} - {marker}")?;
    let tags = super::tags::tests::all();
    let parts: Vec<Part> = (1..)
        .zip(&list)
        .map(|(n, x)| {
            let f = Facts {
                marker: x.name.clone(),
                number: format!("{n:02}"),
                ..facts.clone()
            };
            let name = format!("{}.{ext}", scheme.name(&f, &spec, 1));
            Part {
                tags: tags.titled(&x.name),
                ..part(dir.path().join(name), (x.from, x.to))
            }
        })
        .collect();
    let labels = Labels {
        scheme: Some(Scheme::read("{project} {number} {track}")?),
        facts,
        tags,
    };
    opts.range = Some((3_000, 12_000));
    pool::FORCED.set(threads);
    let quiet = Progress::default();
    let made = render_parts(s, &parts, opts, &quiet)
        .and_then(|_| super::render_stems_as(s, &dir.path().join("Stems"), opts, &labels, &quiet));
    pool::FORCED.set(0);
    made?;
    files(dir.path())
}
#[test]
fn stretches_and_stems_are_the_same_on_one_and_on_eight_threads() -> Result<()> {
    let s = song()?;
    for spec in [
        with(Format::Wav, 48_000, 32),
        with(Format::Wav, 44_100, 24),
        with(Format::Flac, 48_000, 24),
        with(Format::Aiff, 48_000, 16),
        with(Format::Aifc, 96_000, 32),
    ] {
        let one = everything(&s, spec, 1)?;
        assert_eq!(one.len(), 4 + s.tracks.len(), "{:?}", one.keys());
        assert!(one == everything(&s, spec, 8)?, "{spec}");
    }
    Ok(())
}

// ------------------------------------------------------------ names of stems

#[test]
fn stems_take_names_from_a_scheme_and_refuse_two_of_a_kind() -> Result<()> {
    let mut s = song()?;
    let bus = s.routing.add("Drums")?;
    s.tracks[0].lane.routing.output = routing::Output::Bus(bus);
    s.tracks[1].lane.name = "kick".into();
    let spec = with(Format::Wav, 48_000, 24);
    let labels = |text: &str| -> Result<Labels> {
        Ok(Labels {
            scheme: Some(Scheme::read(text)?),
            facts: Facts {
                project: "Evening".into(),
                ..Facts::default()
            },
            tags: Tags::default(),
        })
    };
    let names = |s: &Session, l: &Labels| -> Result<Vec<(String, bool)>> {
        let all = stems::names(s, &spec, l)?.into_iter();
        Ok(all.map(|p| (p.file, p.clash.is_some())).collect())
    };
    // Without a scheme they are as ever.
    let plain = names(&s, &Labels::default())?;
    assert_eq!(plain[0].0, "01 Kick.wav");
    assert!(plain.last().unwrap().0.starts_with("B"));
    // One in a folder of its own does not clash with one at the top.
    let some = names(&s, &labels("{project} - {track}")?)?;
    assert_eq!(some[0], ("Evening - Kick.wav".into(), false));
    assert_eq!(some[1], ("Evening - kick.wav".into(), false));
    s.tracks[0].lane.routing.output = routing::Output::Master;
    let clash = labels("{project} - {track}")?;
    assert!(names(&s, &clash)?[..2].iter().all(|n| n.1));
    let dir = tempfile::tempdir()?;
    let (out, quiet) = (dir.path().join("Stems"), Progress::default());
    let opts = Options {
        spec,
        range: Some((0, 2_000)),
        ..Options::default()
    };
    let e = super::render_stems_as(&s, &out, opts, &clash, &quiet).unwrap_err();
    assert!(e.to_string().contains("{number}") && !out.exists(), "{e}");
    assert_eq!(fs::read_dir(dir.path())?.count(), 0);
    let good = labels("{project} - {number} {track}")?;
    let want = names(&s, &good)?;
    let sum = super::render_stems_as(&s, &out, opts, &good, &quiet)?;
    assert!(sum.loudest.starts_with("Evening - "));
    let there = files(&out)?;
    assert_eq!(there.len(), want.len());
    for (n, clash) in want {
        let found = there
            .keys()
            .any(|p| p.file_name().is_some_and(|f| *f == *n));
        assert!(found && !clash, "{n}");
    }
    // The folder around a track, by its field.
    let (folder, _) = s.fold_tracks(&[0], "Rhythm")?;
    let (inner, _) = s.fold_tracks(&[0], "Low")?;
    assert_ne!(folder, inner);
    assert!(names(&s, &labels("{stem} {number}")?)?
        .iter()
        .any(|n| n.0 == "Rhythm 01.wav"));
    Ok(())
}
#[test]
fn names_of_many_combinations_are_found_out_ahead() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let spec = with(Format::Wav, 48_000, 24);
    let words = ["", "A", "a", "B/b", "Ünder"];
    let mut all: Vec<Facts> = vec![];
    for (n, m) in words.iter().enumerate() {
        for t in words {
            all.push(Facts {
                project: "Song".into(),
                marker: (*m).into(),
                track: t.into(),
                number: format!("{:02}", n + 1),
                date: "2026-01-31".into(),
                stem: String::new(),
                silent: false,
            });
        }
    }
    fs::write(dir.path().join("Song - A.wav"), "")?;
    let fields = [
        "{project}",
        "{track}",
        "{marker}",
        "{number}",
        "{take}",
        "{date}",
    ];
    let (mut free, mut taken) = (0, 0);
    for a in fields {
        for b in fields {
            for c in fields {
                let scheme = Scheme::read(&format!("{a} - {b}_{c}"))?;
                let planned = plan(&scheme, &all, &spec, "wav", dir.path());
                // Exactly those are marked that share a name or that are there.
                for (k, p) in planned.iter().enumerate() {
                    let same = |q: &names::Planned| q.file.to_lowercase() == p.file.to_lowercase();
                    let twice = planned.iter().filter(|q| same(q)).count() > 1;
                    let there = dir.path().join(&p.file).exists();
                    let want = match (twice, there) {
                        (true, _) => Some(Clash::Twice),
                        (_, true) => Some(Clash::There),
                        _ => None,
                    };
                    assert_eq!(p.clash, want, "{a} {b} {c} {k}: {}", p.file);
                    assert!(!p.file.contains('/') && p.file.ends_with(".wav"));
                    *(if want.is_some() {
                        &mut taken
                    } else {
                        &mut free
                    }) += 1;
                }
            }
        }
    }
    assert!(free > 500 && taken > 500, "{free} {taken}");
    Ok(())
}

// --------------------------------------------------------------------- tags

#[test]
fn a_project_says_what_goes_into_its_files() -> Result<()> {
    let mut s = song()?;
    let end = s.end();
    let told = Told {
        tempo: true,
        key: true,
    };
    let of = |s: &Session, r| Tags::of(s, "File name", r, told);
    assert!(of(&s, (0, end)).is_empty());
    s.info.author = " Somebody ".into();
    (s.info.album, s.info.year) = ("Third".into(), "2026".into());
    let t = of(&s, (0, end));
    assert_eq!(
        (t.title.as_str(), t.artist.as_str()),
        ("File name", "Somebody")
    );
    assert_eq!((t.album.as_str(), t.year.as_str()), ("Third", "2026"));
    assert_eq!((t.tempo, t.key.as_str()), (s.bpm.f64(), ""));
    s.info.title = "Evening".into();
    assert_eq!(of(&s, (0, end)).titled("Verse").title, "Evening - Verse");
    assert_eq!(of(&s, (0, end)).titled(" ").title, "Evening");
    assert!(Tags::default().titled("Verse").is_empty());
    // A key that changes on the way says nothing about all of it.
    s.tonal.key = Some(Key::new(6, 1));
    s.tonal.marks = vec![Mark {
        frame: 9_600,
        key: Some(Key::new(3, 0)),
    }];
    let key = |r| of(&s, r).key;
    assert_eq!(
        (key((0, 9_600)), key((0, 9_601))),
        ("F#m".into(), String::new())
    );
    assert_eq!(
        (key((9_600, end)), key((9_599, end))),
        ("Eb".into(), String::new())
    );
    s.tonal.key = Some(Key::new(2, 4));
    assert_eq!(of(&s, (0, 9_600)).key, "");
    // So does a tempo.
    let mut points = s.points();
    let mut second = points[0];
    second.at = session::tempo::parts(24_000. * s.bpm.f64() / 60. / 48_000.);
    second.bpm = session::Bpm::near(97.5);
    points.push(second);
    s.set_tempo_map(&points, &s.meters())?;
    let change = s.sections()[1].frame;
    let tempo = |r| of(&s, r).tempo;
    assert_eq!(tempo((0, change)), s.bpm.f64());
    assert_eq!(tempo((change, change + 9_000)), 97.5);
    assert_eq!(tempo((change - 1, change + 1)), 0.);
    let none = Told {
        tempo: false,
        key: false,
    };
    let t = Tags::of(&s, "", (0, change), none);
    assert!(t.tempo == 0. && t.key.is_empty() && t.title == "Evening");
    Ok(())
}
#[test]
fn album_and_year_are_only_in_projects_that_have_them() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let head = |s: &Session, name: &str| -> Result<(Vec<u8>, Session)> {
        let path = dir.path().join(name);
        s.save(&path, true)?;
        Ok((fs::read(&path)?, Session::open(&path)?))
    };
    let mut s = song()?;
    s.info.title = "Evening".into();
    let (raw, back) = head(&s, "a.tcs")?;
    assert_eq!(back.info, s.info);
    let has = |raw: &[u8], word: &str| raw.windows(word.len()).any(|w| w == word.as_bytes());
    assert!(has(&raw, "Evening") && !has(&raw, "\"album\"") && !has(&raw, "\"year\""));
    (s.info.album, s.info.year) = ("Third".into(), "2026".into());
    let (raw, back) = head(&s, "b.tcs")?;
    assert!(back.info == s.info && has(&raw, "\"album\""));
    Ok(())
}
/// Chunks of a WAV or AIFF file after its audio, by name.
fn chunks(raw: &[u8], big: bool) -> BTreeMap<String, Vec<u8>> {
    let size = |b: &[u8]| {
        let b: [u8; 4] = b.try_into().unwrap();
        (if big {
            u32::from_be_bytes(b)
        } else {
            u32::from_le_bytes(b)
        }) as usize
    };
    assert_eq!(size(&raw[4..8]) + 8, raw.len());
    let (mut at, mut all) = (12, BTreeMap::new());
    while at < raw.len() {
        let name = String::from_utf8_lossy(&raw[at..at + 4]).into_owned();
        let n = size(&raw[at + 4..at + 8]);
        all.insert(name, raw[at + 8..at + 8 + n].to_vec());
        at += 8 + n + n % 2;
    }
    all
}
/// What another program reads from a file, by names in small letters.
fn probed(path: &Path) -> Result<Option<BTreeMap<String, String>>> {
    let Some(probe) = trackcraft_native::util::which("ffprobe") else {
        eprintln!("SKIPPED: FFprobe is not installed");
        return Ok(None);
    };
    let out = std::process::Command::new(probe)
        .args(["-v", "error", "-of", "json", "-show_entries"])
        .arg("format_tags:stream_tags")
        .arg(trackcraft_native::util::ffmpeg_path(path)?)
        .output()?;
    let v: serde_json::Value = serde_json::from_slice(&out.stdout)?;
    let mut all = BTreeMap::new();
    for tags in [&v["streams"][0]["tags"], &v["format"]["tags"]] {
        for (k, t) in tags.as_object().into_iter().flatten() {
            all.insert(k.to_lowercase(), t.as_str().unwrap_or_default().to_owned());
        }
    }
    Ok(Some(all))
}
#[test]
fn tags_are_read_back_from_every_format() -> Result<()> {
    let s = fixture(tempfile::tempdir()?.path())?;
    let dir = tempfile::tempdir()?;
    let tags = super::tags::tests::all();
    for format in Format::ALL {
        if format.packed() && !codecs(format) {
            continue;
        }
        let bits = *format.depths().first().unwrap_or(&24);
        let spec = with(format, 48_000, bits);
        let ext = format.extension();
        let opts = Options {
            spec,
            ..Options::default()
        };
        let write = |name: &str, tags: &Tags| -> Result<PathBuf> {
            let path = dir.path().join(format!("{name}-{}.{ext}", format.name()));
            let one = Part {
                tags: tags.clone(),
                ..part(path.clone(), (0, s.end()))
            };
            render_parts(&s, &[one], opts, &Progress::default())?;
            Ok(path)
        };
        let (path, plain) = (write("tagged", &tags)?, write("plain", &Tags::default())?);
        let (raw, bare) = (fs::read(&path)?, fs::read(&plain)?);
        match format {
            Format::Wav | Format::Aiff | Format::Aifc => {
                let big = format != Format::Wav;
                let (found, before) = (chunks(&raw, big), chunks(&bare, big));
                // The audio and everything ahead of it are the same.
                for (name, body) in &before {
                    assert!(found.get(name) == Some(body), "{format:?} {name}");
                }
                assert!(before.len() + 2 <= found.len());
                let block = super::tags::tests::frames(&found[if big { "ID3 " } else { "id3 " }]);
                let names = ["TIT2", "TPE1", "TALB", "TYER", "COMM", "TBPM", "TKEY"];
                super::tags::tests::check(&block, names);
                let text = |raw: &[u8]| String::from_utf8_lossy(raw).into_owned();
                match big {
                    true => assert_eq!(text(&found["NAME"]), tags.title),
                    false => assert!(text(&found["LIST"]).contains("Evening = song\0")),
                }
            }
            Format::Flac => {
                // One more block behind the first, which is the last without it.
                assert!(raw[4] == 0 && bare[4] == 0x80 && raw[42] == 0x84);
                let len = u32::from_be_bytes([0, raw[43], raw[44], raw[45]]) as usize;
                assert!(raw[5..42] == bare[5..42] && raw[46 + len..] == bare[42..]);
                flac::read(&bare)?;
            }
            _ => {}
        }
        // And by a program that is not ours.
        let Some(found) = probed(&path)? else {
            continue;
        };
        let get = |names: &[&str]| names.iter().find_map(|n| found.get(*n)).cloned();
        let of = |t: Tag| match t {
            Tag::Title => (get(&["title"]), tags.title.clone()),
            Tag::Artist => (get(&["artist"]), tags.artist.clone()),
            Tag::Album => (get(&["album"]), tags.album.clone()),
            Tag::Year => (get(&["date"]), tags.year.clone()),
            Tag::Comment => (get(&["comment"]), tags.comment.clone()),
            Tag::Tempo if matches!(format, Format::Aac | Format::Alac) => {
                // Not every reader tells this one, so it is looked up in the file.
                let at = raw.windows(4).position(|w| w == b"tmpo");
                let data = at.and_then(|k| raw.get(k + 4..k + 22));
                let whole = data.map(|d| {
                    assert!(d[4..8] == *b"data");
                    u16::from_be_bytes([d[16], d[17]]).to_string()
                });
                (whole, "98".into())
            }
            Tag::Tempo => (get(&["tbpm", "bpm"]), "97.5".into()),
            Tag::Key => (get(&["tkey", "key"]), tags.key.clone()),
        };
        for t in takes(format) {
            let (got, want) = of(*t);
            assert_eq!(got, Some(want), "{} {}: {found:?}", format.name(), t.name());
        }
        let clean = probed(&plain)?.unwrap_or_default();
        assert!(!clean.contains_key("title") && !clean.contains_key("artist"));
    }
    Ok(())
}

// -------------------------------------------------------------- the encoder

/// In a process of its own, as the program is chosen for all of it.
const STAND_IN: &str = "TRACKCRAFT_TEST_STAND_IN";
/// A program that says which encoders it has, keeps what it is told and what it
/// hears, and gives the same back when it is asked to decode.
fn stand_in(dir: &Path) -> Result<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join("encoder");
    let text = r#"#!/bin/sh
here="${0%/*}"
for last in "$@"; do :; done
case " $* " in
*" -encoders "*)
    echo " A....D aac   AAC"
    echo " A....D alac  ALAC"
    ;;
*" pipe:0 "*)
    for a in "$@"; do printf '%s\n' "$a"; done >"$here/told.$$"
    cat >"${last#file:}"
    ;;
*)
    while [ "$1" != "-i" ]; do shift; done
    cat "${2#file:}"
    ;;
esac
"#;
    crate::audio::tests::write_program(&path, text.as_bytes())?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700))?;
    Ok(path)
}
#[test]
fn another_program_makes_aac_and_alac_as_it_is_told() -> Result<()> {
    let Some(home) = std::env::var_os(STAND_IN) else {
        let dir = tempfile::tempdir()?;
        let (_, here) = module_path!().split_once("::").unwrap();
        let name = format!("{here}::another_program_makes_aac_and_alac_as_it_is_told");
        let run = std::process::Command::new(std::env::current_exe()?)
            .args(["--exact", &name, "--nocapture"])
            .env(STAND_IN, dir.path())
            .env("TRACKCRAFT_FFMPEG", stand_in(dir.path())?)
            .output()?;
        let told = String::from_utf8_lossy(&run.stdout);
        let fail = String::from_utf8_lossy(&run.stderr);
        assert!(
            run.status.success() && told.contains("1 passed"),
            "{told}{fail}"
        );
        return Ok(());
    };
    let home = PathBuf::from(home);
    let told = || -> Result<Vec<Vec<String>>> {
        let mut all = vec![];
        for e in fs::read_dir(&home)? {
            let p = e?.path();
            if p.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("told."))
            {
                all.push(fs::read_to_string(&p)?.lines().map(String::from).collect());
                fs::remove_file(p)?;
            }
        }
        Ok(all)
    };
    let s = song()?;
    let dir = tempfile::tempdir()?;
    let opts = |spec| Options {
        spec,
        range: Some((0, 9_000)),
        ..Options::default()
    };
    let tags = Tags {
        comment: "One line".into(),
        ..super::tags::tests::all()
    };
    let floats = |path: &Path| -> Result<Vec<f32>> {
        let raw = fs::read(path)?;
        let one = |b: &[u8]| f32::from_le_bytes(b.try_into().unwrap());
        Ok(raw.chunks_exact(4).map(one).collect())
    };
    let quiet = Progress::default();
    for (spec, codec) in [
        (with(Format::Aac, 44_100, 24), "aac|-b:a|320k"),
        (with(Format::Alac, 48_000, 16), "alac|-sample_fmt|s16p"),
        (
            with(Format::Alac, 96_000, 24),
            "alac|-sample_fmt|s32p|-bits_per_raw_sample|24",
        ),
    ] {
        let path = dir.path().join(format!("{spec}.m4a"));
        let one = Part {
            tags: tags.clone(),
            ..part(path.clone(), (0, 9_000))
        };
        let r = render_parts(&s, &[one], opts(spec), &quiet)?.remove(0);
        let all = told()?;
        let [args] = &all[..] else {
            bail!("It was started {} times", all.len());
        };
        // The file is told last. It has no name of its own yet.
        let (file, args) = args.split_last().unwrap();
        assert!(
            file.starts_with(&format!("file:{}/", dir.path().display())),
            "{file}"
        );
        let want = format!(
            "-nostdin|-hide_banner|-loglevel|error|-f|f32le|-ar|{}|-ac|2|-i|pipe:0|-c:a|{codec}\
             |-metadata|title=Evening = song|-metadata|artist=Ärla & Co|-metadata|album=Third\
             |-metadata|date=2026|-metadata|comment=One line|-metadata|tmpo=98|-f|ipod|-y",
            spec.rate
        );
        assert_eq!(args.join("|"), want);
        // It got what a WAV file with the same settings has.
        let same = Spec {
            format: Format::Wav,
            bits: if spec.format.lossy() { 32 } else { spec.bits },
            ..spec
        };
        let wav = dir.path().join(format!("{spec}.wav"));
        let w = render(&s, &wav, opts(same), &quiet)?;
        assert_eq!((r.frames, r.peak, r.clipped), (w.frames, w.peak, w.clipped));
        let want: Vec<f32> = match same.bits {
            32 => pcm(&wav)?,
            n => {
                let ints = hound::WavReader::open(&wav)?.into_samples::<i32>();
                let step = 1. / (1u32 << (n - 1)) as f32;
                let ints = ints.collect::<hound::Result<Vec<_>>>()?;
                ints.into_iter().map(|v| v as f32 * step).collect()
            }
        };
        assert!(floats(&path)? == want, "{spec}");
        // The same on one thread and on eight, also for stems and stretches.
        let one = everything(&s, spec, 1)?;
        assert!(one.len() > 6 && one == everything(&s, spec, 8)?, "{spec}");
        assert_eq!(told()?.len(), one.len() * 2);
    }
    // It has none of the others, so those are refused with a reason.
    let e = render(
        &s,
        &dir.path().join("a.mp3"),
        opts(with(Format::Mp3, 48_000, 24)),
        &quiet,
    );
    let e = e.unwrap_err().to_string();
    assert!(e.contains("no MP3 encoder (libmp3lame)"), "{e}");
    Ok(())
}
#[test]
fn alac_gives_back_every_sample() -> Result<()> {
    if !codecs(Format::Alac) {
        return Ok(());
    }
    let s = song()?;
    let dir = tempfile::tempdir()?;
    for (bits, rate, dither) in [
        (16, 44_100, Dither::Shaped),
        (24, 48_000, Dither::Off),
        (24, 192_000, Dither::Tpdf),
    ] {
        let mut opts = Options {
            spec: with(Format::Wav, rate, bits),
            ..Options::default()
        };
        opts.spec.dither = dither;
        let wav = dir.path().join(format!("{rate}-{bits}.wav"));
        let a = render(&s, &wav, opts, &Progress::default())?;
        opts.spec.format = Format::Alac;
        let m4a = wav.with_extension("m4a");
        let b = render(&s, &m4a, opts, &Progress::default())?;
        assert_eq!((a.frames, a.peak, a.clipped), (b.frames, b.peak, b.clipped));
        assert_eq!(trackcraft_native::media::probe(&m4a)?.codec, "alac");
        let ints = hound::WavReader::open(&wav)?.into_samples::<i32>();
        let ints: Vec<i32> = ints.collect::<hound::Result<_>>()?;
        let mut want = vec![];
        flac::pack(&ints, bits, &mut want);
        let got = tests::ffmpeg(&m4a, &format!("s{bits}le"))?;
        assert!(got == want, "{bits} bits at {rate}");
        // Measuring alone leaves nothing behind.
        let before = fs::read_dir(dir.path())?.count();
        analyze(&s, dir.path(), opts, &Progress::default())?;
        assert_eq!(fs::read_dir(dir.path())?.count(), before);
    }
    Ok(())
}
