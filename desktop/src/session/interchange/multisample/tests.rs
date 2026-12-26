// SPDX-License-Identifier: GPL-3.0-or-later
//! Files are made here, byte by byte, and then damaged.
use super::*;
use crate::{
    audio::instruments::{dsp::Noise, Way, UNCHOKED},
    session::{bank::keep, interchange::Fate},
};

fn wav(path: &Path, rate: u32, channels: u16, frames: usize, smpl: Option<(u8, u32, u32)>) {
    let mut data = vec![];
    for i in 0..frames {
        for c in 0..channels {
            let x = ((i as f32 * 0.05).sin() * 12_000.) as i16 / (c as i16 + 1);
            data.extend(x.to_le_bytes());
        }
    }
    let mut out = b"RIFF\0\0\0\0WAVEfmt ".to_vec();
    out.extend(16u32.to_le_bytes());
    out.extend([1u16, channels].map(u16::to_le_bytes).concat());
    out.extend(rate.to_le_bytes());
    out.extend((rate * u32::from(channels) * 2).to_le_bytes());
    out.extend([channels * 2, 16].map(u16::to_le_bytes).concat());
    if let Some((root, from, to)) = smpl {
        out.extend(b"smpl");
        out.extend(60u32.to_le_bytes());
        let mut row = [0u32; 15];
        (row[3], row[7], row[11], row[12]) = (root.into(), 1, from, to - 1);
        out.extend(row.map(u32::to_le_bytes).concat());
    }
    out.extend(b"data");
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(data);
    let size = out.len() as u32 - 8;
    out[4..8].copy_from_slice(&size.to_le_bytes());
    std::fs::write(path, out).unwrap();
}
fn lost(s: &Sound, what: &str) -> bool {
    let all = s.report.0.iter();
    all.filter(|l| l.0 == Fate::Dropped)
        .any(|l| l.1.contains(what))
}

#[test]
fn sfz_regions_become_zones() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let folder = dir.path().join("Samples");
    std::fs::create_dir(&folder)?;
    wav(&folder.join("Low C.wav"), 48_000, 1, 9_600, None);
    wav(
        &folder.join("High.wav"),
        24_000,
        2,
        4_800,
        Some((72, 1_000, 3_000)),
    );
    wav(&folder.join("off.wav"), 48_000, 2, 2_400, None);
    let more = dir.path().join("more.sfz");
    std::fs::write(
        &more,
        "<region> sample=off.wav trigger=release key=$KEY volume=-6\n",
    )?;
    let path = dir.path().join("Test sound.sfz");
    std::fs::write(
        &path,
        "// A comment\n\
         <control> default_path=samples\\ note_offset=0 label_cc1=Wheel\n\
         #define $KEY 40\n\
         <global> ampeg_release=0.25 amp_veltrack=60\n\
         <group> lovel=1 hivel=80 seq_length=2 /* not\n\
         this */ group=1 off_by=2\n\
         <region> sample=Low C.wav lokey=c2 hikey=59 pitch_keycenter=C3 tune=20 seq_position=1\n\
           offset=100 end=8099 pan=-50 loop_mode=one_shot\n\
         <region> sample=low c.WAV lokey=36 hikey=59 pitch_keycenter=48 seq_position=2 transpose=-1\n\
           loop_mode=loop_sustain loop_start=1000 loop_end=4999 loop_crossfade=0.01\n\
         <group> lorand=0.5 hirand=1 group=2 cutoff=2500 fil_type=lpf_2p\n\
         <region> sample=high.wav key=72 pitch_keycenter=sample xfin_lovel=20 xfin_hivel=60\n\
         #include \"more.sfz\"\n\
         <region> sample=nothing.wav key=5\n\
         <region> sample=*saw key=6\n\
         <region> sample=high.wav lokey=-1 hikey=-1\n\
         <curve> curve_index=7\n",
    )?;
    let s = read(&path, 0, &Progress::default())?;
    let z = &s.patch.zones;
    assert_eq!(s.patch.name, "Test sound");
    assert_eq!((z.len(), s.bank.len()), (4, 3), "{:?}", s.report.0);
    assert_eq!(s.patch.get("amp_env.velocity"), Some(60.));
    assert_eq!(
        (z[0].low, z[0].high, z[0].root, z[0].cents),
        (36, 59, 48, 20)
    );
    assert_eq!(
        (z[0].soft, z[0].loud, z[0].turn, z[0].once),
        (1, 80, 1, true)
    );
    assert_eq!((z[0].start, z[0].end, z[0].pan), (100, 8_100, -0.5));
    assert_eq!((z[0].choke, z[0].choked_by), (1, 2));
    assert_eq!(z[0].own.unwrap().release, 250.);
    assert_eq!((z[1].root, z[1].turn, z[1].leave), (49, 2, true));
    assert_eq!((z[1].repeat, z[1].fade), (Some((1_000, 5_000)), 480));
    assert_eq!(z[1].sample, z[0].sample);
    // Places are frames of the file, which runs at half our rate.
    assert_eq!((z[2].root, z[2].low, z[2].high), (72, 72, 72));
    assert_eq!((z[2].repeat, z[2].end), (Some((2_000, 6_000)), 9_600));
    assert_eq!((z[2].chance, z[2].choked_by), (Some((0.5, 1.)), UNCHOKED));
    assert_eq!((z[2].soft, z[2].fades), (20, [0, 0, 40, 0]));
    assert_eq!(z[2].own.unwrap().cutoff, Some(2_500.));
    assert_eq!((z[3].low, z[3].late, z[3].gain), (40, true, -6.));
    for what in [
        "fil_type",
        "label_cc1",
        "nothing.wav",
        "*saw",
        "<curve>",
        "no key can play",
    ] {
        assert!(lost(&s, what), "{what}: {:?}", s.report.0);
    }
    Ok(())
}

