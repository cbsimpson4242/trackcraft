// SPDX-License-Identifier: GPL-3.0-or-later
//! One shared pass so ducking and effect history match the master render.
use super::*;
use std::fs;

pub(super) fn write(session: &Session, path: &Path) -> Result<()> {
    let parent = path
        .parent()
        .filter(|x| !x.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    ensure!(!path.try_exists()?, "Choose a new stems folder");
    let mut graph = Graph::new(session, 0, false)?;
    let stage = tempfile::tempdir_in(parent)?;
    let mut writers = Vec::new();
    for (i, t) in session.tracks.iter().enumerate() {
        let name: String = t
            .lane
            .name
            .chars()
            .take(48)
            .map(|c| {
                if c.is_alphanumeric() || " -_".contains(c) {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let name = format!("{:02} {}.wav", i + 1, name.trim());
        writers.push(WavWriter::create(stage.path().join(name), session::spec())?);
    }
    let mut mix = [[0.; 2]; BLOCK];
    loop {
        let count = graph.block(&mut mix)?;
        if count == 0 {
            break;
        }
        for (i, writer) in writers.iter_mut().enumerate() {
            let source = &graph.sources[i];
            let stem = graph.mixer.stem(i).context("Missing channel output")?;
            for (n, pair) in stem.chunks_exact(2).take(count).enumerate() {
                let gain = if source.bus {
                    graph.bus_gain
                } else if source.duck {
                    graph.duck_gain[n]
                } else {
                    1.
                };
                for &x in pair {
                    writer.write_sample(x * gain * graph.master)?;
                }
            }
        }
    }
    for writer in writers {
        writer.finalize()?;
    }
    // Reserve a fresh name before publishing the complete directory on Linux.
    fs::create_dir(path)?;
    if let Err(e) = fs::rename(stage.path(), path) {
        let _ = fs::remove_dir(path);
        return Err(e.into());
    }
    let _ = stage.keep();
    Ok(())
}
