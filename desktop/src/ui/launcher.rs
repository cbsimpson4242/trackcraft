// SPDX-License-Identifier: GPL-3.0-or-later
//! Clip launcher: one row per track, one column per scene.
use super::*;

/// Slots that can hold an independent clip snapshot.
const BANK: usize = 16;

enum Action {
    Launch(Option<usize>, Option<usize>),
    Pick(usize, usize),
    Pin(usize, usize),
    Clear(usize, usize),
    Follow(usize),
}

impl Studio {
    /// Track currently playing each slot, from launches already heard.
    fn active_slots(&self) -> Vec<Option<usize>> {
        let mut active = vec![None; self.session.tracks.len()];
        for l in &self.tools.heard {
            if let Some(a) = active.get_mut(l.track) {
                *a = l.slot;
            }
        }
        active
    }
    fn launch(&mut self, track: Option<usize>, slot: Option<usize>) {
        let Some(p) = &self.playback else {
            return;
        };
        if let Err(e) = p.launch(track, slot) {
            self.fail(e);
            return;
        }
        for (i, t) in self.session.tracks.iter().enumerate() {
            if track.is_none_or(|k| k == i) && slot.is_none_or(|j| t.lane.slot(j).is_some()) {
                self.tools.queued.retain(|q| q.0 != i);
                self.tools.queued.push((i, slot));
            }
        }
        let who = track.map_or("All tracks".into(), |t| format!("Track {}", t + 1));
        let what = slot.map_or("arrangement".into(), |s| format!("slot {}", s + 1));
        let when = match self.session.quantum {
            0 => "now",
            1 => "on the next beat",
            2 => "on the next half bar",
            _ => "on the next bar",
        };
        self.message(format!("{who} to {what} {when}"));
    }
    fn set_quantum(&mut self, quantum: u32) {
        if self.session.quantum != quantum && self.ready() {
            self.checkpoint();
            self.session.quantum = quantum;
        }
    }
    fn set_bank(&mut self, track: usize, slot: usize, clip: Option<usize>) {
        if !self.ready() {
            return;
        }
        let before = self.session.clone();
        match self.session.set_slot(track, slot, clip) {
            Ok(()) => {
                self.commit(before);
                self.message(if clip.is_some() {
                    format!("Clip pinned to slot {}", slot + 1)
                } else {
                    format!("Slot {} cleared", slot + 1)
                });
            }
            Err(e) => {
                self.session = before;
                self.fail(e);
            }
        }
    }

