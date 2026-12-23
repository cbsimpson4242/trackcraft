// SPDX-License-Identifier: GPL-3.0-or-later
//! One 4/4 bar of sixteenth-note triggers. Keep MIDI files separate from project saves.
use super::*;
use midly::{Format, Header, MetaMessage, MidiMessage, Smf, Timing, TrackEvent, TrackEventKind};

pub fn read_midi(path: &Path) -> Result<Vec<(u8, u8, u8)>> {
    ensure!(path.is_file(), "Select a regular MIDI file");
    let mut data = Vec::new();
    File::open(path)?.take(1_048_577).read_to_end(&mut data)?;
    ensure!(data.len() <= 1_048_576, "Choose a MIDI file up to 1 MiB");
    let file = Smf::parse(&data).map_err(|e| anyhow::anyhow!("Invalid MIDI: {e}"))?;
    ensure!(
        file.header.format != Format::Sequential,
        "Select type 0 or 1 MIDI"
    );
    let Timing::Metrical(ppq) = file.header.timing else {
        bail!("Choose beat-based MIDI")
    };
    let ticks = ppq.as_int() as u64;
    ensure!(ticks > 0, "Invalid MIDI resolution");
    let mut grid = std::collections::BTreeMap::new();
    for track in file.tracks {
        let mut time = 0u64;
        for event in track {
            time += event.delta.as_int() as u64;
            if time >= ticks * 4 {
                break;
            }
            if let TrackEventKind::Midi {
                message: MidiMessage::NoteOn { key, vel },
                ..
            } = event.kind
            {
                if vel.as_int() == 0 {
                    continue;
                }
                let step = ((time * 4 + ticks / 2) / ticks).min(15) as u8;
                let value = grid.entry((step, key.as_int())).or_insert(0u8);
                *value = (*value).max(vel.as_int());
            }
        }
    }
    ensure!(!grid.is_empty(), "No note attacks in the first four beats");
    Ok(grid.into_iter().map(|((s, k), v)| (s, k, v)).collect())
}

pub fn write_midi(path: &Path, bpm: u32, notes: &[(u8, u8, u8)]) -> Result<()> {
    ensure!(
        path.extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("mid") || s.eq_ignore_ascii_case("midi")),
        "Use .mid or .midi"
    );
    ensure!(
        (30..=300).contains(&bpm) && !notes.is_empty() && edits::valid_notes(notes),
        "Add notes before exporting MIDI"
    );
    let mut file = Smf::new(Header::new(
        Format::SingleTrack,
        Timing::Metrical(480.into()),
    ));
    let mut track = vec![TrackEvent {
        delta: 0.into(),
        kind: TrackEventKind::Meta(MetaMessage::Tempo(((60_000_000 + bpm / 2) / bpm).into())),
    }];
    let mut last = 0;
    for step in 0..=16 {
        let now = step as u32 * 120;
        // Release the previous step first, including when a key retriggers.
        for on in [false, true] {
            for &(s, k, v) in notes {
                if s + u8::from(!on) != step {
                    continue;
                }
                let key = k.into();
                let message = if on {
                    MidiMessage::NoteOn { key, vel: v.into() }
                } else {
                    MidiMessage::NoteOff { key, vel: 0.into() }
                };
                track.push(TrackEvent {
                    delta: (now - last).into(),
                    kind: TrackEventKind::Midi {
                        channel: 0.into(),
                        message,
                    },
                });
                last = now;
            }
        }
    }
    track.push(TrackEvent {
        delta: (1920 - last).into(),
        kind: TrackEventKind::Meta(MetaMessage::EndOfTrack),
    });
    file.tracks.push(track);
    atomic_file(path, false, |out| {
        file.write_std(out)?;
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn chord_retrigger_and_last_step_round_trip() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("bar.mid");
        let notes = vec![(0, 60, 11), (0, 67, 99), (1, 60, 80), (15, 71, 127)];
        write_midi(&path, 127, &notes)?;
        assert!(write_midi(&path, 129, &notes).is_err());
        assert_eq!(read_midi(&path)?, notes);
        std::fs::write(&path, b"invalid")?;
        assert!(read_midi(&path).is_err());
        Ok(())
    }
}
