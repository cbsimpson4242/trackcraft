// SPDX-License-Identifier: GPL-3.0-or-later
//! Channel strips: insert, pan, fader, meter, mute and solo.
use super::*;

impl Studio {
    pub(super) fn mixer(&mut self, ui: &mut Ui) {
        ScrollArea::horizontal()
            .id_salt("mixer")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let height = ui.available_height();
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.;
                    for i in 0..self.session.tracks.len() {
                        self.strip(ui, i, height);
                    }
                    ui.add_space(6.);
                    self.output_strip(ui, height);
                });
            });
    }

    fn strip(&mut self, ui: &mut Ui, i: usize, height: f32) {
        let mut lane = self.session.tracks[i].lane.clone();
        let focused = self.lane() == Some(i);
        let level = self.levels.get(i).copied().unwrap_or(0.);
        let mut select = false;
        let mut name_changed = false;
        let mut name_done = false;
        ui.push_id(("strip", i), |ui| {
            let strip = Frame::new()
                .fill(if focused {
                    Color32::from_rgb(34, 34, 38)
                } else {
                    RAISED
                })
                .inner_margin(Margin::symmetric(8, 6))
                .show(ui, |ui| {
                    ui.vertical(|ui| {
                        ui.set_width(104.);
                        ui.spacing_mut().item_spacing = vec2(4., 4.);
                        ui.horizontal(|ui| {
                            let number = ui
                                .add(
                                    Label::new(
                                        text(
                                            format!("{:02}", i + 1),
                                            if lane.mute { DIM } else { accent(i) },
                                        )
                                        .size(12.),
                                    )
                                    .sense(Sense::click()),
                                )
                                .on_hover_text("Select this track");
                            select |= number.clicked();
                            let field = ui
                                .add(
                                    TextEdit::singleline(&mut lane.name)
                                        .desired_width(76.)
                                        .char_limit(80)
                                        .text_color(if focused { HI } else { TEXT })
                                        .frame(false),
                                )
                                .on_hover_text("Click to rename");
                            select |= field.gained_focus();
                            name_changed = field.changed();
                            name_done = field.lost_focus();
                        });
                        ComboBox::from_id_salt("insert")
                            .width(104.)
                            .selected_text(
                                RichText::new(if lane.fx == Fx::Dry {
                                    "No insert".into()
                                } else {
                                    format!("{:?}", lane.fx)
                                })
                                .size(12.)
                                .color(if lane.fx == Fx::Dry { DIM } else { HI }),
                            )
                            .show_ui(ui, |ui| {
                                for (fx, name) in [
                                    (Fx::Dry, "No insert"),
                                    (Fx::Filter, "Filter"),
                                    (Fx::Drive, "Drive"),
                                    (Fx::Delay, "Delay"),
                                ] {
                                    ui.selectable_value(&mut lane.fx, fx, name);
                                }
                            });
                        let pan = lane.pan;
                        bar(ui, vec2(104., 16.), &mut lane.pan, -1.0..=1.0, 0., 0.).on_hover_text(
                            if pan.abs() < 0.005 {
                                "Pan: centre".to_string()
                            } else {
                                format!(
                                    "Pan: {:.0}% {} • double-click to centre",
                                    pan.abs() * 100.,
                                    if pan < 0. { "left" } else { "right" }
                                )
                            },
                        );
                        let tall = (height - 12. - 24. - 24. - 16. - 16.).clamp(56., 340.);
                        ui.horizontal_top(|ui| {
                            fader(ui, vec2(38., tall), &mut lane.volume, 2., level)
                                .on_hover_text("Shift for fine • double-click for 0 dB");
                            ui.vertical(|ui| {
                                ui.spacing_mut().button_padding.x = 4.;
                                gain_value(ui, &mut lane.volume, 2.);
                                ui.horizontal(|ui| {
                                    toggle(ui, &mut lane.mute, "M", RED, "Mute");
                                    toggle(ui, &mut lane.solo, "S", HI, "Solo");
                                });
                                if lane.fx == Fx::Filter {
                                    ui.add(
                                        DragValue::new(&mut lane.cutoff)
                                            .speed(15.)
                                            .max_decimals(0)
                                            .range(30.0..=20000.0)
                                            .update_while_editing(false)
                                            .suffix(" Hz"),
                                    )
                                    .on_hover_text("Insert filter cutoff");
                                }
                            });
                        });
                    });
                });
            let r = strip.response.rect;
            if focused {
                ui.painter()
                    .hline(r.x_range(), r.top() + 1., Stroke::new(2., RED));
            }
        });
        if select {
            self.focus_lane(i);
        }
        let old = &self.session.tracks[i].lane;
        if *old != lane {
            let restart =
                self.playback.is_some() && (old.fx != lane.fx || old.cutoff != lane.cutoff);
            if restart && self.pause() {
                // A captured performance rewrote the lanes; drop this stale edit.
                self.message("Performance written • repeat the edit");
                return;
            }
            // A whole rename is one undo step.
            if name_changed && self.naming == Some(i) {
                self.revision += 1;
            } else {
                self.before_gesture(ui);
                self.naming = name_changed.then_some(i);
            }
            self.session.tracks[i].lane = lane;
            if restart {
                self.play();
            } else {
                self.sync();
            }
        }
        if name_done {
            self.naming = None;
        }
    }

    fn output_strip(&mut self, ui: &mut Ui, height: f32) {
        let mut master = self.session.master as f64;
        let mut bus = self.session.bus_gain as f64;
        let mut changed = (false, false);
        Frame::new()
            .fill(PANEL)
            .stroke(Stroke::new(1., RULE))
            .inner_margin(Margin::symmetric(8, 6))
            .show(ui, |ui| {
                ui.vertical(|ui| {
                    ui.set_width(128.);
                    ui.label(text("Output", HI));
                    let tall = (height - 12. - 20. - 24. - 20. - 22.).clamp(56., 340.);
                    ui.horizontal_top(|ui| {
                        ui.vertical(|ui| {
                            ui.label(text("Master", TEXT).size(12.));
                            changed.0 |=
                                fader(ui, vec2(38., tall), &mut master, 1.5, self.peak).changed();
                            changed.0 |= gain_value(ui, &mut master, 1.5).changed();
                        });
                        ui.vertical(|ui| {
                            ui.label(text("Group", TEXT).size(12.))
                                .on_hover_text("Level of tracks routed to the group • see Routing");
                            changed.1 |= fader(ui, vec2(38., tall), &mut bus, 2., 0.).changed();
                            changed.1 |= gain_value(ui, &mut bus, 2.).changed();
                        });
                    });
                });
            });
        if changed.0 {
            self.before_gesture(ui);
            self.session.master = master as f32;
            self.sync();
        }
        if changed.1 && self.ready() {
            self.before_gesture(ui);
            self.session.bus_gain = bus as f32;
        }
    }
}
