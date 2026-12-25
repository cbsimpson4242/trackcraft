// SPDX-License-Identifier: GPL-3.0-or-later
//! One shared pass so ducking and effect history match the master render.
//!
//! The files at the top of the folder always add up to the master. With
//! flexible routing those are the tracks and buses that feed the master
//! directly. Tracks and buses inside a group follow in `Grouped`, as they
//! reach their output, so nothing at the top is counted twice.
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
    let count = graph
        .router
        .as_ref()
        .map_or(session.tracks.len(), routing::Router::len);
    for i in 0..count {
        let (prefix, name, n) = match session.tracks.get(i) {
            Some(t) => ("", &t.lane.name, i + 1),
            None => {
                let n = i - session.tracks.len();
                ("B", &session.routing.buses[n].name, n + 1)
            }
        };
        let name: String = name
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
        let mut dir = stage.path().to_owned();
        if graph.router.as_ref().is_some_and(|r| !r.direct(i)) {
            dir.push("Grouped");
            fs::create_dir_all(&dir)?;
        }
        let name = format!("{prefix}{n:02} {}.wav", name.trim());
        writers.push(WavWriter::create(dir.join(name), session::spec())?);
    }
    let mut mix = [[0.; 2]; BLOCK];
    loop {
        let count = graph.block(&mut mix)?;
        if count == 0 {
            break;
        }
        for (i, writer) in writers.iter_mut().enumerate() {
            if let Some(router) = &graph.router {
                for &x in &router.stem(i)[..count * 2] {
                    writer.write_sample(x * graph.master)?;
                }
                continue;
            }
            let source = &graph.sources[i];
            let stem = graph.mixer.stem(i).context("Missing channel output")?;
            for (n, pair) in stem.chunks_exact(2).take(count).enumerate() {
                let gain = source.post[n];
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