#[test]
fn sfz_files_cannot_lead_anywhere_or_grow() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let inner = dir.path().join("a/b/c/d");
    std::fs::create_dir_all(&inner)?;
    wav(&dir.path().join("x.wav"), 48_000, 1, 100, None);
    wav(&inner.join("y.wav"), 48_000, 1, 100, None);
    let path = inner.join("t.sfz");
    let absolute = dir.path().join("x.wav");
    let full = absolute.display();
    let text = |s: &str| std::fs::write(&path, s).unwrap();
    text(&format!(
        "<region>sample=y.wav<region>sample={full}<region>sample=../../../../x.wav\
         <region>sample=../../../../../x.wav"
    ));
    let s = read(&path, 0, &Progress::default())?;
    assert_eq!(s.patch.zones.len(), 1, "only the one beside it");
    // It includes itself, and defines what grows without end.
    text("#include \"t.sfz\"\n<region>sample=y.wav");
    assert!(read(&path, 0, &Progress::default()).is_err());
    let mut bomb = String::from("#define $a00 xx$b\n");
    for i in 0..40 {
        bomb += &format!("#define $a{:02} $a{i:02}$a{i:02}\n", i + 1);
    }
    bomb += "<region>sample=y.wav note=$a40$a40$a39\n";
    text(&bomb);
    let _ = read(&path, 0, &Progress::default());
    let mut many = String::new();
    for i in 0..3_000 {
        many += &format!("<region>sample=y.wav key={}\n", i % 128);
    }
    text(&many);
    let s = read(&path, 0, &Progress::default())?;
    assert_eq!((s.patch.zones.len(), s.bank.len()), (MAX_ZONES, 1));
    assert!(lost(&s, "Regions after"));
    text("nothing here");
    assert!(read(&path, 0, &Progress::default()).is_err());
    // Numbers that are none, or too large, never break it.
    let odd = [
        "nan",
        "inf",
        "-inf",
        "1e999",
        "-1e30",
        "99999999999999999999",
        "",
        "c",
        "#",
        "\u{e9}",
    ];
    let names = [
        "key",
        "lokey",
        "hikey",
        "lovel",
        "hivel",
        "tune",
        "transpose",
        "volume",
        "pan",
        "offset",
        "end",
        "loop_start",
        "loop_end",
        "loop_crossfade",
        "group",
        "off_by",
        "seq_length",
        "seq_position",
        "lorand",
        "hirand",
        "ampeg_attack",
        "ampeg_sustain",
        "ampeg_release",
        "cutoff",
        "xfin_lokey",
        "xfin_hikey",
        "xfout_lovel",
        "xfout_hivel",
        "amplitude",
        "pitch_keycenter",
        "loop_mode",
        "trigger",
        "direction",
        "amp_veltrack",
        "bend_up",
        "note_offset",
        "octave_offset",
    ];
    for name in names {
        for value in odd {
            text(&format!(
                "<control>{name}={value}\n<region>sample=y.wav loop_mode=loop_continuous \
                 xfin_lokey=1 xfin_hikey=5 {name}={value}\n"
            ));
            if let Ok(s) = read(&path, 0, &Progress::default()) {
                assert!(s.patch.zones.iter().all(Zone::valid), "{name}={value}");
            }
        }
    }
    Ok(())
}

