// SPDX-License-Identifier: GPL-3.0-or-later
//! The form in front of a sampler that is written for other programs. It asks
//! for the words that go into the file, and says beforehand whether something
//! stays behind.
use super::*;
use crate::audio::instruments::{Kind as Voices, Origin, Patch};
use crate::studio::midi::instrument;
use session::{
    bank::Bank,
    interchange::{multisample, Fate},
    preset::rack::Voice,
};

/// Fields of the form for a preset that such a file has room for, which are
/// the first ones.
const FIELDS: usize = 5;

/// Begin a description with what the file of a sound said about it.
pub(super) fn recall(about: &mut About, origin: &Origin) {
    about.category.clone_from(&origin.category);
    about.comment.clone_from(&origin.comment);
    about.tags.clone_from(&origin.tags);
    if !origin.maker.is_empty() {
        about.creator.clone_from(&origin.maker);
    }
}
/// The words that an instrument brought along, if it is saved as a preset.
pub(super) fn origin(content: &Content) -> Option<&Origin> {
    match content {
        Content::Rack(_, rack) => match &rack.voice {
            Some(Voice::Collected(patch, _)) => patch.origin.as_ref(),
            _ => None,
        },
        _ => None,
    }
}
/// A sampler on its way into a file.
pub(super) struct Parcel {
    patch: Patch,
    bank: Bank,
    dir: PathBuf,
}
impl Studio {
    /// Ask for the words of a file for other programs, and write it then.
    pub(in crate::studio) fn sampler_export(&mut self) -> Result<()> {
        self.sampler_export_in(instrument::sounds()?)
    }
    pub(in crate::studio) fn sampler_export_in(&mut self, dir: PathBuf) -> Result<()> {
        if let Some(why) = self.sampler_export_refusal() {
            anyhow::bail!(why);
        }
        let (seq, bank) = self.own_sequence()?;
        let patch = *seq.patch.context("Control changed")?;
        let misses = multisample::misses(&patch);
        let rough = misses.0.iter().filter(|l| l.0 != Fate::Kept).count();
        self.browser_start();
        let name = match patch.name.is_empty() {
            true => "Sampler".to_string(),
            false => patch.name.clone(),
        };
        let mut about = self.about_new(name, Kind::Instrument);
        if let Some(origin) = &patch.origin {
            recall(&mut about, origin);
        }
        let mut fields = self.about_fields(What::Preset(Kind::Instrument), &about);
        fields.truncate(FIELDS);
        let job = Job::Sampler(Box::new(Parcel { patch, bank, dir }));
        let mut form = Form::new("Sampler for other programs".into(), "Write", job, fields);
        form.note = match rough {
            0 => "The file holds all that this sampler does".into(),
            1 => "One thing does not fit into the file. It is named afterwards".into(),
            n => format!("{n} things do not fit into the file. A list follows"),
        };
        self.form_open(form);
        Ok(())
    }
    pub(in crate::studio) fn sampler_export_refusal(&self) -> Option<&'static str> {
        let Some(s) = self.inst() else {
            return Some("Open the page of a sampler first");
        };
        match s.patch.kind == Voices::Sampler {
            false => Some("Only a sampler can be written for other programs"),
            true if s.patch.zones.is_empty() => Some("Add a sample first"),
            true if self.midi.inst.loading() => Some("Wait for the last samples"),
            true => None,
        }
    }
    pub(super) fn sampler_export_done(&mut self, form: &Form) -> Result<()> {
        let Job::Sampler(parcel) = &form.job else {
            return Ok(());
        };
        let mut about = About::default();
        form.fill(&mut about, false);
        ensure!(!about.name.is_empty(), "Type a name first");
        let mut patch = parcel.patch.clone();
        patch.name = about.name;
        let origin = Origin {
            category: about.category,
            maker: about.creator,
            comment: about.comment,
            tags: about.tags,
        };
        let (dir, bank) = (parcel.dir.clone(), parcel.bank.clone());
        self.sampler_write_open(dir, patch, bank, origin)
    }
}
