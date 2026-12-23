// SPDX-License-Identifier: GPL-3.0-or-later
//! Device chain, tempo-synced modulation and offline LADSPA printing.
use super::*;
use crate::session::Device;

const CHAIN: usize = 8;

enum Move {
    Swap(usize, usize),
    Remove(usize),
}

impl Studio {
    pub(super) fn devices(&mut self, ui: &mut Ui) {
        let Some(i) = self.lane() else {
            ui.label("Select a track to edit its devices.");
            return;
        };
        let mut lane = self.session.tracks[i].lane.clone();
        ui.horizontal(|ui| {
            ui.label(text(format!("{:02}  {}", i + 1, lane.name), HI).size(14.));
            ui.add_space(8.);
            ui.label("Add device");
            for fx in [Fx::Filter, Fx::Drive, Fx::Delay] {
                if ui
                    .add_enabled(lane.chain.len() < CHAIN, Button::new(format!("+ {fx:?}")))
                    .on_hover_text("Append to the end of the chain")
                    .on_disabled_hover_text("The chain holds up to eight devices")
                    .clicked()
                {
                    lane.chain.push(Device::new(fx));
                }
            }
            ui.label(text(
                format!(
                    "{} of {CHAIN} • signal flows left to right",
                    lane.chain.len()
                ),
                DIM,
            ));
        });
        ui.add_space(4.);
        rail(ui, "devices", |ui| {
            card(ui, "Quick insert", 238., |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.;
                    for (fx, name) in [
                        (Fx::Dry, "Off"),
                        (Fx::Filter, "Filter"),
                        (Fx::Drive, "Drive"),
                        (Fx::Delay, "Delay"),
                    ] {
                        if choice(ui, lane.fx == fx, name, "First device in the signal path") {
                            lane.fx = fx;
                        }
                    }
                });
                if lane.fx == Fx::Filter {
                    param(ui, "Cutoff", &mut lane.cutoff, 30.0..=20000.0, " Hz", true);
                }
            });
            let mut act = None;
            let count = lane.chain.len();
            for (k, device) in lane.chain.iter_mut().enumerate() {
                ui.push_id(("device", k), |ui| {
                    card(ui, "", 238., |ui| {
                        device_card(ui, device, k, count, &mut act);
                    });
                });
            }
            match act {
                Some(Move::Swap(a, b)) => lane.chain.swap(a, b),
                Some(Move::Remove(k)) => {
                    lane.chain.remove(k);
                }
                None => {}
            }
            card(ui, "Modulation", 238., |ui| {
                let mut tremolo = lane.depth * 100.;
                if param(ui, "Tremolo", &mut tremolo, 0.0..=100.0, " %", false) {
                    lane.depth = (tremolo / 100.).clamp(0., 1.);
                }
                let mut pan = lane.pan_depth * 100.;
                if param(ui, "Auto-pan", &mut pan, 0.0..=100.0, " %", false) {
                    lane.pan_depth = (pan / 100.).clamp(0., 1.);
                }
                param(ui, "Period", &mut lane.period, 0.125..=16.0, " beats", true);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.;
                    for (beats, name) in [
                        (0.25, "1/16"),
                        (0.5, "1/8"),
                        (1., "1/4"),
                        (2., "1/2"),
                        (4., "1 bar"),
                        (16., "4 bars"),
                    ] {
                        let on = (lane.period - beats).abs() < 0.001;
                        ui.spacing_mut().button_padding.x = 5.;
                        if choice(ui, on, name, "One full sine cycle, synced to tempo") {
                            lane.period = beats;
                        }
                    }
                });
            });
            if self.session.tracks[i].lane != lane {
                self.change_lane(ui, i, lane);
                return;
            }
            card(ui, "Print LADSPA effect", 270., |ui| {
                self.effect_print(ui, i)
            });
        });
    }

    fn effect_print(&mut self, ui: &mut Ui, i: usize) {
        let last = self
            .session
            .tracks
            .get(i)
            .and_then(|t| t.lane.effect_print.clone());
        Grid::new("ladspa").num_columns(2).show(ui, |ui| {
            ui.label("Library");
            ui.add(TextEdit::singleline(&mut self.tools.library).hint_text("amp"))
                .on_hover_text("Base name without extension");
            ui.end_row();
            ui.label("Label");
            ui.add(TextEdit::singleline(&mut self.tools.label).hint_text("amp_mono"));
            ui.end_row();
            ui.label("Controls");
            ui.add(TextEdit::singleline(&mut self.tools.controls).hint_text("1.5"))
                .on_hover_text("Control values separated by |");
            ui.end_row();
        });
        let library = self.tools.library.trim().to_owned();
        let label = self.tools.label.trim().to_owned();
        let controls = self.tools.controls.trim().to_owned();
        let valid = !library.is_empty()
            && !label.is_empty()
            && !library.contains(['/', '\\', '.'])
            && controls
                .split('|')
                .filter(|v| !v.trim().is_empty())
                .all(|v| v.trim().parse::<f32>().is_ok());
        ui.horizontal(|ui| {
            if ui
                .add_enabled(valid, Button::new("Print to track"))
                .on_hover_text(
                    "Renders once over the whole source • trusted local plugins only • undoable",
                )
                .clicked()
            {
                if !self.ready() {
                    return;
                }
                let mut s = self.session.clone();
                self.run_edit("Printing effect…", move || {
                    s.print_effect(i, &library, &label, &controls)?;
                    Ok(Completed::Edited(s, format!("Printed {library}/{label}")))
                });
            }
            if let Some((l, b, c)) = &last {
                if button(
                    ui,
                    "Load last",
                    "Fill the fields with the last printed settings",
                ) {
                    self.tools.library = l.clone();
                    self.tools.label = b.clone();
                    self.tools.controls = c.clone();
                }
            }
        });
        if !(valid || self.tools.library.is_empty() && self.tools.label.is_empty()) {
            ui.label(text(
                "Needs a base library name, a label and numeric controls",
                RED,
            ));
        }
        if let Some((l, b, c)) = last {
            ui.label(text(format!("Last printed: {l} / {b}  [{c}]"), TEXT));
        }
    }
}