// ------------------------------------------------------------- SoundFonts

fn chunk(id: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut out = id.to_vec();
    out.extend((body.len() as u32).to_le_bytes());
    out.extend(body);
    if body.len() % 2 == 1 {
        out.push(0);
    }
    out
}
fn list(id: &[u8; 4], parts: &[Vec<u8>]) -> Vec<u8> {
    chunk(b"LIST", &[id.to_vec(), parts.concat()].concat())
}
fn name(text: &str) -> Vec<u8> {
    let mut out = text.as_bytes().to_vec();
    out.resize(20, 0);
    out
}
/// Generators of each zone, as (kind, value).
type Gens<'a> = &'a [&'a [(u16, i32)]];
fn bags(all: &[Gens]) -> (Vec<u16>, Vec<u8>, Vec<u8>) {
    let (mut starts, mut bag, mut gen) = (vec![], vec![], vec![]);
    for zones in all {
        starts.push((bag.len() / 4) as u16);
        for z in *zones {
            bag.extend(((gen.len() / 4) as u16).to_le_bytes());
            bag.extend([0, 0]);
            for (kind, value) in *z {
                gen.extend(kind.to_le_bytes());
                gen.extend((*value as i16).to_le_bytes());
            }
        }
    }
    starts.push((bag.len() / 4) as u16);
    bag.extend(((gen.len() / 4) as u16).to_le_bytes());
    bag.extend([0, 0]);
    gen.extend([0; 4]);
    (starts, bag, gen)
}
fn font() -> Vec<u8> {
    let frames = 4_000u32;
    let mut smpl = vec![];
    // A mono sample, then a pair, each followed by silence.
    for part in 0..3 {
        for i in 0..frames {
            let x = ((i as f32 * 0.1).sin() * 16_000.) as i16 / (part + 1);
            smpl.extend(x.to_le_bytes());
        }
        smpl.extend([0; 92]);
    }
    let far = |i: u32| i * (frames + 46);
    let sample = |text: &str, i: u32, rate: u32, root: u8, fine: i8, link: u16, side: u16| {
        let mut out = name(text);
        for v in [far(i), far(i) + frames, far(i) + 500, far(i) + 3_500, rate] {
            out.extend(v.to_le_bytes());
        }
        out.extend([root, fine as u8]);
        out.extend(link.to_le_bytes());
        out.extend(side.to_le_bytes());
        out
    };
    let shdr = [
        sample("Tone", 0, 24_000, 60, -10, 0, 1),
        sample("Pad L", 1, 48_000, 64, 0, 2, 4),
        sample("Pad R", 2, 48_000, 64, 0, 1, 2),
        sample("EOS", 0, 0, 0, 0, 0, 0),
    ]
    .concat();
    let keys = |a: i32, b: i32| a | b << 8;
    let (iat, ibag, igen) = bags(&[
        &[
            // What the zones start from.
            &[(gen_of("release"), 1_200), (gen_of("attack"), -12_000)],
            &[
                (43, keys(0, 59)),
                (54, 1),
                (51, -1),
                (52, 25),
                (8, 8_400),
                (37, 200),
                (16, 300),
                (53, 0),
            ],
            &[
                (43, keys(60, 127)),
                (44, keys(1, 90)),
                (54, 3),
                (57, 5),
                (58, 62),
                (53, 0),
            ],
        ],
        &[
            &[(17, -500), (54, 1), (3, -100), (53, 1)],
            &[(17, 500), (54, 1), (3, -100), (53, 2)],
        ],
    ]);
    let (pat, pbag, pgen) = bags(&[
        &[&[(43, keys(10, 100)), (48, 60), (51, 2), (41, 0)]],
        &[&[(41, 1)]],
    ]);
    let mut inst = vec![];
    for (text, at) in ["Both", "Pad", "EOI"].iter().zip(iat) {
        inst.extend(name(text));
        inst.extend(at.to_le_bytes());
    }
    let mut phdr = vec![];
    for (i, (text, at)) in ["Second", "First", "EOP"].iter().zip(pat).enumerate() {
        phdr.extend(name(text));
        // Number, bank and first zone.
        phdr.extend([[5u16, 1, 0][i], 0, at].map(u16::to_le_bytes).concat());
        phdr.extend([0; 12]);
    }
    let body = [
        b"sfbk".to_vec(),
        list(
            b"INFO",
            &[chunk(b"ifil", &[2, 0, 1, 0]), chunk(b"INAM", b"Test\0")],
        ),
        list(b"sdta", &[chunk(b"smpl", &smpl)]),
        list(
            b"pdta",
            &[
                chunk(b"phdr", &phdr),
                chunk(b"pbag", &pbag),
                chunk(b"pmod", &[0; 20]),
                chunk(b"pgen", &pgen),
                chunk(b"inst", &inst),
                chunk(b"ibag", &ibag),
                chunk(b"imod", &[0; 10]),
                chunk(b"igen", &igen),
                chunk(b"shdr", &shdr),
            ],
        ),
    ]
    .concat();
    chunk(b"RIFF", &body)
}
fn gen_of(name: &str) -> u16 {
    match name {
        "attack" => 34,
        _ => 38,
    }
}

#[test]
fn soundfont_presets_become_samplers() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("test.sf2");
    std::fs::write(&path, font())?;
    let all = programs(&path)?;
    let names: Vec<_> = all.iter().map(|p| (p.name.as_str(), p.number)).collect();
    assert_eq!(names, [("First", 1), ("Second", 5)]);
    let s = read(&path, 1, &Progress::default())?;
    let z = &s.patch.zones;
    assert_eq!(
        (s.patch.name.as_str(), z.len(), s.bank.len()),
        ("Second", 2, 1)
    );
    // Ranges of the preset and its instrument meet, and tuning adds up.
    assert_eq!(
        (z[0].low, z[0].high, z[1].low, z[1].high),
        (10, 59, 60, 100)
    );
    assert_eq!((z[1].soft, z[1].loud), (1, 90));
    // Root 60, a semitone up in all, 25 cents up and 10 down.
    assert_eq!((z[0].root, z[0].cents), (59, 15));
    assert_eq!((z[1].root, z[1].cents), (60, -10));
    // Half our rate: every place is twice as far.
    assert_eq!(
        (z[0].end, z[0].repeat, z[0].leave),
        (8_000, Some((1_000, 7_000)), false)
    );
    assert!(z[1].leave && z[1].choke == 1);
    let own = z[0].own.unwrap();
    assert!((own.release - 2_000.).abs() < 1. && own.attack == 0.);
    assert!((own.sustain - 10.).abs() < 0.01, "{}", own.sustain);
    assert!((own.cutoff.unwrap() - 1_046.5).abs() < 1.);
    assert_eq!(z[0].gain, -6.);
    assert!(lost(&s, "chorus") && lost(&s, "Modulators"));
    // Both sides become one stereo sample.
    let s = read(&path, 0, &Progress::default())?;
    let z = &s.patch.zones;
    assert_eq!((z.len(), s.bank.len(), z[0].pan), (1, 1, 0.));
    assert_eq!(z[0].repeat, Some((500, 3_400)));
    let x = s.bank[0].samples(100, 10)?;
    assert!(
        x.chunks(2).all(|f| (f[0] - f[1] * 1.5).abs() < 1e-3),
        "{x:?}"
    );
    // The sound can be saved and played like any other.
    let mut seq = Sequence::new(120, 1);
    seq.play_with(s.patch.clone());
    sequence::instrument_track("Pad".into(), seq, 0, s.bank)?;
    Ok(())
}

