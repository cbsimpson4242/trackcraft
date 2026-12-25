// SPDX-License-Identifier: GPL-3.0-or-later
use crate::{
    session::Session,
    studio::{
        clip, envelope,
        roll::{self, Part},
    },
};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Devices,
    Mixer,
    Notes,
    Tools(usize),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Matrix(usize, usize),
    Scene(usize),
    Return(usize),
    Bank(i32),
    Curve,
    /// The automation page around the graph.
    Auto(envelope::Part),
    Tool(usize),
    Record,
    Resize,
    New,
    Browse,
    Focus(i32),
    Activate(i32),
    Play,
    Stop,
    Loop,
    Save,
    Export,
    Undo,
    Redo,
    Snap,
    ZoomIn,
    ZoomOut,
    Fit,
    Split,
    Duplicate,
    Delete,
    Tab(Tab),
    Select(usize),
    Mute(usize),
    Solo(usize),
    Volume(usize),
    Pan(usize),
    Master,
    ToggleFx(usize),
    Amount(usize),
    Feedback(usize),
    Mix(usize), // all 4 by device index on selected track
    Seek,
    Clip(usize, usize),
    Left(usize, usize),
    Right(usize, usize), // track, clip
    Roll(Part),          // piano roll
    Wave(clip::Part),    // audio clip editor
    FadeIn(usize, usize),
    FadeOut(usize, usize), // handles on a clip
    ScrollUp,
    ScrollDown,
    Previous,
    Next, // first track up/down, scroll time left/right
}
#[derive(Clone, Copy, Debug)]
pub struct Hit {
    pub action: Action,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}
pub struct Tool {
    pub group: &'static str,
    pub label: String,
    pub value: String,
    pub active: bool,
}
pub struct View<'a> {
    pub launch_slot: usize,
    pub launched: &'a [Option<usize>],
    pub auto: &'a envelope::Page,
    pub roll: &'a roll::Roll,
    pub wave: &'a clip::Wave,
    pub recording: bool,
    pub input_peak: f32,
    pub dock_height: f32,
    pub pages: &'a [&'a str],
    pub tools: &'a [Tool],
    pub focus: Option<usize>,
    pub session: &'a Session,
    pub title: &'a str,
    pub status: &'a str,
    pub selected: usize,
    pub clip: usize,
    pub tab: Tab,
    pub playing: bool,
    pub looping: bool,
    pub snap: bool,
    pub dirty: bool,
    pub can_undo: bool,
    pub can_redo: bool,
    pub cursor: u64,
    pub start: u64,
    pub span: u64,    // timeline frames, absolute playhead, viewport start & length
    pub first: usize, // top visible track
    pub peaks: &'a [f32],
    pub master_peak: f32, // linear, pre-smoothed
    pub hover: Option<Action>,
    pub active: Option<Action>,
}
