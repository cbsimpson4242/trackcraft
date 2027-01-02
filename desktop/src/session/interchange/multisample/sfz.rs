// SPDX-License-Identifier: GPL-3.0-or-later
//! SFZ: a text that lists regions, with audio files beside it.
use super::*;
use crate::audio::exact::Exact;
use crate::audio::instruments::{key_of, TURNS, UNCHOKED};

/// Longest text, with everything it includes.
const MOST: u64 = 8 << 20;
/// Files that one text may include, and how deep.
const FILES: usize = 64;
const DEEP: usize = 8;
const DEFINES: usize = 2_048;
/// Longest line once its names have been filled in.
const LINE: usize = 1 << 16;

/// Names and values in the order they were written.
type Opcodes = Vec<(String, String)>;
/// What a region is worth at each level above it.
#[derive(Default)]
struct Reader {
    defines: Vec<(String, String)>,
    files: usize,
    left: u64,
    /// `<control>`, `<global>`, `<master>` and `<group>`.
    control: Opcodes,
    levels: [Opcodes; 3],
    header: String,
    regions: Vec<Region>,
    region: Option<Opcodes>,
    report: Report,
}
struct Region {
    opcodes: Opcodes,
    /// `default_path` and note offset as they were at this place.
    path: String,
    shift: i32,
}