#[test]
fn damaged_soundfonts_are_errors_and_never_worse() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("bad.sf2");
    let good = font();
    let check = |data: &[u8]| {
        std::fs::write(&path, data).unwrap();
        let _ = programs(&path);
        for program in [0, 1, 99] {
            if let Ok(s) = read(&path, program, &Progress::default()) {
                assert!(s.patch.zones.iter().all(Zone::valid));
                let frames: Vec<u64> = s.bank.iter().map(|m| m.frames).collect();
                assert!(s.patch.fits(&frames));
            }
        }
    };
    for cut in (0..good.len())
        .step_by(997)
        .chain(good.len() - 700..good.len())
    {
        check(&good[..cut]);
    }
    let mut n = Noise::new(12);
    let mut draw = |most: usize| ((n.white() * 0.5 + 0.5) * most as f32) as usize % most.max(1);
    // Tables lie at the end, and are what everything else hangs on.
    let tables = good.len() - 1_200;
    for round in 0..600 {
        let mut bad = good.clone();
        for _ in 0..1 + draw(6) {
            let at = match round % 3 {
                0 => draw(good.len()),
                _ => tables + draw(1_200),
            };
            bad[at] = [0, 255, 127, 128, draw(256) as u8][draw(5)];
        }
        check(&bad);
    }
    Ok(())
}

