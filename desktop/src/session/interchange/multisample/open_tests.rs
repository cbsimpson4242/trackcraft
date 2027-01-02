// SPDX-License-Identifier: GPL-3.0-or-later
//! Archives are made here from tones, read, written and then damaged.
use super::{
    super::{zip::*, Fate},
    *,
};
use crate::{
    audio::instruments::{dsp::Noise, Origin, Way},
    session::bank::keep,
};
use std::io::Cursor;

fn tone(frames: usize, k: usize) -> Vec<f32> {
    let one = |i: usize| ((i / k) % 7) as f32 * 0.1 - 0.3;
    (0..frames * 2).map(one).collect()
}
/// A file of whole numbers in 16 bits.
fn wav(rate: u32, channels: u16, frames: usize) -> Vec<u8> {
    let mut data = vec![];
    for i in 0..frames {
        for c in 0..channels {
            let x = ((i * 300) % 20_000) as i16 - 10_000;
            data.extend((x / (c as i16 + 1)).to_le_bytes());
        }
    }
    let mut out = b"RIFF\0\0\0\0WAVEfmt ".to_vec();
    out.extend(16u32.to_le_bytes());
    out.extend([1u16, channels].map(u16::to_le_bytes).concat());
    out.extend(rate.to_le_bytes());
    out.extend((rate * u32::from(channels) * 2).to_le_bytes());
    out.extend([channels * 2, 16].map(u16::to_le_bytes).concat());
    out.extend(b"data");
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(data);
    let size = out.len() as u32 - 8;
    out[4..8].copy_from_slice(&size.to_le_bytes());
    out
}
fn archive(path: &Path, list: &str, files: &[(&str, Vec<u8>)]) -> Result<()> {
    let mut zip = Builder::new(Cursor::new(vec![]));
    zip.text("multisample.xml", list.as_bytes())?;
    for (name, data) in files {
        zip.text(name, data)?;
    }
    Ok(std::fs::write(path, zip.finish()?.into_inner())?)
}
fn open(path: &Path) -> Result<Sound> {
    read(path, 0, &Progress::default())
}
fn says(r: &Report, fate: Fate, what: &str) -> bool {
    r.0.iter().any(|l| l.0 == fate && l.1.contains(what))
}
fn saved(path: &Path, p: &Patch, bank: &Bank) -> Result<Report> {
    let about = p.origin.clone().unwrap_or_default();
    write_open(path, p, bank, &about, &Progress::default())
}

