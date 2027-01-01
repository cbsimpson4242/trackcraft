// SPDX-License-Identifier: GPL-3.0-or-later
//! Listening to clips before anybody changes the tempo.
//!
//! Where a clip is cut when it is stretched goes by its hits, and in Voice by
//! its pitch. Finding them takes about a fiftieth of the time that the clip
//! lasts, and what was found is kept (`onsets.rs`, `tracker.rs`). So it is
//! looked for once for all clips that follow the tempo, several at a time, and
//! a change of tempo after that only has to plan.
use super::{
    super::{onsets::analyze, *},
    tracker::listen,
    *,
};
use crate::session::elastic::Warp;
use std::sync::atomic::AtomicUsize;

/// What has to be known of one stretch of audio.
struct Ask {
    media: Arc<Media>,
    region: (u64, u64),
    hits: bool,
    voice: bool,
}
impl Session {
    /// Find all that a change of tempo will ask for. What is known is free.
    pub fn foresee(&self, progress: &Progress) -> Result<()> {
        let all = self.asked();
        if all.is_empty() {
            return Ok(());
        }
        let next = AtomicUsize::new(0);
        let work = || -> Result<()> {
            while let Some(a) = all.get(next.fetch_add(1, Relaxed)) {
                progress.step(0)?;
                // They count their own work, which is not that of the edit.
                let own = Progress::default();
                if a.voice {
                    listen(&a.media, a.region, &own)?;
                }
                if a.hits {
                    analyze(&a.media, a.region, &own)?;
                }
            }
            Ok(())
        };
        let hands = live::hands().min(all.len());
        std::thread::scope(|s| {
            let others: Vec<_> = (1..hands).map(|_| s.spawn(work)).collect();
            let own = work();
            let rest = others.into_iter().map(|h| {
                h.join()
                    .unwrap_or_else(|_| Err(anyhow::anyhow!("Analysis stopped")))
            });
            rest.fold(own, |done, r| done.and(r))
        })
    }
    fn asked(&self) -> Vec<Ask> {
        let mut seen = std::collections::HashSet::new();
        let mut out = vec![];
        for t in &self.tracks {
            for c in t.lane.all_clips() {
                let media = t.media_of(c);
                for e in c.pieces() {
                    if e.elastic.as_ref().and_then(Warp::beats).is_none() {
                        continue;
                    }
                    let Ok(w) = self.warp_of(e) else { continue };
                    let (hits, voice) = w.asks();
                    let region = w.region();
                    let key = (media.origin().to_owned(), media.places(region.0, region.1));
                    if (hits || voice) && region.1 <= media.frames && seen.insert((key, voice)) {
                        out.push(Ask {
                            media: media.clone(),
                            region,
                            hits,
                            voice,
                        });
                    }
                }
            }
        }
        out
    }
}
