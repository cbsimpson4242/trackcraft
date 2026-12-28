// SPDX-License-Identifier: GPL-3.0-or-later
//! Gain automation curve drawn over the selected track's waveform.
use super::*;

/// Insert or replace the point at `frame`, keeping keys sorted and unique.
fn put(points: &mut Vec<(u64, f32)>, frame: u64, gain: f32) -> usize {
    match points.binary_search_by_key(&frame, |p| p.0) {
        Ok(k) => {
            points[k].1 = gain;
            k
        }
        Err(k) => {
            points.insert(k, (frame, gain));
            k
        }
    }
}

impl Studio {
    pub(super) fn automation(&mut self, ui: &mut Ui) {
        let Some(i) = self.lane() else {
            ui.label("Select a track to draw its gain automation.");
            return;
        };
        let mut points = self.session.tracks[i].lane.automation.clone();
        ui.horizontal(|ui| {
            ui.label(
                text(
                    format!("{:02}  {}", i + 1, self.session.tracks[i].lane.name),
                    HI,
                )
                .size(14.),
            );
            ui.label("Gain");
            ui.add_space(8.);
            ui.add(
                DragValue::new(&mut self.tools.gain)
                    .range(0.0..=2.0)
                    .speed(0.01)
                    .fixed_decimals(2)
                    .prefix("×"),
            )
            .on_hover_text("Gain for the point added at the playhead");
            if button(
                ui,
                "+ Point at playhead",
                "Replaces a point at the same frame",
            ) {
                put(&mut points, self.cursor.min(MAX_FRAMES), self.tools.gain);
            }
            if ui
                .add_enabled(!points.is_empty(), Button::new("Clear curve"))
                .clicked()
            {
                points.clear();
            }
            ui.label(text(
                "Click to add, drag to shape, right-click to remove",
                DIM,
            ));
        });
        ui.add_space(4.);
        let area = ui.available_size();
        ui.horizontal_top(|ui| {
            let list = 206.;
            self.curve(
                ui,
                i,
                &mut points,
                vec2((area.x - list - 8.).max(200.), area.y),
            );
            ui.vertical(|ui| {
                ui.set_width(list);
                self.point_list(ui, &mut points);
            });
        });
        if points != self.session.tracks[i].lane.automation {
            if !self.ready() {
                self.tools.point = None;
                return;
            }
            self.before_gesture(ui);
            self.session.tracks[i].lane.automation = points;
        }
    }

    fn curve(&mut self, ui: &mut Ui, i: usize, points: &mut Vec<(u64, f32)>, size: Vec2) {
        let (rect, r) = ui.allocate_exact_size(size, Sense::click_and_drag());
        let plot = Rect::from_min_max(rect.min + vec2(34., 8.), rect.max - vec2(8., 20.));
        if plot.width() < 20. || plot.height() < 20. {
            return;
        }
        // Freeze the scale while dragging so points do not run from the pointer.
        let natural = self
            .session
            .end()
            .max(RATE as u64 * 4)
            .max(points.last().map_or(0, |p| p.0));
        let frozen = if self.tools.point.is_some() && self.tools.span > 0 {
            self.tools.span
        } else {
            self.tools.span = natural;
            natural
        };
        let span = frozen as f64;
        let x = |f: u64| plot.left() + (f as f64 / span) as f32 * plot.width();
        let y = |g: f32| plot.bottom() - g / 2. * plot.height();
        let frame = |p: Pos2| {
            let f = ((p.x - plot.left()) / plot.width()).clamp(0., 1.) as f64 * span;
            self.grid(f).min(MAX_FRAMES)
        };
        let gain = |p: Pos2| {
            let g = ((plot.bottom() - p.y) / plot.height()).clamp(0., 1.) * 2.;
            // Settle on unity when close to it.
            if (g - 1.).abs() < 0.02 {
                1.
            } else {
                g
            }
        };
        let near = |p: Pos2, points: &[(u64, f32)]| {
            points
                .iter()
                .enumerate()
                .map(|(k, q)| (k, pos2(x(q.0), y(q.1)).distance(p)))
                .filter(|(_, d)| *d < 10.)
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(k, _)| k)
        };
        let pointer = r.interact_pointer_pos();
        let mut held = self.tools.point.filter(|&k| k < points.len());
        if r.drag_started_by(PointerButton::Primary) {
            if let Some(o) = ui.input(|input| input.pointer.press_origin()) {
                held = Some(near(o, points).unwrap_or_else(|| put(points, frame(o), gain(o))));
            }
        }
        if r.dragged_by(PointerButton::Primary) {
            if let (Some(k), Some(p)) = (held, pointer) {
                let low = if k > 0 { points[k - 1].0 + 1 } else { 0 };
                let high = points.get(k + 1).map_or(MAX_FRAMES, |next| next.0 - 1);
                points[k] = (frame(p).clamp(low, high), gain(p));
            }
        } else if r.clicked() {
            if let Some(p) = pointer.filter(|p| near(*p, points).is_none()) {
                put(points, frame(p), gain(p));
            }
        } else if r.secondary_clicked() {
            if let Some(k) = pointer.and_then(|p| near(p, points)) {
                points.remove(k);
            }
        }
        if !r.dragged() {
            held = None;
        }

