// SPDX-License-Identifier: GPL-3.0-or-later
//! The page with everything that can go out: rows to drag to other programs or to
//! copy as files, how files are made, the folder that they lie in, and what
//! exports and bounces have made lately.
use super::{
    folder::{Folder, USUAL},
    *,
};
use crate::bridge::Tool;

pub const INTRO: &str = "Files out   •   Drag a row to another program, or click it to copy";
const HERE: &str = "Selected here";
const HOW: &str = "How";
const PLACE: &str = "Folder";
const MADE_HERE: &str = "Made lately";
/// Megabytes for the folder.
const LIMITS: [u32; 7] = [250, 500, 1_000, 2_000, 5_000, 10_000, 0];
/// The second press has to come within this time.
const SURE: std::time::Duration = std::time::Duration::from_secs(8);

/// A row that can be dragged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    Clips,
    Take,
    Slice,
    Preset,
    Tracks,
    Loop,
    Library,
    Made(usize),
}
impl Row {
    pub const FIRST: [Self; 7] = [
        Self::Clips,
        Self::Take,
        Self::Slice,
        Self::Preset,
        Self::Tracks,
        Self::Loop,
        Self::Library,
    ];
    fn name(self) -> &'static str {
        match self {
            Self::Clips => "Clips",
            Self::Take => "Take",
            Self::Slice => "Slice",
            Self::Preset => "Preset",
            Self::Tracks => "Tracks",
            Self::Loop => "Loop range",
            Self::Library => "Browser item",
            Self::Made(_) => MADE_HERE,
        }
    }
}
/// Files and bytes in the folders, on their way from the disk, and how many
/// were taken away before.
pub(super) type Counting = JoinHandle<(Option<usize>, (usize, u64))>;

/// Bytes in a few letters.
fn size(bytes: u64) -> String {
    match bytes {
        0..1_000_000 => format!("{} kB", bytes.div_ceil(1_000)),
        1_000_000..1_000_000_000 => format!("{:.0} MB", bytes as f64 / 1e6),
        _ => format!("{:.1} GB", bytes as f64 / 1e9),
    }
}
fn limit(mb: u32) -> String {
    match mb {
        0 => "None".into(),
        mb => size(u64::from(mb) * 1_000_000),
    }
}