fn device_card(ui: &mut Ui, d: &mut Device, k: usize, count: usize, act: &mut Option<Move>) {
    ui.horizontal(|ui| {
        let size = vec2(24., 22.);
        let (fill, color, hint) = if d.enabled {
            (RED, BG, "Active: click to bypass")
        } else {
            (CELL, DIM, "Bypassed: click to enable")
        };
        if icon_button(ui, Icon::Power, size, fill, color, hint).clicked() {
            d.enabled = !d.enabled;
        }
        ui.label(
            text(
                format!("{}  {:?}", k + 1, d.fx),
                if d.enabled { HI } else { DIM },
            )
            .size(13.),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 2.;
            if icon_button(ui, Icon::Close, size, CELL, TEXT, "Remove device").clicked() {
                *act = Some(Move::Remove(k));
            }
            ui.add_enabled_ui(k + 1 < count, |ui| {
                if icon_button(ui, Icon::Right, size, CELL, TEXT, "Move later").clicked() {
                    *act = Some(Move::Swap(k, k + 1));
                }
            });
            ui.add_enabled_ui(k > 0, |ui| {
                if icon_button(ui, Icon::Left, size, CELL, TEXT, "Move earlier").clicked() {
                    *act = Some(Move::Swap(k - 1, k));
                }
            });
        });
    });
    match d.fx {
        Fx::Filter => {
            param(ui, "Cutoff", &mut d.amount, 30.0..=20000.0, " Hz", true);
        }
        Fx::Drive => {
            param(ui, "Drive", &mut d.amount, 0.0..=24.0, " dB", false);
        }
        Fx::Delay => {
            param(ui, "Time", &mut d.amount, 0.0625..=2.0, " beats", false);
            param(ui, "Feedback", &mut d.feedback, 0.0..=85.0, " %", false);
            param(ui, "Mix", &mut d.mix, 0.0..=100.0, " %", false);
        }
        Fx::Dry => {}
    }
}