pub(super) fn read(path: &Path, progress: &Progress) -> Result<Sound> {
    let mut r = Reader {
        left: MOST,
        ..Default::default()
    };
    let folder = path.parent().unwrap_or(Path::new(""));
    r.file(path, folder, 0)?;
    r.close();
    ensure!(!r.regions.is_empty(), "This file has no regions");
    r.build(folder, progress)
}
/// Without comments. A mark inside a file name such as `a//b` does not occur.
fn bare(line: &str) -> &str {
    line.split("//").next().unwrap_or("")
}
impl Reader {
    fn file(&mut self, path: &Path, folder: &Path, depth: usize) -> Result<()> {
        ensure!(depth <= DEEP, "This file includes others too deeply");
        self.files += 1;
        ensure!(self.files <= FILES, "This file includes too many others");
        let file = File::open(path).with_context(|| told!("No file {path}", path = path.display()))?;
        ensure!(file.metadata()?.is_file(), "Not a regular file");
        let mut data = vec![];
        file.take(self.left + 1).read_to_end(&mut data)?;
        ensure!(
            data.len() as u64 <= self.left,
            "This file is too large for a list of regions"
        );
        self.left -= data.len() as u64;
        let text = String::from_utf8_lossy(&data);
        let mut comment = false;
        for line in text.lines() {
            let line = self.uncomment(line, &mut comment);
            let line = bare(&line).trim();
            if let Some(rest) = line.strip_prefix("#include") {
                let name = rest.trim().trim_matches('"').replace('\\', "/");
                match find(folder, &name) {
                    Some(next) => self.file(&next, folder, depth + 1)?,
                    None => self.report.lost(told!("Included file not found: {name}", name)),
                }
                continue;
            }
            if let Some(rest) = line.strip_prefix("#define") {
                let mut words = rest.split_whitespace();
                if let (Some(name), Some(value)) = (words.next(), words.next()) {
                    let known = self.defines.iter().position(|d| d.0 == name);
                    match known {
                        Some(i) => self.defines[i].1 = value.into(),
                        None if self.defines.len() < DEFINES && name.len() > 1 => {
                            self.defines.push((name.into(), value.into()));
                            // Longer names first, so that $AB is not $A.
                            self.defines.sort_by_key(|d| std::cmp::Reverse(d.0.len()));
                        }
                        None => {}
                    }
                }
                continue;
            }
            let line = self.fill(line)?;
            self.line(&line);
        }
        Ok(())
    }
    /// Without what stands between `/*` and `*/`, which may span lines.
    fn uncomment(&self, line: &str, inside: &mut bool) -> String {
        let (mut out, mut rest) = (String::new(), line);
        loop {
            let mark = if *inside { "*/" } else { "/*" };
            let Some(at) = rest.find(mark) else {
                if !*inside {
                    out += rest;
                }
                return out;
            };
            if !*inside {
                out += &rest[..at];
            }
            rest = &rest[at + 2..];
            *inside = !*inside;
        }
    }
    fn fill(&self, line: &str) -> Result<String> {
        let mut out = line.to_string();
        if !out.contains('$') {
            return Ok(out);
        }
        for (name, value) in &self.defines {
            if out.contains(name.as_str()) {
                out = out.replace(name.as_str(), value);
                ensure!(out.len() <= LINE, "A line of this file is too long");
            }
        }
        Ok(out)
    }
    fn line(&mut self, line: &str) {
        let mut rest = line.trim_start();
        while !rest.is_empty() {
            if let Some(after) = rest.strip_prefix('<') {
                let Some((name, after)) = after.split_once('>') else {
                    return;
                };
                self.open(&name.trim().to_ascii_lowercase());
                rest = after.trim_start();
                continue;
            }
            // A value goes on to the next header, or to the next name with an
            // equals sign, since file names have spaces.
            let Some((name, after)) = rest.split_once('=') else {
                return;
            };
            let end = ends(after);
            let name = name.split_whitespace().last().unwrap_or("");
            self.opcode(name.to_ascii_lowercase(), after[..end].trim().into());
            rest = after[end..].trim_start();
        }
    }
    fn open(&mut self, name: &str) {
        self.close();
        self.header = name.into();
        match name {
            "region" => self.region = Some(vec![]),
            "control" => {}
            "global" => self.levels = Default::default(),
            "master" => (self.levels[1], self.levels[2]) = (vec![], vec![]),
            "group" => self.levels[2].clear(),
            other => self.report.lost(told!("Section <{tidy}>", tidy = tidy(other, 20))),
        }
    }
    fn opcode(&mut self, name: String, value: String) {
        if name.is_empty() || name.len() > 64 {
            return;
        }
        let list = match self.header.as_str() {
            "control" => &mut self.control,
            "global" => &mut self.levels[0],
            "master" => &mut self.levels[1],
            "group" => &mut self.levels[2],
            "region" => match &mut self.region {
                Some(r) => r,
                None => return,
            },
            _ => return,
        };
        // A later one replaces an earlier one.
        match list.iter().position(|o| o.0 == name) {
            Some(i) => list[i].1 = value,
            None if list.len() < 1_024 => list.push((name, value)),
            None => {}
        }
    }
    fn close(&mut self) {
        let Some(own) = self.region.take() else {
            return;
        };
        if self.regions.len() >= MAX_ZONES {
            self.report
                .lost(told!("Regions after the first {MAX_ZONES}", MAX_ZONES));
            return;
        }
        let mut opcodes: Opcodes = vec![];
        for (name, value) in self.levels.iter().flatten().chain(&own) {
            match opcodes.iter_mut().find(|o| o.0 == *name) {
                Some(o) => o.1.clone_from(value),
                None => opcodes.push((name.clone(), value.clone())),
            }
        }
        let get = |name: &str| self.control.iter().find(|o| o.0 == name).map(|o| &o.1);
        let number = |name: &str| get(name).and_then(|v| v.parse::<i32>().ok()).unwrap_or(0);
        self.regions.push(Region {
            opcodes,
            path: get("default_path").cloned().unwrap_or_default(),
            shift: number("note_offset").saturating_add(number("octave_offset").saturating_mul(12)),
        });
    }