#[test]
fn a_list_of_samples_becomes_a_sampler() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("Glass.MultiSample");
    archive(
        &path,
        r##"<?xml version="1.0" encoding="UTF-8"?>
        <multisample name="Glass &amp; wire">
          <generator>A test</generator>
          <category>Bells</category><creator>Somebody</creator>
          <description>Two lines
of words</description>
          <keywords><keyword>bright</keyword><keyword>Bright</keyword><keyword>metal</keyword></keywords>
          <group name="Near" color="d92e24"/><group name="Far"/>
          <sample file="low.wav" group="0" gain="-6.5" sample-start="100" sample-stop="2000.0"
              reverse="true" parameter-2="0.25" zone-logic="always-play">
            <key low="24" high="59" root="48" tune="-0.25" low-fade="3" high-fade="5" track="1.0"/>
            <velocity low="0" high="90" high-fade="20"/>
            <loop mode="loop" start="400" stop="1400" fade="0.25"/>
          </sample>
          <sample file="High.wav" group="1">
            <key low="60" root="72.5"/>
            <loop mode="ping-pong" start="10" stop="500" fade="0"/>
          </sample>
          <layer><sample file="High.wav"><key low="30" high="30" root="60" track="0.5"/></sample></layer>
          <sample file="High.wav"><key root="60" track="false"/></sample>
          <sample file="gone.wav"/><sample file="words.wav"/>
          <sample file="low.wav"><key low="9" high="8"/></sample>
        </multisample>"##,
        &[
            ("low.wav", wav(48_000, 1, 2_400)),
            ("High.wav", wav(24_000, 2, 1_200)),
            ("words.wav", b"no sound at all".to_vec()),
        ],
    )?;
    let s = open(&path)?;
    let z = &s.patch.zones;
    assert_eq!((z.len(), s.bank.len()), (4, 2), "{:?}", s.report.0);
    assert_eq!(s.patch.name, "Glass & wire");
    let o = s.patch.origin.as_ref().unwrap();
    assert_eq!((&*o.category, &*o.maker), ("Bells", "Somebody"));
    assert_eq!(o.comment, "Two lines\nof words");
    assert_eq!(o.tags, ["bright", "metal"]);
    assert_eq!((z[0].low, z[0].high, z[0].root, z[0].cents), (24, 59, 48, -25));
    assert_eq!((z[0].soft, z[0].loud, z[0].fades), (1, 90, [3, 5, 0, 20]));
    assert_eq!((z[0].start, z[0].end, z[0].gain), (100, 2_000, -6.5));
    assert_eq!((z[0].repeat, z[0].fade), (Some((400, 1_400)), 250));
    assert_eq!((z[0].turned, z[0].bounce, z[0].group), (true, false, 1));
    assert_eq!(z[0].worth(0), [0., 0.25, 0.]);
    // A root between two keys is a tuning, and places are frames of the file.
    assert_eq!((z[1].low, z[1].high, z[1].root, z[1].cents), (60, 127, 73, 50));
    assert_eq!((z[1].repeat, z[1].bounce), (Some((20, 1_000)), true));
    assert_eq!((z[1].end, z[1].group), (2_400, 2));
    // Half as far from the root as the keys are.
    assert_eq!((z[2].root, z[2].cents), (45, 0));
    assert_eq!(z[2].sample, z[1].sample);
    let r = &s.report;
    assert!(says(r, Fate::Dropped, "follows the keys: High.wav"), "{r:?}");
    assert!(says(r, Fate::Dropped, "not readable: gone.wav, words.wav"), "{r:?}");
    assert!(says(r, Fate::Dropped, "no key can play: low.wav"), "{r:?}");
    assert!(says(r, Fate::Dropped, "Names of groups: Near, Far"), "{r:?}");
    assert!(says(r, Fate::Kept, "Bells, Somebody, bright, metal"), "{r:?}");
    Ok(())
}

#[test]
fn turns_and_the_knob_of_a_list_play_as_it_says() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("Turns.multisample");
    let sample = |keys: &str, more: &str, logic: &str| {
        format!(
            r#"<sample file="a.wav" zone-logic="{logic}"><key {keys}/>{more}</sample>"#
        )
    };
    let select = |a: u8, b: u8| format!(r#"<select low="{a}" high="{b}" high-fade="16"/>"#);
    let rr = "round-robin";
    let list = [
        sample("low=\"0\" high=\"59\"", "", rr),
        sample("low=\"60\"", &select(0, 63), "always-play"),
        sample("low=\"0\" high=\"59\"", "", rr),
        sample("low=\"60\"", &select(64, 127), "always-play"),
        sample("low=\"0\" high=\"59\"", "", rr),
    ]
    .concat();
    let files = [("a.wav", wav(48_000, 2, 100))];
    archive(&path, &format!("<multisample>{list}</multisample>"), &files)?;
    let s = open(&path)?;
    let z = &s.patch.zones;
    let turns: Vec<u8> = z.iter().map(|z| z.turn).collect();
    assert_eq!(turns, [1, 0, 2, 0, 3]);
    assert_eq!(s.patch.name, "Turns", "the file has no name of its own");
    let groups: Vec<u8> = z.iter().map(|z| z.group).collect();
    assert_eq!(groups, [0, 1, 0, 2, 0]);
    let get = |id: &str| s.patch.get(id).unwrap();
    assert_eq!((get("group1.low"), get("group1.high")), (0., 50.));
    assert_eq!((get("group2.low"), get("group2.high")), (50., 100.));
    assert_eq!(get("groups.fade"), 12.5);
    // More places than there are groups: what does not fit is named.
    let many: String = (0..12)
        .map(|i| sample("", &select(i * 10, i * 10 + 9), "always-play"))
        .collect();
    archive(&path, &format!("<multisample>{many}</multisample>"), &files)?;
    let s = open(&path)?;
    assert_eq!(s.patch.zones.iter().filter(|z| z.group > 0).count(), 8);
    assert!(says(&s.report, Fate::Dropped, "“Select” after the first 8"));
    Ok(())
}