// ----------------------------------------------------------------- our own

#[test]
fn a_sampler_file_brings_everything_back() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("Mine.tcsampler");
    let tone = |k: usize| -> Vec<f32> { (0..9_000).map(|i| ((i / k) % 7) as f32 * 0.1).collect() };
    let bank = vec![keep(&tone(3))?, keep(&tone(5))?, keep(&tone(8))?];
    let mut patch = Patch::new(Kind::Sampler).with(&[("motion.speed", 50.), ("grains.size", 120.)]);
    patch.name = "Mine".into();
    for (i, way) in [(2, Way::Texture), (0, Way::Fragments), (2, Way::Spectral)] {
        let mut z = Zone::new(format!("Zone/{i}: \u{e4}"), i, 4_500, 60);
        (z.way, z.turned, z.fades, z.chance) = (way, i == 0, [1, 2, 3, 4], Some((0., 0.5)));
        (z.marks, z.beats) = (vec![100, 2_000], 2.);
        z.own = Some(Own::default());
        (z.choke, z.late) = (3, true);
        z.id = 7;
        patch.zones.push(z);
    }
    write(&path, &patch, &bank, &Progress::default())?;
    assert!(write(&path, &patch, &bank, &Progress::default()).is_err());
    let s = read(&path, 0, &Progress::default())?;
    // Only samples that are used, and nothing of the project they came from.
    let mut want = patch.clone();
    want.compact();
    want.zones.iter_mut().for_each(|z| z.id = 0);
    assert_eq!((s.patch, s.bank.len()), (want, 2));
    for (a, b) in [(0, 0), (1, 2)] {
        assert!(s.bank[a].samples(0, 4_500)? == bank[b].samples(0, 4_500)?);
    }
    // Damaged ones are errors, and never worse.
    let good = std::fs::read(&path)?;
    let bad = dir.path().join("bad.tcsampler");
    let mut n = Noise::new(2);
    for i in 0..300 {
        let mut data = good.clone();
        if i % 2 == 0 {
            data.truncate((good.len() * i) / 300);
        } else {
            let at = ((n.white() * 0.5 + 0.5) * good.len() as f32) as usize % good.len();
            data[at] ^= 0x55;
        }
        std::fs::write(&bad, data)?;
        if let Ok(s) = read(&bad, 0, &Progress::default()) {
            assert!(s.patch.zones.iter().all(Zone::valid));
        }
    }
    assert!(write(
        &bad.with_extension("x"),
        &Patch::new(Kind::Fm),
        &vec![],
        &Progress::default()
    )
    .is_err());
    Ok(())
}