        let p = ui.painter_at(rect);
        p.rect_filled(rect, 1, Color32::from_rgb(16, 16, 18));
        // Bar lines share the arrangement tempo.
        let gap = span * 44. / plot.width().max(1.) as f64;
        let map = self.session.sections();
        for (frame, bar, beat) in tempo::ruler(&map, 0, span as u64 + 1, gap) {
            if beat > 0 {
                continue;
            }
            let at = x(frame);
            p.vline(at, plot.y_range(), Stroke::new(1., RULE));
            p.text(
                pos2(at + 3., plot.bottom() + 4.),
                Align2::LEFT_TOP,
                format!("{bar}"),
                FontId::proportional(11.),
                DIM,
            );
        }
        let t = &self.session.tracks[i];
        for c in &t.lane.clips {
            let (a, b) = (x(c.start).max(plot.left()), x(c.end()).min(plot.right()));
            p.rect_filled(
                Rect::from_min_max(pos2(a, plot.top()), pos2(b.max(a), plot.bottom())),
                0,
                Color32::from_rgb(25, 25, 28),
            );
            let per_px = span / plot.width() as f64;
            let mut px = a;
            while px < b {
                let source = ((px - x(c.start)).max(0.) as f64 * per_px) as usize;
                let first = (source + c.offset as usize) / PEAK;
                let last = (first + (per_px * 2.) as usize / PEAK + 1).min(t.media.peaks.len());
                let held = c.reel.is_some();
                if first < last || held {
                    let from = source as u64 + c.offset;
                    let peak = if held {
                        c.crest(&t.media, (from, from + (per_px * 2.) as u64))
                    } else {
                        let step = ((last - first) / 16).max(1);
                        let part = t.media.peaks[first..last].iter().step_by(step);
                        part.copied().fold(0f32, f32::max)
                    };
                    let half = peak.min(1.) * plot.height() * 0.42;
                    p.vline(
                        px,
                        plot.center().y - half..=plot.center().y + half,
                        Stroke::new(1., Color32::from_gray(60)),
                    );
                }
                px += 2.;
            }
        }
        for (g, label) in [(0., "0"), (0.5, ""), (1., "1.0"), (1.5, ""), (2., "2.0")] {
            p.hline(
                plot.x_range(),
                y(g),
                Stroke::new(1., Color32::from_gray(if g == 1. { 76 } else { 40 })),
            );
            p.text(
                pos2(plot.left() - 6., y(g)),
                Align2::RIGHT_CENTER,
                label,
                FontId::proportional(11.),
                TEXT,
            );
        }
        // Gain holds before the first point and after the last one.
        let first = points.first().map_or(1., |q| q.1);
        let last = points.last().map_or(1., |q| q.1);
        let mut path = vec![pos2(plot.left(), y(first))];
        path.extend(points.iter().map(|q| pos2(x(q.0), y(q.1))));
        path.push(pos2(plot.right(), y(last)));
        p.line(
            path,
            Stroke::new(2., if points.is_empty() { DIM } else { RED }),
        );
        let hover = r.hover_pos();
        let hot = held.or_else(|| hover.and_then(|h| near(h, points)));
        for (k, q) in points.iter().enumerate() {
            let c = pos2(x(q.0), y(q.1));
            if hot == Some(k) {
                p.circle(c, 6., HI, Stroke::new(2., RED));
            } else {
                p.circle(c, 4.5, BG, Stroke::new(2., RED));
            }
        }
        let head = x(self.cursor);
        if head <= plot.right() {
            p.vline(head, plot.y_range(), Stroke::new(1., HI));
        }
        if let Some(h) = hover.filter(|h| plot.contains(*h)) {
            let (f, g) = hot.map_or((frame(h), gain(h)), |k| points[k]);
            let left = h.x > plot.right() - 160.;
            let note =
                p.layout_no_wrap(format!("{}   ×{g:.2}", time(f)), FontId::monospace(12.), HI);
            let at = pos2(
                if left {
                    h.x - note.size().x - 12.
                } else {
                    h.x + 12.
                },
                (h.y - 22.).max(plot.top() + 2.),
            );
            p.rect_filled(Rect::from_min_size(at, note.size()).expand(4.), 2, CELL);
            p.galley(at, note, HI);
        }
        let _ = r.on_hover_cursor(CursorIcon::Crosshair);
        self.tools.point = held;
    }

    fn point_list(&mut self, ui: &mut Ui, points: &mut Vec<(u64, f32)>) {
        ui.label(text(
            match points.len() {
                0 => "No points: gain stays at ×1.00".to_string(),
                1 => "1 point".into(),
                n => format!("{n} points"),
            },
            TEXT,
        ));
        let mut remove = None;
        ScrollArea::vertical()
            .id_salt("points")
            .auto_shrink([false, false])
            .show_rows(ui, 24., points.len(), |ui, rows| {
                for k in rows {
                    ui.horizontal(|ui| {
                        ui.label(text(time(points[k].0), TEXT).monospace());
                        ui.add(
                            DragValue::new(&mut points[k].1)
                                .range(0.0..=2.0)
                                .speed(0.01)
                                .fixed_decimals(2)
                                .update_while_editing(false)
                                .prefix("×"),
                        );
                        if icon_button(
                            ui,
                            Icon::Close,
                            vec2(22., 22.),
                            CELL,
                            TEXT,
                            "Remove this point",
                        )
                        .clicked()
                        {
                            remove = Some(k);
                        }
                    });
                }
            });
        if let Some(k) = remove {
            points.remove(k);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn points_stay_sorted_and_unique() {
        let mut points = vec![];
        for (f, g) in [(9, 1.), (3, 0.5), (9, 0.2), (0, 2.)] {
            put(&mut points, f, g);
        }
        assert_eq!(points, [(0, 2.), (3, 0.5), (9, 0.2)]);
    }
}