/// A sampler with all that the format can hold.
fn full() -> Result<(Patch, Bank)> {
    let bank = vec![keep(&tone(9_000, 3))?, keep(&tone(7_001, 5))?, keep(&tone(64, 8))?];
    let mut p = plain();
    p.name = "All of it".into();
    for (id, x) in [
        ("group2.low", 25.),
        ("group2.high", 50.),
        ("groups.fade", 6.25),
    ] {
        assert!(p.set(id, x), "{id}");
    }
    let frames = [9_000, 7_001, 64];
    for (i, sample) in [0u16, 2, 2, 1, 0, 0].into_iter().enumerate() {
        let end = frames[sample as usize];
        let mut z = Zone::new(format!("Zone {i} \u{e4}"), sample, end, 60);
        (z.low, z.high, z.root) = (i as u8 * 10, i as u8 * 10 + 9, i as u8 * 11);
        (z.soft, z.loud, z.fades) = (1 + i as u8, 120, [1, 2, 3, 4]);
        (z.cents, z.gain) = (i as i16 * 7 - 20, i as f32 * 0.3 - 7.1);
        (z.turned, z.group) = (i % 2 == 1, [0, 1, 2, 2, 0, 4][i]);
        z.set_worth(0, 1, i as f32 * 0.1);
        match i {
            0 => (z.repeat, z.fade) = (Some((1_234, 8_001)), 777),
            3 => (z.repeat, z.bounce) = (Some((3, 7_000)), true),
            4 => (z.start, z.end, z.repeat) = (1, 8_999, Some((1, 2))),
            _ => {}
        }
        p.zones.push(z);
    }
    for turn in 1..=3 {
        let mut z = Zone::new(format!("Turn {turn}"), 0, 9_000, 90);
        (z.low, z.turn) = (90, turn);
        p.zones.push(z);
    }
    p.origin = Origin {
        category: "Keys <& more>".into(),
        maker: "\"Somebody\"".into(),
        comment: "One\nTwo".into(),
        tags: vec!["dark".into(), "slow".into()],
    }
    .tidy();
    Ok((p, bank))
}

#[test]
fn what_the_format_holds_comes_back_to_the_bit() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("Full.multisample");
    let (p, bank) = full()?;
    let report = saved(&path, &p, &bank)?;
    let gone = report.0.iter().filter(|l| l.0 != Fate::Kept).count();
    assert_eq!(gone, 0, "{:?}", report.0);
    let s = open(&path)?;
    let mut want = p.clone();
    // A sample is named after its file, and the files are counted by it.
    let used = want.compact();
    for (z, got) in want.zones.iter_mut().zip(&s.patch.zones) {
        z.name.clone_from(&got.name);
    }
    // They are found in the order of the list.
    let order: Vec<u16> = {
        let mut seen = vec![];
        for z in &want.zones {
            if !seen.contains(&z.sample) {
                seen.push(z.sample);
            }
        }
        seen
    };
    for z in &mut want.zones {
        z.sample = order.iter().position(|o| *o == z.sample).unwrap() as u16;
    }
    assert_eq!(s.patch, want);
    assert!(s.patch.zones[0].name.contains("Zone 0"));
    for (i, place) in order.iter().enumerate() {
        let from = &bank[used[*place as usize] as usize];
        assert_eq!(s.bank[i].frames, from.frames);
        let (a, b) = (s.bank[i].samples(0, from.frames)?, from.samples(0, from.frames)?);
        assert!(a.iter().zip(&b).all(|(a, b)| a.to_bits() == b.to_bits()));
    }
    // Once more, and nothing moves any further.
    let again = dir.path().join("Again.multisample");
    saved(&again, &s.patch, &s.bank)?;
    let twice = open(&again)?;
    let plainly = |p: &Patch| {
        let mut p = p.clone();
        p.zones.iter_mut().for_each(|z| z.name.clear());
        p
    };
    assert_eq!(plainly(&twice.patch), plainly(&s.patch));
    assert!(saved(&path, &p, &bank).is_err(), "no file is replaced");
    Ok(())
}

