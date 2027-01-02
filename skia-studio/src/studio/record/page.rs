// SPDX-License-Identifier: GPL-3.0-or-later
//! The controls for recording on the Takes page, and on the one behind it.
use super::*;
use crate::bridge::Tool;

impl Studio {
    pub fn open_recording(&mut self) -> Result<()> {
        self.action(Action::Tab(Tab::Tools(1)))?;
        self.tape.page = true;
        self.status = "How takes are recorded   •   F2 returns to Takes".into();
        Ok(())
    }
    pub fn punch_marked(&mut self) -> Result<()> {
        ensure!(!self.capturing(), commands::TAKING);
        let want = self.arrange.range.or(self.arrange.cycle);
        let (a, b) = want.context("Mark some time, or a loop, first: drag along the seconds under the bar numbers")?;
        (self.panel.punch_in, self.panel.punch_out) = (Some(a), Some(b));
        self.status = format!(
            "Records from {:.2} to {:.2} s only",
            a as f64 / RATE as f64,
            b as f64 / RATE as f64
        );
        Ok(())
    }
    pub fn punch_clear(&mut self) -> Result<()> {
        ensure!(!self.capturing(), commands::TAKING);
        (self.panel.punch_in, self.panel.punch_out) = (None, None);
        self.status = "No punch points. Recording begins at the playhead".into();
        Ok(())
    }
    pub(in crate::studio) fn punch_refusal(&self) -> Option<&'static str> {
        if self.capturing() {
            return Some(commands::TAKING);
        }
        let none = self.arrange.range.is_none() && self.arrange.cycle.is_none();
        none.then_some("Mark some time, or a loop, first: drag along the seconds under the bar numbers")
    }
    pub(in crate::studio) fn phrase_refusal(&self) -> Option<&'static str> {
        if self.live.running {
            return Some(commands::LIVE);
        }
        if self.capturing() {
            return Some(commands::TAKING);
        }
        let hit = |p: &Played| matches!(p.message, LiveMidi::On { velocity: 1.., .. });
        let none = !self.tape.played.iter().any(hit);
        none.then_some("No notes were played since the last recording")
    }
    pub(in crate::studio) fn recover_refusal(&self) -> Option<&'static str> {
        if self.live.running {
            return Some(commands::LIVE);
        }
        if self.capturing() {
            return Some(commands::TAKING);
        }
        self.tape
            .left
            .is_empty()
            .then_some("No takes were left behind")
    }
    pub(in crate::studio) fn record_track_tools(&self) -> Vec<Tool> {
        let g = "Track";
        let i = self.now.track;
        let t = self.now.session.tracks.get(i);
        let of = |k| t.is_some_and(|t| t.lane.records(k));
        let armed = self.live.armed(i);
        let mut all = vec![
            tool(g, "More settings", "Open", false),
            tool(g, "Armed", if armed { "On" } else { "Off" }, armed),
            tool(g, "Records", self.source_name(i), false),
        ];
        let kinds = t.is_some_and(|t| t.lane.record.takes != Default::default());
        all.push(tool(g, "Kind", self.kinds_name(i), kinds));
        if of(Holds::Notes) {
            let c = t.and_then(|t| t.lane.midi.input.channel);
            let text = c.map_or("All".into(), |c| (c + 1).to_string());
            all.push(tool(g, "Channel", text, c.is_some()));
        }
        let m = t.map_or(Monitor::Auto, |t| t.lane.record.monitor);
        all.push(tool(g, "Heard", m.name(), m != Monitor::Auto));
        all
    }
    pub(in crate::studio) fn track_record_tool(&mut self, k: usize, d: i32) -> Result<()> {
        let i = self.now.track;
        let t = self.now.session.tracks.get(i);
        let notes = t.is_some_and(|t| t.lane.records(Holds::Notes));
        match k {
            0 => self.open_recording(),
            1 => self.arm_chosen(),
            2 => self.source_step(i, d),
            3 => self.kinds_step(i, d),
            4 if notes => self.channel_step(i, d),
            _ => self.monitor_step(i, d),
        }
    }
    pub(in crate::studio) fn recording_tools(&self) -> Vec<Tool> {
        let set = self.recorder();
        let bars = |n: u8| match n {
            0 => "Off".into(),
            1 => "1 bar".into(),
            n => format!("{n} bars"),
        };
        let left: usize = self.tape.left.iter().map(|l| l.1.lanes.len()).sum();
        let punch = self.panel.punch_in.zip(self.panel.punch_out).is_some();
        let lanes = &self.arrange.lanes_of;
        let open = lanes.is_open(self.now.track);
        let alone = lanes.alone.is_some();
        let on = |on: bool| if on { "On" } else { "Off" };
        vec![
            tool("Takes", "Back to takes", "‹", false),
            tool("Takes", "File format", set.depth.name(), false),
            tool("Takes", "Offset samples", set.offset, set.offset != 0),
            tool("Takes", "Recover", arrange::count(left, "take"), left > 0),
            tool("Before", "Pre-roll", bars(set.pre_roll), set.pre_roll > 0),
            tool("Before", "Count-in", bars(set.count_in), set.count_in > 0),
            tool("Before", "Punch marked time", on(punch), punch),
            tool("Before", "Clear punch", "Reset", false),
            tool(
                "Notes",
                "Played notes",
                if set.replace { "Replace" } else { "Join" },
                set.replace,
            ),
            tool(
                "Notes",
                "Loop rounds",
                if set.merge { "Merged" } else { "As takes" },
                set.merge,
            ),
            tool(
                "Notes",
                "Quantize",
                GRIDS[set.grid as usize % GRIDS.len()].1,
                set.grid > 0,
            ),
            tool(
                "Notes",
                "Last phrase",
                self.key_text("record.phrase"),
                false,
            ),
            tool("Comp", "Take lanes", on(open), open),
            tool("Comp", "Crossfade", self.lanes_fade_text(), false),
            tool(
                "Comp",
                "Hear take",
                if alone { "Alone" } else { "Comp" },
                alone,
            ),
            tool("Comp", "Flatten", "Write out", false),
            tool("Split takes", "At playhead", "Cut", false),
            tool("Split takes", "At bars", "Cut", false),
            tool("Split takes", "At onsets", "Cut", false),
            tool("Split takes", "Join regions", "Join", false),
            self.master_row(),
            tool("Master", "Folder and format", "Open", false),
        ]
    }
    pub(in crate::studio) fn recording_tool(&mut self, k: usize, d: i32) -> Result<()> {
        let on = |a: &mut Self, set: &mut dyn FnMut(&mut Settings)| a.recorder_set(set);
        match k {
            0 => {
                self.tape.page = false;
                self.panel.focus = None;
            }
            1 => {
                let name = |x: &Depth| match x {
                    Depth::Float => "32-bit float",
                    Depth::Bits24 => "24-bit",
                };
                let all = [Depth::Float, Depth::Bits24];
                let next = choices::turn(&all, &self.recorder().depth, d, name)?;
                on(self, &mut |s| s.depth = next)
            }
            2 => on(self, &mut |s| {
                s.offset = (s.offset + d as i64).clamp(-Settings::FAR, Settings::FAR)
            }),
            3 => self.takes_recover()?,
            4 => on(self, &mut |s| {
                s.pre_roll = (s.pre_roll as i32 + d).clamp(0, 16) as u8
            }),
            5 => on(self, &mut |s| {
                s.count_in = (s.count_in as i32 + d).clamp(0, 8) as u8
            }),
            6 => self.punch_marked()?,
            7 => self.punch_clear()?,
            8 => on(self, &mut |s| s.replace ^= true),
            9 => on(self, &mut |s| s.merge ^= true),
            10 => {
                let now = usize::from(self.recorder().grid);
                let next = choices::pick(now, d, GRIDS.len(), |i| GRIDS[i].1)?;
                on(self, &mut |s| s.grid = next as u8)
            }
            11 => self.capture_phrase()?,
            12 => self.lanes_toggle()?,
            13 => self.lanes_fade(d)?,
            14 => self.lanes_audition()?,
            15 => self.lanes_flatten()?,
            16 => self.lanes_split()?,
            17 => self.lanes_bars()?,
            18 => self.lanes_onsets()?,
            19 => self.lanes_join()?,
            20 => self.master_toggle()?,
            _ => self.open_bounce()?,
        }
        Ok(())
    }
}