    pub(super) fn launcher(&mut self, ui: &mut Ui) {
        let live = self.playback.is_some() && self.recording.is_none() && !self.cycle;
        let active = self.active_slots();
        let mut act = None;
        ui.horizontal(|ui| {
            if self.cycle {
                if ui
                    .add(primary("Turn off Loop to launch"))
                    .on_hover_text("Launching needs linear playback")
                    .clicked()
                {
                    self.toggle_loop();
                }
            } else if !live
                && ui
                    .add(primary("Play to launch"))
                    .on_hover_text("Space")
                    .clicked()
            {
                self.play();
            }
            if live {
                let any = active.iter().any(Option::is_some);
                let label = "All to arrangement";
                let r = if any {
                    ui.add(primary(label))
                } else {
                    ui.add(Button::new(label))
                };
                if r.on_hover_text("Return every track to its arranged clips")
                    .clicked()
                {
                    act = Some(Action::Launch(None, None));
                }
            }
            ui.add_space(6.);
            ui.label("Launch at");
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing.x = 2.;
                for (q, name, hint) in [
                    (0, "Now", "Immediately"),
                    (1, "1 beat", "The next beat"),
                    (2, "1/2 bar", "The next half bar"),
                    (4, "1 bar", "The next bar"),
                ] {
                    if choice(ui, self.session.quantum == q, name, hint) {
                        self.set_quantum(q);
                    }
                }
            });
            ui.add_space(6.);
            ui.checkbox(&mut self.tools.capture, "Write to arrangement")
                .on_hover_text(
                    "On pause or stop, launches already heard replace the arranged clips \
                     • one undo step",
                );
        });
        if let Some(i) = self.lane() {
            let lane = &self.session.tracks[i].lane;
            let pinned = lane.slots.is_some();
            let filled = lane.slot(self.tools.slot).is_some();
            let chosen = self.selected.map(|(_, j)| j);
            ui.horizontal(|ui| {
                ui.label(text(format!("{:02}  {}", i + 1, lane.name), HI));
                ui.label("slot");
                let mut slot = self.tools.slot + 1;
                if ui
                    .add(DragValue::new(&mut slot).range(1..=BANK).speed(0.05))
                    .on_hover_text("Slot to edit, 1 to 16")
                    .changed()
                {
                    self.tools.slot = slot - 1;
                }
                if ui
                    .add_enabled(chosen.is_some(), Button::new("Pin selected clip"))
                    .on_hover_text(
                        "Store a copy of the selected clip that arrangement edits leave alone",
                    )
                    .on_disabled_hover_text("Select one of this track's clips in the arrangement")
                    .clicked()
                {
                    act = Some(Action::Pin(i, self.tools.slot));
                }
                if ui
                    .add_enabled(filled, Button::new("Clear slot"))
                    .on_disabled_hover_text("This slot is empty")
                    .clicked()
                {
                    act = Some(Action::Clear(i, self.tools.slot));
                }
                if ui
                    .add_enabled(pinned, Button::new("Follow arrangement"))
                    .on_hover_text("Drop pinned slots and mirror this track's clips in order")
                    .on_disabled_hover_text("Slots already mirror this track's clips")
                    .clicked()
                {
                    act = Some(Action::Follow(i));
                }
                ui.label(text(
                    if pinned {
                        "Pinned slots"
                    } else {
                        "Slots mirror the arrangement"
                    },
                    DIM,
                ));
            });
        }
        self.slot_grid(ui, live, &active, &mut act);
        match act {
            Some(Action::Launch(track, slot)) => self.launch(track, slot),
            Some(Action::Pick(i, s)) => {
                self.tools.slot = s.min(BANK - 1);
                if self.selected.is_none_or(|(k, _)| k != i) {
                    let lane = &self.session.tracks[i].lane;
                    let clip = lane.slots.is_none() && s < lane.clips.len();
                    self.focus_lane(i);
                    if clip {
                        self.selected = Some((i, s));
                    }
                }
            }
            Some(Action::Pin(i, s)) => {
                if let Some((k, j)) = self.selected {
                    if k == i {
                        self.set_bank(i, s, Some(j));
                    }
                }
            }
            Some(Action::Clear(i, s)) => self.set_bank(i, s, None),
            Some(Action::Follow(i)) if self.ready() => {
                self.checkpoint();
                self.session.tracks[i].lane.slots = None;
                self.message("Slots follow the arrangement");
            }
            Some(Action::Follow(_)) | None => {}
        }
    }

    fn slot_grid(
        &self,
        ui: &mut Ui,
        live: bool,
        active: &[Option<usize>],
        act: &mut Option<Action>,
    ) {
        const NAME: f32 = 172.;
        const HEAD: f32 = 26.;
        const CELL_W: f32 = 88.;
        const CELL_H: f32 = 32.;
        const GAP: f32 = 3.;
        let tracks = &self.session.tracks;
        let slots = tracks
            .iter()
            .map(|t| t.lane.slot_count())
            .max()
            .unwrap_or(0)
            .max(BANK);
        ScrollArea::both()
            .id_salt("launch")
            .auto_shrink([false, false])
            .show_viewport(ui, |ui, shown| {
                let (area, _) = ui.allocate_exact_size(
                    vec2(
                        NAME + slots as f32 * (CELL_W + GAP),
                        HEAD + tracks.len() as f32 * (CELL_H + GAP),
                    ),
                    Sense::hover(),
                );
                // Scene buttons and track names stay pinned while slots scroll.
                let view = Rect::from_min_size(area.min + shown.min.to_vec2(), shown.size());
                let clip = ui.clip_rect();
                let x = |s: usize| area.left() + NAME + s as f32 * (CELL_W + GAP);
                let y = |i: usize| area.top() + HEAD + i as f32 * (CELL_H + GAP);
                let grid = Rect::from_min_max(view.min + vec2(NAME, HEAD), view.max);
                ui.set_clip_rect(clip.intersect(grid));
                for (i, t) in tracks.iter().enumerate() {
                    let target = self.lane() == Some(i);
                    for s in 0..slots {
                        let rect = Rect::from_min_size(pos2(x(s), y(i)), vec2(CELL_W, CELL_H));
                        if !rect.intersects(grid) {
                            continue;
                        }
                        let id = ui.id().with(("slot", i, s));
                        let r = ui.interact(rect, id, Sense::click());
                        let c = t.lane.slot(s);
                        let playing = active.get(i) == Some(&Some(s));
                        let queued = self.tools.queued.contains(&(i, Some(s)));
                        cell(ui, rect, c.map(|c| (c, t)), playing, r.hovered());
                        if queued || (target && self.tools.slot == s) {
                            ui.painter().rect_stroke(
                                rect,
                                2,
                                Stroke::new(if queued { 2. } else { 1. }, HI),
                                StrokeKind::Inside,
                            );
                        }
                        if r.clicked() {
                            *act = Some(if live && c.is_some() {
                                Action::Launch(Some(i), Some(s))
                            } else {
                                Action::Pick(i, s)
                            });
                        }
                        let own = self.selected.is_some_and(|(k, _)| k == i) && s < BANK;
                        r.context_menu(|ui| {
                            if ui
                                .add_enabled(own, Button::new("Pin selected clip here"))
                                .on_disabled_hover_text("Select one of this track's clips first")
                                .clicked()
                            {
                                *act = Some(Action::Pin(i, s));
                                ui.close_menu();
                            }
                            if ui
                                .add_enabled(c.is_some() && s < BANK, Button::new("Clear slot"))
                                .clicked()
                            {
                                *act = Some(Action::Clear(i, s));
                                ui.close_menu();
                            }
                        });
                        r.on_hover_text(match (c.is_some(), live, playing, queued) {
                            (_, _, true, _) => "Playing",
                            (_, _, _, true) => "Queued",
                            (true, true, ..) => "Launch",
                            (true, false, ..) => "Select slot • press Play to launch",
                            _ => "Empty slot • click to select, then pin a clip",
                        });
                    }
                }
                ui.set_clip_rect(clip.intersect(Rect::from_min_max(
                    pos2(grid.left(), view.top()),
                    pos2(view.right(), grid.top()),
                )));
                for s in 0..slots {
                    let rect =
                        Rect::from_min_size(pos2(x(s), view.top()), vec2(CELL_W, HEAD - GAP));
                    if !rect.intersects(ui.clip_rect()) {
                        continue;
                    }
                    let any = live && tracks.iter().any(|t| t.lane.slot(s).is_some());
                    ui.add_enabled_ui(any, |ui| {
                        let r = ui.interact(rect, ui.id().with(("scene", s)), Sense::click());
                        let p = ui.painter();
                        p.rect_filled(
                            rect,
                            2,
                            if r.hovered() {
                                Color32::from_rgb(56, 56, 60)
                            } else {
                                CELL
                            },
                        );
                        draw_icon(p, Icon::Play, rect.left_center() + vec2(12., 0.), 4.5, HI);
                        p.text(
                            rect.left_center() + vec2(24., 0.),
                            Align2::LEFT_CENTER,
                            format!("Scene {}", s + 1),
                            FontId::proportional(12.),
                            TEXT,
                        );
                        if r.clicked() {
                            *act = Some(Action::Launch(None, Some(s)));
                        }
                        r.on_hover_text("Launch this slot on every track that has one");
                    });
                }
                ui.set_clip_rect(clip.intersect(Rect::from_min_max(
                    pos2(view.left(), grid.top()),
                    pos2(grid.left(), view.bottom()),
                )));
                for (i, t) in tracks.iter().enumerate() {
                    let rect =
                        Rect::from_min_size(pos2(view.left(), y(i)), vec2(NAME - GAP, CELL_H));
                    if !rect.intersects(ui.clip_rect()) {
                        continue;
                    }
                    let target = self.lane() == Some(i);
                    let on = active.get(i).copied().flatten();
                    let r = ui.interact(rect, ui.id().with(("name", i)), Sense::click());
                    let p = ui.painter().clone();
                    p.rect_filled(
                        rect,
                        2,
                        if target || r.hovered() {
                            Color32::from_rgb(36, 36, 40)
                        } else {
                            RAISED
                        },
                    );
                    if target {
                        p.vline(rect.left() + 1., rect.y_range(), Stroke::new(2., RED));
                    }
                    clipped(
                        ui,
                        &p,
                        rect.min + vec2(8., 2.),
                        NAME - 52.,
                        &format!("{:02}  {}", i + 1, t.lane.name),
                        12.5,
                        if target { HI } else { TEXT },
                    );
                    let state = match on {
                        Some(s) => format!("Playing slot {}", s + 1),
                        None if t.lane.slots.is_some() => "Arrangement • pinned".into(),
                        None => "Arrangement".into(),
                    };
                    clipped(
                        ui,
                        &p,
                        rect.min + vec2(8., 16.),
                        NAME - 52.,
                        &state,
                        11.,
                        if on.is_some() { RED } else { DIM },
                    );
                    if r.clicked() {
                        *act = Some(Action::Pick(i, self.tools.slot));
                    }
                    let back =
                        Rect::from_center_size(rect.right_center() - vec2(18., 0.), vec2(28., 22.));
                    let waiting = self.tools.queued.contains(&(i, None));
                    ui.add_enabled_ui(live && on.is_some(), |ui| {
                        if icon_at(
                            ui,
                            back,
                            ui.id().with(("return", i)),
                            Icon::Return,
                            if on.is_some() && !waiting { HI } else { CELL },
                            if on.is_some() && !waiting { BG } else { TEXT },
                            "Return this track to the arrangement",
                        )
                        .clicked()
                        {
                            *act = Some(Action::Launch(Some(i), None));
                        }
                    });
                }
                ui.set_clip_rect(clip);
            });
    }
}