impl Studio {
    pub fn open_outgoing(&mut self) -> Result<()> {
        self.action(Action::Tab(Tab::Tools(0)))?;
        self.out.page = true;
        self.out_count(false);
        self.status = INTRO.into();
        Ok(())
    }
    /// The row that a control of the page is.
    pub(super) fn row_out(&self, tool: usize) -> Option<Row> {
        let rest = Row::FIRST.len() + 8;
        match tool {
            k if k < Row::FIRST.len() => Some(Row::FIRST[k]),
            k if k >= rest && k - rest < self.out.made.len() => Some(Row::Made(k - rest)),
            _ => None,
        }
    }
    pub(in crate::studio) fn row_freight(&self, row: Row) -> Result<Freight> {
        match row {
            Row::Clips => self.selected_out(),
            Row::Take => self.take_out(),
            Row::Slice => self.slice_out(),
            Row::Preset => self.preset_out(),
            Row::Tracks => self.tracks_out(&self.reached()),
            Row::Loop => self.span_out(),
            Row::Library => self.library_out(),
            Row::Made(k) => {
                let file = self.out.made.get(k);
                file.map(|f| Freight::file(f.clone()))
                    .context("No export or bounce was made since the program began")
            }
        }
    }
    /// Why there is nothing in a row.
    pub(in crate::studio) fn row_refusal(&self, row: Row) -> Option<&'static str> {
        self.row_freight(row).is_err().then_some(match row {
            Row::Clips => "Select a clip or a filled slot first",
            Row::Take => "Choose a clip with takes first",
            Row::Slice => "Open a sampler or a pad with a sample first",
            Row::Preset => "Choose a track with devices first",
            Row::Tracks => "Choose a track with clips first",
            Row::Loop => "Choose tracks and a loop first",
            Row::Library => "Choose a file in the browser first",
            Row::Made(_) => "Nothing was exported or bounced yet",
        })
    }
    /// What a row is about now.
    fn row_value(&self, row: Row) -> Option<String> {
        let name = self.row_freight(row).ok()?.name;
        if row != Row::Loop {
            return Some(name);
        }
        let (a, b) = self.loop_out();
        let from = self.now.session.position(a);
        Some(format!("{from} to {}", self.now.session.position(b)))
    }
    pub(in crate::studio) fn outgoing_tools(&self) -> Vec<Tool> {
        let w = self.wishes();
        let mut all = vec![];
        for row in Row::FIRST {
            let value = self.row_value(row).unwrap_or("None".into());
            all.push(tool(HERE, row.name(), value, false));
        }
        let sound = if w.printed { "Printed" } else { "As recorded" };
        let notes = if w.effects { "As played" } else { "As written" };
        let names = match w.names.trim() {
            "" => USUAL,
            text => text,
        };
        let there = match self.out.count {
            None => "Not counted".into(),
            Some((0, _)) => "Empty".into(),
            Some((n, bytes)) => format!("{}, {}", count(n, "file"), size(bytes)),
        };
        let writes = self
            .out
            .job
            .as_ref()
            .map(|j| format!("{}%", j.percent().min(100)));
        let sure = self.out.sure.is_some_and(|t| t.elapsed() < SURE);
        all.extend([
            tool(HOW, "Audio", sound, w.printed),
            tool(HOW, "Notes", notes, w.effects),
            tool(HOW, "Names", names, false),
            tool(
                HOW,
                "Cancel",
                writes.unwrap_or("Idle".into()),
                self.out.busy(),
            ),
            tool(PLACE, "Open folder", there, false),
            tool(PLACE, "Size limit", limit(w.limit), false),
            tool(PLACE, "Empty", if sure { "Sure?" } else { "Delete" }, sure),
            tool(PLACE, "Back to session", "‹", false),
        ]);
        let made = self.out.made.iter().map(|f| {
            let dir = f.parent().map_or(String::new(), saving::short);
            tool(MADE_HERE, &saving::short(f), dir, false)
        });
        all.extend(made);
        all
    }
    pub(in crate::studio) fn outgoing_tool(&mut self, k: usize, d: i32) -> Result<()> {
        if let Some(row) = self.row_out(k) {
            let what = self.row_freight(row);
            return match d < 0 {
                true => self.out_show(what),
                false => self.out_copy(what),
            };
        }
        match k - Row::FIRST.len() {
            0 => {
                choices::either(self.wishes().printed, ["As recorded", "Printed"])?;
                self.out_audio()
            }
            1 => {
                choices::either(self.wishes().effects, ["As written", "As played"])?;
                self.out_notes()
            }
            2 => self.out_names_ask(),
            3 => self.out_cancel()?,
            4 => self.out_folder()?,
            5 => self.out_limit(d)?,
            6 => self.out_empty()?,
            _ => self.action(Action::Tab(Tab::Tools(0)))?,
        }
        Ok(())
    }

    // --------------------------------------------------------- how

    fn wish_out(&mut self, change: impl FnOnce(&mut Wishes)) {
        change(&mut self.shelf.settings.outgoing);
        self.keep_settings();
    }
    pub(in crate::studio) fn out_audio(&mut self) {
        self.wish_out(|w| w.printed = !w.printed);
        self.status = match self.wishes().printed {
            true => "Audio goes out with fades, gain and stretch",
            false => "Audio goes out as it was recorded, as much of it as the clip shows",
        }
        .into();
    }
    pub(in crate::studio) fn out_notes(&mut self) {
        self.wish_out(|w| w.effects = !w.effects);
        self.status = match self.wishes().effects {
            true => "Notes go out as the note effects play them",
            false => "Notes go out as they are written",
        }
        .into();
    }
    pub(in crate::studio) fn out_limit(&mut self, d: i32) -> Result<()> {
        let now = LIMITS.iter().position(|l| *l == self.wishes().limit);
        let now = now.unwrap_or(3);
        let next = choices::pick(now, d.signum(), LIMITS.len(), |i| limit(LIMITS[i]))?;
        let most = LIMITS[next];
        self.wish_out(|w| w.limit = most);
        self.status = match most {
            0 => "Files that went out stay until the folder is emptied".into(),
            mb => format!("Beyond {} the oldest files are deleted", limit(mb)),
        };
        Ok(())
    }
    pub(in crate::studio) fn out_names_ask(&mut self) {
        let text = self.wishes().names.clone();
        let text = if text.is_empty() { USUAL.into() } else { text };
        self.enter(
            entry::What::OutNames,
            "Names of dragged-out files",
            text,
            "Fields: {project} {track} {marker} {number} {date} {take}. The marker is the name of the clip",
        );
    }
    pub(in crate::studio) fn out_names_set(&mut self, text: &str) -> Result<()> {
        let text = text.trim();
        if !text.is_empty() {
            crate::audio::mastering::names::Scheme::read(text)?;
        }
        let own = if text == USUAL { "" } else { text }.to_string();
        self.wish_out(|w| w.names = own);
        self.status = match text {
            "" => format!("Files are called {USUAL}"),
            text => format!("Files are called {text}"),
        };
        Ok(())
    }

    // ------------------------------------------------------- the folder

    pub(in crate::studio) fn out_no_folder(&self) -> bool {
        !self.folders_out().iter().any(|d| d.is_dir())
    }
    pub(in crate::studio) fn out_folder(&mut self) -> Result<()> {
        let there = self.folders_out().into_iter().find(|d| d.is_dir());
        self.folder_show(there.context("Nothing has gone out yet, so there is no folder")?)
    }
    /// Count what is in the folders, once they are emptied if that is wanted.
    pub(super) fn out_count(&mut self, empty: bool) {
        let dirs = self.folders_out();
        let work = move || {
            let all = dirs.into_iter().map(Folder::new);
            let mut gone = empty.then_some(0);
            let mut sum = (0, 0);
            for f in all {
                if let Some(n) = &mut gone {
                    *n += f.empty().unwrap_or(0);
                }
                let (n, bytes) = f.size();
                sum = (sum.0 + n, sum.1 + bytes);
            }
            (gone, sum)
        };
        let named = std::thread::Builder::new().name("counting files".into());
        self.out.counting = named.spawn(work).ok();
    }
    pub(super) fn out_counted(&mut self) {
        let done = self.out.counting.take_if(|j| j.is_finished());
        let Some(Ok((gone, sum))) = done.map(JoinHandle::join) else {
            return;
        };
        self.out.count = Some(sum);
        self.status = match (gone, sum.0) {
            (None, _) => return,
            (Some(n), 0) => format!("Deleted {}", count(n, "file")),
            (Some(n), left) => {
                let left = count(left, "file");
                format!("Deleted {}. {left} could not be deleted", count(n, "file"))
            }
        };
    }
    /// The first press asks, the second one does it.
    pub(in crate::studio) fn out_empty(&mut self) -> Result<()> {
        ensure!(
            !self.out.busy() && !self.out.holds(),
            "Files are on their way out"
        );
        if self.out.sure.take().is_none_or(|t| t.elapsed() > SURE) {
            self.out.sure = Some(Instant::now());
            self.status = "This deletes all files that were dragged out, also those that other programs still use. Again to do it".into();
            return Ok(());
        }
        self.out.lent = Default::default();
        self.out_count(true);
        self.status = "Emptying the folder".into();
        Ok(())
    }

    // ------------------------------------------------------ the pointer

    /// A press on a row waits for what comes of it: a drag, or a click.
    pub(in crate::studio) fn out_press(&mut self, a: Action, x: f32, y: f32) -> bool {
        let Action::Tool(tool) = a else { return false };
        if self.sheet() != Some(controls::Sheet::Outgoing) || self.row_out(tool).is_none() {
            return false;
        }
        self.focus_panel();
        self.panel.focus = Some(tool);
        self.out.press = Some(Press {
            tool,
            from: (x, y),
            begun: false,
        });
        true
    }
    pub(in crate::studio) fn out_motion(&mut self, x: f32, y: f32) -> bool {
        let Some(p) = &mut self.out.press else {
            return false;
        };
        let far = (x - p.from.0).abs().max((y - p.from.1).abs()) > 6.;
        if far && !p.begun {
            p.begun = true;
            let tool = p.tool;
            self.status = match self.row_out(tool).map(|row| self.row_freight(row)) {
                Some(Err(e)) => format!("{e:#}"),
                _ => "Drag it out of the window to another program".into(),
            };
        }
        true
    }
    pub(in crate::studio) fn out_release(&mut self) -> Result<()> {
        match self.out.press.take() {
            Some(p) if !p.begun => self.action(Action::Tool(p.tool)),
            _ => Ok(()),
        }
    }
}
