// SPDX-License-Identifier: GPL-3.0-or-later
//! Writes what goes out, on a thread of its own, before anyone asks for it.
use super::{
    folder::{Called, Folder, USUAL},
    *,
};
use crate::audio::mastering::names::{Field, Scheme};
use session::{interchange::outgoing::Goods, stretch::Progress};

/// What the files are for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Then {
    /// The drag of this number.
    Drag(u32),
    Copy,
    Show,
}
struct Written {
    files: Vec<PathBuf>,
    /// Why some could not be written.
    failed: Vec<String>,
}
pub(super) struct Job {
    handle: JoinHandle<Result<Written>>,
    progress: Arc<Progress>,
    pub then: Then,
    /// Note plug-ins do something to the notes that no file has.
    apart: bool,
    doing: String,
    /// The last progress shown, so that newer messages are left alone.
    status: String,
}
impl Job {
    pub fn cancel(&self) {
        self.progress.cancel();
    }
    pub fn percent(&self) -> u64 {
        self.progress.percent()
    }
}
struct Work {
    freight: Freight,
    shape: Shape,
    scheme: Scheme,
    facts: Facts,
    dirs: Vec<PathBuf>,
    /// Bytes for the folder, and files that a tidy-up leaves.
    limit: Option<u64>,
    held: Vec<PathBuf>,
}
impl Work {
    fn run(self, progress: &Progress) -> Result<Written> {
        let (mut files, mut failed) = (vec![], vec![]);
        let mut goods = vec![];
        for item in &self.freight.items {
            let ready = match item {
                Item::File(path) => match path.is_file() {
                    true => {
                        files.push(path.clone());
                        continue;
                    }
                    false => Err(anyhow!("{what} is not there", what = saving::short(path))),
                },
                Item::Preset(name, content) => Goods::preset(name, content),
                Item::Piece(piece) => {
                    let s = self.freight.session.as_ref();
                    s.context("There is no project")
                        .and_then(|s| s.goods(piece, self.shape))
                }
            };
            match ready {
                Ok(g) => goods.push(g),
                Err(e) => failed.push(told!("{e:#}", e)),
            }
        }
        progress.begin(goods.iter().map(|g| g.frames() * 2).sum());
        if !goods.is_empty() {
            let folder = Folder::first(&self.dirs)?;
            for g in &goods {
                // A clip without a name is called after its track, once.
                let named = !g.name.is_empty() || self.scheme.has(Field::Track);
                let facts = Facts {
                    track: g.track.clone(),
                    marker: if named { &g.name } else { &g.track }.clone(),
                    number: match g.number {
                        0 => String::new(),
                        n => told!("{n:02}", n),
                    },
                    ..self.facts.clone()
                };
                let called = Called {
                    scheme: &self.scheme,
                    facts,
                };
                match folder.put(g, &called, progress) {
                    Ok(path) => files.push(path),
                    Err(e) if progress.cancelled() => return Err(e),
                    Err(e) => failed.push(told!("{e:#}", e)),
                }
            }
            if let Some(most) = self.limit {
                let held: Vec<_> = files.iter().chain(&self.held).cloned().collect();
                // The files are there, with or without room for the next ones.
                let _ = folder.tidy(most, &held);
            }
        }
        match (files.is_empty(), failed.first()) {
            (true, Some(why)) => bail!("{why}", why),
            (true, None) => bail!("There is nothing to hand over"),
            _ => Ok(Written { files, failed }),
        }
    }
}

