// SPDX-License-Identifier: GPL-3.0-or-later
//! Which stems an export makes, and what their files are called.
use super::*;
use crate::audio::mastering::{
    names::{plan, Clash, Facts, Planned},
    Spec,
};
use crate::session::folders;

pub(super) struct Stem {
    /// A track, or a bus behind all of them.
    pub channel: usize,
    /// For what is no part of the sum at the top.
    pub folder: Option<&'static str>,
    pub file: String,
    /// The same without its ending.
    pub name: String,
    /// The track or bus by its own name.
    pub of: String,
}
/// The files as they would be, with a mark on those that share a name. Nothing
/// of it is on the disk.
#[allow(dead_code)] // Classic has no names to choose.
pub fn names(session: &Session, spec: &Spec, labels: &Labels) -> Result<Vec<Planned>> {
    Ok(listed(session, spec, labels)?
        .into_iter()
        .map(|s| s.1)
        .collect())
}
/// Those of a render, if no two of them would be the same file.
pub(super) fn all(session: &Session, spec: &Spec, labels: &Labels) -> Result<Vec<Stem>> {
    let list = listed(session, spec, labels)?;
    if let Some((_, p)) = list.iter().find(|s| s.1.clash == Some(Clash::Twice)) {
        bail!(
            "Two stems would be called {}. Put {{number}} or {{track}} into their names",
            p.file
        );
    }
    Ok(list.into_iter().map(|s| s.0).collect())
}
fn listed(session: &Session, spec: &Spec, labels: &Labels) -> Result<Vec<(Stem, Planned)>> {
    // Only how the channels hang together. The mix itself has the devices.
    let mut outline = session.awake().into_owned();
    outline.routing.buses.iter_mut().for_each(|b| {
        if b.id != 0 {
            b.effects = Default::default();
        }
    });
    let router = routing::Router::new(&outline, session.bpm)?;
    let tracks = &session.tracks;
    let count = router.as_ref().map_or(tracks.len(), routing::Router::len);
    // Those that are deactivated have nothing to print.
    let asleep = |i: usize| match i.checked_sub(tracks.len()) {
        None => tracks[i].lane.rest.track,
        Some(n) => session.routing.buses[n].off,
    };
    // Names sort in track order, however many there are.
    let digits = if tracks.len() > 99 { 3 } else { 2 };
    let ending = spec.format.extension();
    let mut all: Vec<Stem> = vec![];
    let mut facts: Vec<Facts> = vec![];
    for i in (0..count).filter(|i| !asleep(*i)) {
        let (prefix, of, n) = match tracks.get(i) {
            Some(t) => ("", &t.lane.name, i + 1),
            None => {
                let n = i - tracks.len();
                ("B", &session.routing.buses[n].name, n + 1)
            }
        };
        let good = |c: char| match c.is_alphanumeric() || " -_".contains(c) {
            true => c,
            false => '_',
        };
        let name: String = of.chars().take(48).map(good).collect();
        let number = format!("{prefix}{n:0digits$}");
        let name = format!("{number} {}", name.trim());
        let folder = router.as_ref().filter(|r| !r.direct(i)).map(|r| {
            // What plays to outputs of the device is no part of the master.
            match r.port(i) {
                Some(_) => "Direct outputs",
                None => "Grouped",
            }
        });
        facts.push(Facts {
            track: of.trim().into(),
            stem: tracks.get(i).map_or(String::new(), |t| {
                outermost(&session.folders, t.lane.folder)
            }),
            number,
            ..labels.facts.clone()
        });
        all.push(Stem {
            channel: i,
            folder,
            file: format!("{name}.{ending}"),
            name,
            of: of.trim().into(),
        });
    }
    let mut planned: Vec<Planned> = all
        .iter()
        .map(|s| Planned {
            file: s.file.clone(),
            clash: None,
        })
        .collect();
    let Some(scheme) = &labels.scheme else {
        return Ok(all.into_iter().zip(planned).collect());
    };
    // Names only have to differ within a folder, and all of them are new.
    let nowhere = Path::new("/dev/null/stems");
    for folder in [None, Some("Grouped"), Some("Direct outputs")] {
        let here = |k: &usize| all[*k].folder == folder;
        let here: Vec<usize> = (0..all.len()).filter(here).collect();
        let facts: Vec<Facts> = here.iter().map(|k| facts[*k].clone()).collect();
        for (k, p) in here
            .into_iter()
            .zip(plan(scheme, &facts, spec, ending, nowhere))
        {
            planned[k] = p;
        }
    }
    for (s, p) in all.iter_mut().zip(&planned) {
        s.file.clone_from(&p.file);
        let name = p.file.strip_suffix(ending).unwrap_or(&p.file);
        s.name = name.trim_end_matches('.').into();
    }
    Ok(all.into_iter().zip(planned).collect())
}
/// The name of the folder around everything that a folder lies in.
fn outermost(all: &[folders::Folder], mut id: u16) -> String {
    let mut name = String::new();
    for _ in 0..=all.len() {
        let Some(f) = all.iter().find(|f| f.id == id) else {
            break;
        };
        name.clone_from(&f.name);
        id = f.parent;
    }
    name
}