#[test]
fn what_the_format_cannot_hold_is_named() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("Less.multisample");
    let (mut p, bank) = full()?;
    p.zones.truncate(1);
    p.set("filter.cutoff", 900.);
    p.set("amp_env.release", 800.);
    p.set("play.level", -3.);
    p.set("play.tune", 2.);
    p.set("group1.level", -2.);
    p.set("group1.tune", 1.);
    p.set("group1_env.own", 1.);
    p.set("group3.pan", 50.);
    let first = p.zones[0].clone();
    let z = &mut p.zones[0];
    (z.group, z.gain, z.cents, z.pan) = (1, -1., 50, 0.5);
    (z.once, z.way, z.choke) = (true, Way::Texture, 3);
    (z.marks, z.own) = (vec![2_000], Some(Own::default()));
    for (a, b) in [(0.5, 1.), (0., 0.5)] {
        let mut z = first.clone();
        (z.chance, z.low, z.high) = (Some((a, b)), 100, 110);
        z.name = format!("By {a}");
        p.zones.push(z);
    }
    let mut z = first.clone();
    (z.late, z.name) = (true, "Let go".into());
    p.zones.push(z);
    let r = saved(&path, &p, &bank)?;
    for what in [
        "Filter: Cutoff",
        "Amp envelope: Release",
        "Group 1 envelope: Envelope",
        "when the key comes up, left out: Let go",
        "Pan of zones",
        "play to their end",
        "than by speed",
        "cut each other off",
        "Slices",
        "Envelopes and cutoffs of zones",
    ] {
        assert!(says(&r, Fate::Dropped, what), "{what}: {:?}", r.0);
    }
    assert!(!r.0.iter().any(|l| l.1.contains("Group 3")), "{:?}", r.0);
    assert!(says(&r, Fate::Approximated, "by chance"), "{:?}", r.0);
    let s = open(&path)?;
    let z = &s.patch.zones;
    assert_eq!(z.len(), 3);
    // The sampler's and the group's level and tuning are in the sample.
    assert_eq!((z[0].gain, z[0].cents, z[0].root), (-6., 350, first.root));
    let names: Vec<_> = z[1..].iter().map(|z| (z.turn, z.low)).collect();
    assert_eq!(names, [(1, 100), (2, 100)]);
    p.zones.iter_mut().for_each(|z| z.late = true);
    assert!(saved(&dir.path().join("x"), &p, &bank).is_err());
    assert!(saved(&dir.path().join("y"), &Patch::new(Kind::Fm), &bank).is_err());
    Ok(())
}