    fn build(mut self, folder: &Path, progress: &Progress) -> Result<Sound> {
        for (name, _) in &self.control {
            if !matches!(
                name.as_str(),
                "default_path" | "note_offset" | "octave_offset"
            ) {
                self.report.lost(told!("Setting {name}", name));
            }
        }
        let mut patch = plain();
        let mut shelf = Shelf::new(progress);
        let mut groups = Groups::default();
        // How far velocity counts and bends reach are one setting here.
        let first = &self.regions[0].opcodes;
        let global = |name: &str| {
            let value = first.iter().find(|o| o.0 == name)?;
            value.1.parse::<f32>().ok().filter(|v| v.is_finite())
        };
        if let Some(v) = global("amp_veltrack") {
            patch.set("amp_env.velocity", v.clamp(0., 100.));
        }
        if let Some(v) = global("bend_up") {
            patch.set("voice.bend", (v / 100.).clamp(0., 48.));
        }
        let mut missing = 0;
        for region in std::mem::take(&mut self.regions) {
            let sample = region.opcodes.iter().find(|o| o.0 == "sample");
            let Some((_, name)) = sample else {
                self.report.lost("Regions without a sample");
                continue;
            };
            if name.starts_with('*') {
                let name = tidy(name, 20);
                self.report.lost(told!("Built-in sound {name}", name));
                continue;
            }
            let place = format!("{}{name}", region.path).replace('\\', "/");
            let found = match find(folder, &place) {
                Some(file) => shelf.take(&file)?,
                None => None,
            };
            let Some((sample, scale, hint)) = found else {
                missing += 1;
                if missing <= 20 {
                    let place = tidy(&place, 80);
                    self.report
                        .lost(told!("Sample not found or not readable: {place}", place));
                }
                continue;
            };
            let frames = shelf.bank[sample as usize].frames;
            let stem = Path::new(&place).file_stem().unwrap_or_default();
            let name = tidy(&stem.to_string_lossy(), 80);
            let z = Zone::new(name, sample, frames, 60);
            match self.zone(z, &region, scale, hint, &mut groups) {
                Some(z) => patch.zones.push(z),
                None => self.report.lost("Regions that no key can play"),
            }
        }
        ensure!(!patch.zones.is_empty(), "None of its samples could be read");
        self.report.kept(told!("{zones} zones", zones = patch.zones.len()));
        let bank = shelf.bank;
        Ok(Sound {
            patch,
            bank,
            report: self.report,
        })
    }
    /// Turn the opcodes of a region into a zone. None if it could never play.
    fn zone(
        &mut self,
        mut z: Zone,
        region: &Region,
        scale: f64,
        hint: Hint,
        groups: &mut Groups,
    ) -> Option<Zone> {
        let frames = z.end;
        let place = |v: f64| (v.max(0.) * scale).round().min(frames as f64) as u64;
        let mut own = Own::default();
        let mut shaped = false;
        let (mut root, mut tune, mut key) = (None, 0f64, None);
        let (mut start, mut end) = (0u64, frames);
        // What the file itself loops counts unless the text says otherwise.
        let file = hint.region.map(|(a, b)| (place(a as f64), place(b as f64)));
        let (mut from, mut to) = (file.map(|f| f.0), file.map(|f| f.1));
        let mut mode = file.map(|_| "loop_continuous".to_string());
        let (mut count, mut turn, mut fade) = (1i64, 0i64, 0u64);
        let (mut low, mut high) = (0f32, 1f32);
        // Fades in and out: start and end, over keys and velocities.
        let mut cross = [[None::<i32>; 2]; 4];
        for (name, text) in &region.opcodes {
            let number = text.parse::<f64>().ok().filter(|v| v.is_finite());
            let v = number.unwrap_or(0.);
            let whole = v.clamp(-1e9, 1e9) as i64;
            let note = || -> Option<i32> {
                let key = match number {
                    Some(v) => v.clamp(-128., 255.) as i32,
                    None => key_of(text)?.into(),
                };
                Some(key + region.shift.clamp(-128, 128))
            };
            let ms = (v * 1_000.).clamp(0., Own::LONGEST as f64) as f32;
            let level = v.clamp(0., 127.) as i32;
            match name.as_str() {
                "sample" => {}
                "key" => key = note(),
                "lokey" => z.low = held(note()?)?,
                "hikey" => z.high = held(note()?)?,
                "pitch_keycenter" if text == "sample" => root = hint.root.map(i32::from),
                "pitch_keycenter" => root = note(),
                "lovel" => z.soft = level.max(1) as u8,
                "hivel" => z.loud = level as u8,
                "tune" | "pitch" => tune += v.clamp(-9_600., 9_600.),
                "transpose" => tune += v.clamp(-96., 96.) * 100.,
                "volume" | "gain" => z.gain += v.clamp(-144., 48.) as f32,
                "amplitude" => {
                    let share = (v / 100.).max(1e-3) as f32;
                    z.gain += 20. * share.xlog10();
                }
                "pan" => z.pan = (v / 100.).clamp(-1., 1.) as f32,
                "offset" => start = place(v),
                // The last frame that is heard.
                "end" if v < 0. => return None,
                "end" => end = place(v + 1.),
                "loop_mode" | "loopmode" => mode = Some(text.clone()),
                "loop_start" | "loopstart" => from = Some(place(v)),
                "loop_end" | "loopend" => to = Some(place(v + 1.)),
                "loop_crossfade" => fade = (v.clamp(0., 10.) * RATE as f64) as u64,
                "group" => z.choke = groups.of(whole, &mut self.report),
                "off_by" | "offby" => z.choked_by = groups.of(whole, &mut self.report),
                "trigger" => match text.as_str() {
                    "attack" => {}
                    "release" | "release_key" => z.late = true,
                    other => {
                        let other = tidy(other, 20);
                        self.report
                            .lost(told!("Trigger {other}, played as attack", other));
                    }
                },
                "seq_length" => count = whole.max(1),
                "seq_position" => turn = whole.max(1),
                "lorand" => low = v.clamp(0., 1.) as f32,
                "hirand" => high = v.clamp(0., 1.) as f32,
                "direction" => z.turned = text == "reverse",
                "ampeg_delay" => (own.delay, shaped) = (ms, true),
                "ampeg_attack" => (own.attack, shaped) = (ms, true),
                "ampeg_hold" => (own.hold, shaped) = (ms, true),
                "ampeg_decay" => (own.decay, shaped) = (ms, true),
                "ampeg_sustain" => (own.sustain, shaped) = (v.clamp(0., 100.) as f32, true),
                "ampeg_release" => (own.release, shaped) = (ms, true),
                "cutoff" => own.cutoff = Some(v.clamp(20., 20_000.) as f32),
                "xfin_lokey" => cross[0][0] = note(),
                "xfin_hikey" => cross[0][1] = note(),
                "xfout_lokey" => cross[1][0] = note(),
                "xfout_hikey" => cross[1][1] = note(),
                "xfin_lovel" => cross[2][0] = Some(level),
                "xfin_hivel" => cross[2][1] = Some(level),
                "xfout_lovel" => cross[3][0] = Some(level),
                "xfout_hivel" => cross[3][1] = Some(level),
                // For the whole sound, and read from its first region.
                "amp_veltrack" | "bend_up" => {}
                // These say what already happens here.
                "bend_down" | "ampeg_start" | "xf_keycurve" | "xf_velcurve" | "off_mode" => {}
                "pitch_keytrack" if v == 100. => {}
                other => self.report.lost(told!("Opcode {other}", other = crate::lang::own(other))),
            }
        }
        if let Some(key) = key {
            let key = held(key)?;
            (z.low, z.high) = (key, key);
            root = root.or(Some(key.into()));
        }
        let center = root.unwrap_or(60);
        // What a zone cannot tune, its root does.
        let more = (tune / 100.).round();
        z.root = (center - more as i32).clamp(0, 127) as u8;
        z.cents = (tune - more * 100. + f64::from(center - more as i32 - i32::from(z.root)) * -100.)
            .clamp(-1_200., 1_200.) as i16;
        for (i, [a, b]) in cross.into_iter().enumerate() {
            let (Some(a), Some(b)) = (a, b) else { continue };
            // Outside of the fade there is nothing on one side.
            let wide = (b - a).clamp(0, 126) as u8;
            let edge = |x: i32| x.clamp(0, 127) as u8;
            match i {
                0 => z.low = z.low.max(edge(a)),
                1 => z.high = z.high.min(edge(b)),
                2 => z.soft = z.soft.max(edge(a).max(1)),
                _ => z.loud = z.loud.min(edge(b)),
            }
            z.fades[i] = wide;
        }
        if z.low > z.high || z.soft > z.loud || start >= end {
            return None;
        }
        (z.start, z.end) = (start, end);
        if count > TURNS.into() || turn > TURNS.into() {
            self.report.lost(told!("Turns after the first {TURNS}", TURNS));
            if turn > TURNS.into() {
                return None;
            }
        }
        if count > 1 {
            z.turn = turn.max(1) as u8;
        }
        if (low, high) != (0., 1.) {
            if low >= high {
                return None;
            }
            z.chance = Some((low, high));
        }
        let turns = match mode.as_deref() {
            Some("one_shot") => {
                z.once = true;
                false
            }
            Some("loop_sustain") => {
                z.leave = true;
                true
            }
            Some("loop_continuous") => true,
            _ => false,
        };
        if turns {
            fit(&mut z, Some((from.unwrap_or(0), to.unwrap_or(end))), fade);
        }
        z.leave &= z.repeat.is_some();
        if z.choke > 0 && z.choked_by == 0 {
            // Only `off_by` ends a region, not its own group.
            z.choked_by = UNCHOKED;
        }
        z.gain = z.gain.clamp(-60., 24.);
        if own.cutoff.is_some() && !shaped {
            // Only the filter is its own, but both go together.
            own.release = 30.;
        }
        if shaped || own.cutoff.is_some() {
            z.own = Some(own);
        }
        Some(z)
    }
}
/// A key that exists. Some files use -1 for none.
fn held(key: i32) -> Option<u8> {
    (0..128).contains(&key).then_some(key as u8)
}
/// Where a value ends: at a header, or where the next name begins.
fn ends(text: &str) -> usize {
    let bytes = text.as_bytes();
    let mut space = None;
    for (i, b) in bytes.iter().enumerate() {
        match b {
            b'<' => return i,
            b' ' | b'\t' => space = Some(i),
            b'=' => {
                let Some(at) = space else { continue };
                let word = &bytes[at + 1..i];
                let name = |b: &u8| b.is_ascii_alphanumeric() || *b == b'_';
                if !word.is_empty() && word.iter().all(name) {
                    return at;
                }
            }
            _ => {}
        }
    }
    text.len()
}
/// A file below a folder, or beside it. Names from systems that do not tell
/// large letters from small ones are found, too.
fn find(folder: &Path, name: &str) -> Option<PathBuf> {
    let drive = name.as_bytes().get(1) == Some(&b':');
    if name.is_empty() || name.starts_with('/') || drive || name.contains('\0') {
        return None;
    }
    let mut at = folder.to_owned();
    let (mut up, parts) = (0, name.split('/').filter(|p| !p.is_empty() && *p != "."));
    for part in parts {
        if part == ".." {
            // Samples often lie in a folder next to the texts, but no further.
            up += 1;
            if up > 3 {
                return None;
            }
            at.push(part);
            continue;
        }
        let next = at.join(part);
        if next.exists() {
            at = next;
            continue;
        }
        let small = part.to_lowercase();
        let mut all = std::fs::read_dir(&at).ok()?.flatten().take(20_000);
        let same = all.find(|e| e.file_name().to_string_lossy().to_lowercase() == small)?;
        at = same.path();
    }
    at.is_file().then_some(at)
}