fn cell(
    ui: &Ui,
    rect: Rect,
    content: Option<(&session::Clip, &Track)>,
    playing: bool,
    hovered: bool,
) {
    let p = ui.painter();
    let Some((c, t)) = content else {
        p.rect_filled(rect, 2, Color32::from_rgb(17, 17, 19));
        p.rect_stroke(
            rect,
            2,
            Stroke::new(1., if hovered { DIM } else { RULE }),
            StrokeKind::Inside,
        );
        return;
    };
    p.rect_filled(
        rect,
        2,
        if playing {
            RED
        } else if hovered {
            Color32::from_rgb(56, 56, 60)
        } else {
            CELL
        },
    );
    let ink = if playing { BG } else { TEXT };
    draw_icon(p, Icon::Play, rect.left_center() + vec2(12., 0.), 5., ink);
    // Thumbnail from a bounded number of peaks, however long the clip is.
    let wave = Rect::from_min_max(rect.min + vec2(24., 5.), rect.max - vec2(6., 5.));
    if c.reel.is_some() {
        let n = ((wave.width() / 2.) as u64).max(1);
        let ink = if playing { BG } else { RED.gamma_multiply(0.85) };
        for k in 0..n {
            let part = (c.offset + c.len * k / n, c.offset + c.len * (k + 1) / n);
            let half = (c.crest(&t.media, part) * 1.6).clamp(0.04, 1.) * wave.height() / 2.;
            p.vline(
                wave.left() + k as f32 * 2.,
                wave.center().y - half..=wave.center().y + half,
                Stroke::new(1., ink),
            );
        }
        return;
    }
    let first = c.offset as usize / PEAK;
    let last = ((c.offset + c.len) as usize / PEAK + 1).min(t.media.peaks.len());
    if first >= last {
        return;
    }
    let bars = (wave.width() / 2.) as usize;
    for k in 0..bars {
        let a = first + (last - first) * k / bars;
        let b = (first + (last - first) * (k + 1) / bars).clamp(a + 1, last.max(a + 1));
        let step = ((b - a) / 8).max(1);
        let peak = t.media.peaks[a..b]
            .iter()
            .step_by(step)
            .copied()
            .fold(0f32, f32::max);
        let half = (peak * 1.6).clamp(0.04, 1.) * wave.height() / 2.;
        p.vline(
            wave.left() + k as f32 * 2.,
            wave.center().y - half..=wave.center().y + half,
            Stroke::new(
                1.,
                if playing {
                    BG
                } else {
                    RED.gamma_multiply(0.85)
                },
            ),
        );
    }
}