impl Studio {
    pub(super) fn out_write(&mut self, mut freight: Freight, then: Then) -> Result<()> {
        match then {
            // A new drag is more urgent than whatever was wanted before.
            Then::Drag(_) => {
                self.out.job.take().inspect(Job::cancel);
            }
            _ => ensure!(self.out.job.is_none(), "Files are still being written"),
        }
        if freight.items.iter().any(|i| matches!(i, Item::Piece(_))) {
            let now = &self.now.session;
            freight.session.get_or_insert_with(|| now.clone());
        }
        let w = self.wishes();
        let names = match w.names.trim() {
            "" => USUAL,
            text => text,
        };
        let shape = self.shape_out();
        let apart = freight.session.as_ref().is_some_and(|s| {
            let pieces = freight.items.iter().filter_map(|i| match i {
                Item::Piece(p) => Some(p),
                _ => None,
            });
            pieces.into_iter().any(|p| s.leaves_plugins_out(p, shape))
        });
        let doing = match freight.items.len() {
            1 => told!("Writing {name}", name = freight.name),
            n => told!("Writing {count}", count = count(n, "file")),
        };
        let work = Work {
            shape,
            scheme: Scheme::read(names)?,
            facts: self.facts_out(),
            dirs: self.folders_out(),
            limit: (w.limit > 0).then_some(u64::from(w.limit) * 1_000_000),
            held: self.out.lent.concat(),
            freight,
        };
        let progress = Arc::new(Progress::default());
        let shared = progress.clone();
        let handle = std::thread::Builder::new()
            .name("files out".into())
            .spawn(move || work.run(&shared))?;
        if !matches!(then, Then::Drag(_)) {
            self.status = doing.clone().into();
        }
        self.out.job = Some(Job {
            handle,
            progress,
            then,
            apart,
            status: doing.clone(),
            doing,
        });
        Ok(())
    }
    pub(in crate::studio) fn out_cancel(&mut self) -> Result<()> {
        let job = self.out.job.take();
        let job = job.context("No files are being written")?;
        job.cancel();
        if let Then::Drag(_) = job.then {
            self.out.order(Order::Cancel);
        }
        self.status = say("Cancelled. No file was handed over").into();
        Ok(())
    }
    pub(in crate::studio) fn out_tick(&mut self) -> Result<()> {
        self.out_counted();
        if let Some(j) = &mut self.out.job {
            if !j.handle.is_finished() {
                if self.status == j.status {
                    j.status = told!("{doing} • {percent}%", doing = j.doing, percent = j.percent().min(100));
                    self.status = j.status.clone().into();
                }
                return Ok(());
            }
        }
        let Some(j) = self.out.job.take() else {
            return Ok(());
        };
        let gone = |_| Err(anyhow!("Writing the files stopped"));
        let done = j.handle.join().unwrap_or_else(gone);
        if self.out.page {
            self.out_count(false);
        }
        if let Then::Drag(n) = j.then {
            if n != self.out.number || !self.out.holds() {
                // Another one has begun, or it is over.
                return Ok(());
            }
        }
        let w = match done {
            Ok(w) => w,
            Err(e) => {
                if let Then::Drag(_) = j.then {
                    self.out.order(Order::Failed);
                }
                return Err(e.context("Nothing was handed over"));
            }
        };
        let (n, failed) = (w.files.len(), w.failed.len());
        match j.then {
            Then::Drag(_) => {
                self.out.lent[0].clone_from(&w.files);
                self.out.order(Order::Files(w.files));
                self.status = self.out.hint().into();
            }
            Then::Copy => {
                self.out.lent[1].clone_from(&w.files);
                self.out.order(Order::Copy(w.files));
                self.status = said!("{count} ready for the clipboard", count = count(n, "file"));
            }
            Then::Show => {
                let dir = w.files[0].parent().unwrap_or(Path::new("/"));
                self.folder_show(dir.to_owned())?;
            }
        }
        let missing = match w.failed.first() {
            Some(why) => {
                let all = count(n + failed, "file");
                Some(told!("   •   {failed} of {all} could not be written: {why}", failed, all, why))
            }
            None if j.apart => Some(say("   •   Without what note plug-ins do").into()),
            None => None,
        };
        if let Some(missing) = missing {
            match j.then {
                // It is said once the display system has the others.
                Then::Copy => self.out.missing = missing,
                _ => self.status += &missing,
            }
        }
        Ok(())
    }
}