#[test]
fn broken_and_oversized_archives_are_refused() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("Bad.multisample");
    let tone = || ("a.wav", wav(48_000, 2, 100));
    let fails = |list: &str, files: &[(&str, Vec<u8>)]| -> Result<String> {
        archive(&path, list, files)?;
        let e = open(&path).err().with_context(|| format!("read: {list}"))?;
        Ok(format!("{e:#}"))
    };
    let sample = r#"<sample file="a.wav"/>"#;
    assert!(fails("<other/>", &[tone()])?.contains("not a file with several"));
    assert!(fails("<multisample/>", &[tone()])?.contains("no samples"));
    assert!(fails("<multisample><sample", &[tone()])?.contains("list of samples is damaged"));
    let one = format!("<multisample>{sample}</multisample>");
    assert!(fails(&one, &[])?.contains("None of its samples"));
    // Entities could grow without end, so there are none.
    let grows = format!("<!DOCTYPE x [<!ENTITY a \"aaaa\">]>{one}");
    assert!(fails(&grows, &[tone()])?.contains("damaged"));
    // A list beyond its limit is not unpacked, though it is small in the file.
    let huge = format!("<multisample>{}{sample}</multisample>", " ".repeat(17 << 20));
    assert!(fails(&huge, &[tone()])?.contains("larger than 16 MiB"));
    assert!(std::fs::metadata(&path)?.len() < 1 << 20);
    // A sample that states more than is there is a sample that cannot be read.
    let mut lies = wav(48_000, 2, 100);
    lies[40..44].copy_from_slice(&0xffff_fff0u32.to_le_bytes());
    archive(&path, &one, &[("a.wav", lies)])?;
    if let Ok(s) = open(&path) {
        assert!(s.bank[0].frames <= 100);
    }
    // Names cannot lead out of the archive.
    let out = one.replace("a.wav", "../a.wav");
    assert!(fails(&out, &[tone()])?.contains("None of its samples"));
    std::fs::write(&path, b"nothing of the kind")?;
    assert!(open(&path).is_err());
    // More samples than a sampler holds.
    let many = format!("<multisample>{}</multisample>", sample.repeat(1_100));
    archive(&path, &many, &[tone()])?;
    let s = open(&path)?;
    assert_eq!((s.patch.zones.len(), s.bank.len()), (MAX_ZONES, 1));
    assert!(says(&s.report, Fate::Dropped, "after the first 1024"));
    // Numbers that make no sense are held or left out.
    archive(
        &path,
        r#"<multisample><sample file="a.wav" sample-start="-5" sample-stop="1e300" gain="1e9" group="-7">
           <key root="-400" tune="NaN" low="-3" high="900"/><velocity low="1e9"/></sample>
           <sample file="a.wav" gain="inf" group="99999999999"><key root="1e99" tune="-1e99"/>
           <loop mode="loop" start="90" stop="80" fade="7"/></sample></multisample>"#,
        &[tone()],
    )?;
    let s = open(&path)?;
    assert!(s.patch.zones.iter().all(Zone::valid));
    assert!(says(&s.report, Fate::Dropped, "without any length"), "{:?}", s.report.0);
    Ok(())
}

#[test]
fn damage_anywhere_in_an_archive_does_no_harm() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("Good.multisample");
    let (p, bank) = full()?;
    saved(&path, &p, &bank)?;
    let good = std::fs::read(&path)?;
    let bad = dir.path().join("bad.multisample");
    let mut n = Noise::new(3);
    let mut refused = 0;
    for i in 0..300 {
        let mut data = good.clone();
        if i % 2 == 0 {
            data.truncate((good.len() * i) / 300);
        } else {
            let at = ((n.white() * 0.5 + 0.5) * good.len() as f32) as usize % good.len();
            data[at] ^= 0x55;
        }
        std::fs::write(&bad, data)?;
        match open(&bad) {
            Ok(s) => assert!(s.patch.zones.iter().all(Zone::valid)),
            Err(_) => refused += 1,
        }
    }
    assert!(refused > 250, "{refused} of 300");
    Ok(())
}

#[test]
fn a_sampler_without_words_saves_as_before() -> Result<()> {
    let (mut p, _) = full()?;
    let with = serde_json::to_string(&p)?;
    assert_eq!(serde_json::from_str::<Patch>(&with)?, p);
    p.origin = None;
    let without = serde_json::to_string(&p)?;
    assert!(with.contains("origin") && !without.contains("origin"));
    let long = with.replace("dark", &"x".repeat(81));
    assert!(serde_json::from_str::<Patch>(&long).is_err());
    Ok(())
}
