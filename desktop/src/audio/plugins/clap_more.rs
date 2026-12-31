// SPDX-License-Identifier: GPL-3.0-or-later
//! What CLAP has besides sound, notes, parameters and editors: names of keys,
//! remote pages, marks on parameters, tracks, menus, voices, layouts of
//! channels, states for a purpose, and threads.
use super::{
    super::{
        offers::{
            Deed, Item, KeyName, Layout, Mark, Offers, Page, Port, Purpose, Tell, Voices, What,
            MOST,
        },
        pool::Pool,
    },
    *,
};

const ANY: u32 = u32::MAX;
/// Layouts that are asked for by their channels, where the plugin has no names
/// for them.
const MADE: [(u32, &str, [u32; 2]); 4] = [
    (0xffff_ff00, "Mono", [1, 1]),
    (0xffff_ff01, "Stereo", [2, 2]),
    (0xffff_ff02, "Mono in, stereo out", [1, 2]),
    (0xffff_ff03, "Stereo in, mono out", [2, 1]),
];

type Yes = unsafe extern "C" fn(*const Raw) -> Bool;
#[repr(C)]
struct NoteNames {
    count: unsafe extern "C" fn(*const Raw) -> u32,
    get: unsafe extern "C" fn(*const Raw, u32, *mut RawKey) -> Bool,
}
#[repr(C)]
struct RawKey {
    name: [c_char; 256],
    port: i16,
    key: i16,
    channel: i16,
}
#[repr(C)]
struct Remotes {
    count: unsafe extern "C" fn(*const Raw) -> u32,
    get: unsafe extern "C" fn(*const Raw, u32, *mut RawPage) -> Bool,
}
#[repr(C)]
struct RawPage {
    section: [c_char; 256],
    id: u32,
    name: [c_char; 256],
    params: [u32; 8],
    preset: Bool,
}
#[repr(C)]
struct Color {
    alpha: u8,
    rgb: [u8; 3],
}
#[repr(C)]
struct Indication {
    mapping:
        unsafe extern "C" fn(*const Raw, u32, Bool, *const Color, *const c_char, *const c_char),
    automation: unsafe extern "C" fn(*const Raw, u32, u32, *const Color),
}
#[repr(C)]
struct TrackChanged {
    changed: unsafe extern "C" fn(*const Raw),
}
#[repr(C)]
struct RawTrack {
    flags: u64,
    name: [c_char; 256],
    color: Color,
    channels: i32,
    kind: *const c_char,
}
#[repr(C)]
struct VoiceInfo {
    get: unsafe extern "C" fn(*const Raw, *mut RawVoices) -> Bool,
}
#[repr(C)]
struct RawVoices {
    now: u32,
    most: u32,
    flags: u64,
}
#[repr(C)]
struct Exec {
    exec: unsafe extern "C" fn(*const Raw, u32),
}
#[repr(C)]
struct Configs {
    count: unsafe extern "C" fn(*const Raw) -> u32,
    get: unsafe extern "C" fn(*const Raw, u32, *mut RawConfig) -> Bool,
    select: unsafe extern "C" fn(*const Raw, u32) -> Bool,
}
#[repr(C)]
struct RawConfig {
    id: u32,
    name: [c_char; 256],
    inputs: u32,
    outputs: u32,
    has_input: Bool,
    input: u32,
    input_kind: *const c_char,
    has_output: Bool,
    output: u32,
    output_kind: *const c_char,
}
#[repr(C)]
struct ConfigInfo {
    current: unsafe extern "C" fn(*const Raw) -> u32,
    get: unsafe extern "C" fn(*const Raw, u32, u32, Bool, *mut PortInfo) -> Bool,
}
#[repr(C)]
struct Activation {
    while_running: Yes,
    set: unsafe extern "C" fn(*const Raw, Bool, u32, Bool, u32) -> Bool,
}
#[repr(C)]
struct Configurable {
    can: unsafe extern "C" fn(*const Raw, *const Wish, u32) -> Bool,
    apply: unsafe extern "C" fn(*const Raw, *const Wish, u32) -> Bool,
}
/// A port as it is wanted.
#[repr(C)]
struct Wish {
    input: Bool,
    index: u32,
    channels: u32,
    kind: *const c_char,
    details: *const c_void,
}
#[repr(C)]
struct StateFor {
    save: unsafe extern "C" fn(*const Raw, *const OutputStream, u32) -> Bool,
    load: unsafe extern "C" fn(*const Raw, *const InputStream, u32) -> Bool,
}
#[repr(C)]
struct Target {
    kind: u32,
    id: u32,
}
impl Target {
    fn of(param: Option<u32>) -> Self {
        Self {
            kind: param.is_some().into(),
            id: param.unwrap_or(0),
        }
    }
    unsafe fn read(this: *const Self) -> Option<u32> {
        this.as_ref().filter(|t| t.kind == 1).map(|t| t.id)
    }
}
#[repr(C)]
struct Menus {
    populate: unsafe extern "C" fn(*const Raw, *const Target, *const Builder) -> Bool,
    perform: unsafe extern "C" fn(*const Raw, *const Target, u32) -> Bool,
}
#[repr(C)]
struct Builder {
    list: *mut Filling,
    add: unsafe extern "C" fn(*const Builder, u32, *const c_void) -> Bool,
    supports: unsafe extern "C" fn(*const Builder, u32) -> Bool,
}
#[derive(Default)]
struct Filling {
    items: Vec<Item>,
    depth: u8,
}
/// Entries, checked entries, titles and the beginning of a menu all start so.
#[repr(C)]
struct RawItem {
    text: *const c_char,
    on: Bool,
}
#[repr(C)]
struct RawEntry {
    text: *const c_char,
    on: Bool,
    action: u32,
}
#[repr(C)]
struct RawCheck {
    text: *const c_char,
    on: Bool,
    checked: Bool,
    action: u32,
}

unsafe fn label(name: &mut [c_char; 256]) -> String {
    name[255] = 0;
    text(name.as_ptr())
}
unsafe extern "C" fn add_item(to: *const Builder, kind: u32, data: *const c_void) -> Bool {
    let fill = &mut *(*to).list;
    if fill.items.len() >= MOST || data.is_null() && !matches!(kind, 2 | 4) {
        return 0;
    }
    let mut item = Item {
        text: String::new(),
        on: true,
        checked: false,
        depth: fill.depth,
        what: What::Line,
    };
    if !data.is_null() && !matches!(kind, 2 | 4) {
        let raw = &*data.cast::<RawItem>();
        (item.text, item.on) = (text(raw.text), raw.on != 0);
    }
    match kind {
        0 => item.what = What::Entry((*data.cast::<RawEntry>()).action),
        1 => {
            let raw = &*data.cast::<RawCheck>();
            (item.what, item.checked) = (What::Entry(raw.action), raw.checked != 0);
        }
        2 => {}
        3 => {
            item.what = What::Menu;
            fill.depth += 1;
        }
        4 => {
            let inside = fill.depth > 0;
            fill.depth = fill.depth.saturating_sub(1);
            return inside.into();
        }
        5 => item.what = What::Title,
        _ => return 0,
    }
    fill.items.push(item);
    1
}
unsafe extern "C" fn supports(_: *const Builder, kind: u32) -> Bool {
    (kind <= 5).into()
}

// ---- What the plugin calls ---------------------------------------------------

#[repr(C)]
struct HostRemotes {
    changed: Notify,
    suggest: unsafe extern "C" fn(*const ClapHost, u32),
}
#[repr(C)]
struct HostTrack {
    get: unsafe extern "C" fn(*const ClapHost, *mut RawTrack) -> Bool,
}
#[repr(C)]
struct HostPool {
    request: unsafe extern "C" fn(*const ClapHost, u32) -> Bool,
}
#[repr(C)]
struct HostMenu {
    populate: unsafe extern "C" fn(*const ClapHost, *const Target, *const Builder) -> Bool,
    perform: unsafe extern "C" fn(*const ClapHost, *const Target, u32) -> Bool,
    can_popup: unsafe extern "C" fn(*const ClapHost) -> Bool,
    popup: unsafe extern "C" fn(*const ClapHost, *const Target, i32, i32, i32) -> Bool,
}
unsafe extern "C" fn offers_changed(host: *const ClapHost) {
    of(host).tell(News::Offers);
}
unsafe extern "C" fn suggest(host: *const ClapHost, page: u32) {
    of(host).tell(News::Page(page));
}
unsafe extern "C" fn track(host: *const ClapHost, out: *mut RawTrack) -> Bool {
    use super::super::offers::Channel;
    let known = locked(&of(host).track).clone();
    let (Some(t), Some(out)) = (known, out.as_mut()) else {
        return 0;
    };
    let kind = match t.kind {
        Channel::Track => 0,
        Channel::Return => 1 << 3,
        Channel::Bus => 1 << 4,
        Channel::Master => 1 << 5,
    };
    out.flags = 1 | u64::from(t.color.is_some()) << 1 | 1 << 2 | kind;
    out.name = [0; 256];
    // Never cut in the middle of a letter.
    let mut end = t.name.len().min(255);
    while !t.name.is_char_boundary(end) {
        end -= 1;
    }
    for (to, from) in out.name.iter_mut().zip(&t.name.as_bytes()[..end]) {
        *to = *from as c_char;
    }
    out.color = Color {
        alpha: if t.color.is_some() { 255 } else { 0 },
        rgb: t.color.unwrap_or_default(),
    };
    (out.channels, out.kind) = (2, c"stereo".as_ptr());
    1
}
/// Only from within a block. A plugin that is refused does the work itself, as
/// it has to where the mix calls it: that may not wait for other threads.
unsafe extern "C" fn request_exec(host: *const ClapHost, tasks: u32) -> Bool {
    let room = of(host);
    if !AUDIO.get() || room::is_mixing() {
        return 0;
    }
    let Some(pool) = room.pool.get() else {
        return 0;
    };
    let fx = room.fx.load(SeqCst).cast::<Raw>().cast_const();
    let Some(exec) = extension::<Exec>(fx, c"clap.thread-pool") else {
        return 0;
    };
    pool.run(tasks, &|i| unsafe { ((*exec).exec)(fx, i) });
    1
}
unsafe extern "C" fn populate(_: *const ClapHost, on: *const Target, to: *const Builder) -> Bool {
    if to.is_null() || Target::read(on).is_none() {
        return 0;
    }
    for (i, deed) in Deed::ALL.iter().enumerate() {
        let Ok(name) = CString::new(deed.name()) else {
            return 0;
        };
        let entry = RawEntry {
            text: name.as_ptr(),
            on: 1,
            action: i as u32,
        };
        if ((*to).add)(to, 0, (&raw const entry).cast()) == 0 {
            return 0;
        }
    }
    1
}
unsafe extern "C" fn perform(host: *const ClapHost, on: *const Target, action: u32) -> Bool {
    let deed = Deed::ALL.get(action as usize);
    let (Some(deed), Some(param)) = (deed, Target::read(on)) else {
        return 0;
    };
    of(host).tell(News::Do(param, *deed));
    1
}
unsafe extern "C" fn can_popup(host: *const ClapHost) -> Bool {
    of(host).editing.load(SeqCst).into()
}
/// The program shows it in its own window, wherever the plugin's is.
unsafe extern "C" fn popup(
    host: *const ClapHost,
    on: *const Target,
    _: i32,
    _: i32,
    _: i32,
) -> Bool {
    if can_popup(host) == 0 {
        return 0;
    }
    of(host).tell(News::Menu(Target::read(on)));
    1
}
static NAMES: HostNotify = HostNotify(offers_changed);
static REMOTES: HostRemotes = HostRemotes {
    changed: offers_changed,
    suggest,
};
static TRACK: HostTrack = HostTrack { get: track };
static POOL: HostPool = HostPool {
    request: request_exec,
};
static MENU: HostMenu = HostMenu {
    populate,
    perform,
    can_popup,
    popup,
};
/// The configuration of ports may only change while the plugin is at rest.
static CONFIGS: HostNotify = HostNotify(super::restart);

pub(super) fn host_part(id: &[u8]) -> *const c_void {
    match id {
        b"clap.note-name" | b"clap.voice-info" => (&raw const NAMES).cast(),
        b"clap.remote-controls/2" | b"clap.remote-controls.draft/2" => (&raw const REMOTES).cast(),
        b"clap.track-info/1" | b"clap.track-info.draft/1" => (&raw const TRACK).cast(),
        b"clap.thread-pool" => (&raw const POOL).cast(),
        b"clap.context-menu/1" | b"clap.context-menu.draft/0" => (&raw const MENU).cast(),
        b"clap.audio-ports-config" => (&raw const CONFIGS).cast(),
        _ => null(),
    }
}
/// What it tells about itself, by how bad it is.
pub(super) unsafe extern "C" fn log(host: *const ClapHost, severity: i32, words: *const c_char) {
    // The text would have to be copied.
    if !room::is_mixing() {
        of(host).tell(News::Said(severity, text(words)));
    }
}
/// Nobody is to move the parameter any more, or it is gone.
pub(super) unsafe extern "C" fn clear(host: *const ClapHost, param: u32, flags: u32) {
    if flags & 0b11 != 0 {
        of(host).tell(News::Clear(param));
    }
}

// ---- What is asked of the plugin ---------------------------------------------

impl Clap {
    fn either<T>(&self, now: &CStr, before: &CStr) -> Option<*const T> {
        self.extension(now).or_else(|| self.extension(before))
    }
    fn configurable(&self) -> Option<*const Configurable> {
        let before = c"clap.configurable-audio-ports.draft1";
        self.either(c"clap.configurable-audio-ports/1", before)
    }
    /// Asks for the main ports to have these channels, where there are any.
    fn wish(&self, [input, output]: [u32; 2], really: bool) -> bool {
        let Some(ports) = self.configurable() else {
            return false;
        };
        let mut all = vec![];
        for (is_input, channels) in [(true, input), (false, output)] {
            if self.port_count(is_input) > 0 {
                all.push(Wish {
                    input: is_input.into(),
                    index: 0,
                    channels,
                    kind: if channels == 1 { c"mono" } else { c"stereo" }.as_ptr(),
                    details: null(),
                });
            }
        }
        if all.is_empty() {
            return false;
        }
        let (list, count) = (all.as_ptr(), all.len() as u32);
        unsafe {
            ((*ports).can)(self.fx, list, count) != 0
                && (!really || ((*ports).apply)(self.fx, list, count) != 0)
        }
    }
    /// Takes another layout of channels. The plugin must be at rest.
    pub(super) fn select(&self, id: u32) -> Result<()> {
        const NO: &str = "The plugin refused this choice of channels";
        if let Some(made) = MADE.iter().find(|m| m.0 == id) {
            ensure!(self.wish(made.2, true), NO);
        } else {
            let configs = self.extension::<Configs>(c"clap.audio-ports-config");
            let configs = configs.context(NO)?;
            ensure!(unsafe { ((*configs).select)(self.fx, id) } != 0, NO);
        }
        self.layout.set(Some(id));
        // Which ports are active is not known any more.
        self.shut.borrow_mut().clear();
        Ok(())
    }
    fn layouts(&self) -> (Vec<Layout>, Option<u32>) {
        let mut all = vec![];
        let mut now = self.layout.get();
        if let Some(configs) = self.extension::<Configs>(c"clap.audio-ports-config") {
            for i in 0..unsafe { ((*configs).count)(self.fx) }.min(256) {
                let mut raw: RawConfig = unsafe { std::mem::zeroed() };
                if unsafe { ((*configs).get)(self.fx, i, &mut raw) } != 0 {
                    all.push(Layout {
                        id: raw.id,
                        name: unsafe { label(&mut raw.name) },
                    });
                }
            }
            let info = self.either::<ConfigInfo>(
                c"clap.audio-ports-config-info/1",
                c"clap.audio-ports-config-info/draft-0",
            );
            if let Some(info) = info {
                let id = unsafe { ((*info).current)(self.fx) };
                now = Some(id).filter(|id| *id != ANY).or(now);
            }
        }
        if all.is_empty() {
            all.extend(self.can.borrow().iter().map(|i| Layout {
                id: MADE[*i].0,
                name: MADE[*i].1.into(),
            }));
        }
        (all, now)
    }
    /// Finds out what the main ports can be, which may only be asked while the
    /// plugin is deactivated.
    pub(super) fn try_ports(&self) {
        let can = (0..MADE.len()).filter(|i| self.wish(MADE[*i].2, false));
        *self.can.borrow_mut() = can.collect();
    }
    /// Ports that nothing is connected to are switched off, where the plugin
    /// allows that. The main ones always run. `resting` while it is deactivated.
    pub(super) fn activate_ports(&self, wanted: Wanted, resting: bool) {
        let ports = self.either::<Activation>(
            c"clap.audio-ports-activation/2",
            c"clap.audio-ports-activation/draft-2",
        );
        let Some(ports) = ports else { return };
        let mut shut = self.shut.borrow_mut();
        for input in [true, false] {
            let from = if input { self.mains.get() as u32 } else { 1 };
            for i in from..self.port_count(input).min(MAX_BUSES as u32) {
                let on = match input {
                    true => wanted.input(i as usize, self.mains.get()),
                    false => i <= u32::from(wanted.outs),
                };
                if on != shut.contains(&(input, i)) {
                    continue;
                }
                // Such a call belongs to audio while the plugin is active.
                AUDIO.set(!resting);
                let done = unsafe { ((*ports).set)(self.fx, input.into(), i, on.into(), 32) } != 0;
                AUDIO.set(false);
                match (done, on) {
                    (false, _) => {}
                    (_, true) => shut.retain(|x| *x != (input, i)),
                    (_, false) => shut.push((input, i)),
                }
            }
        }
    }
    /// Whether another set of active ports is wanted, and whether the plugin has
    /// to rest for it.
    pub(super) fn ports_differ(&self, wanted: Wanted) -> Option<bool> {
        let ports = self.either::<Activation>(
            c"clap.audio-ports-activation/2",
            c"clap.audio-ports-activation/draft-2",
        )?;
        let shut = self.shut.borrow();
        let mut differ = false;
        for input in [true, false] {
            let from = if input { self.mains.get() as u32 } else { 1 };
            for i in from..self.port_count(input).min(MAX_BUSES as u32) {
                let on = match input {
                    true => wanted.input(i as usize, self.mains.get()),
                    false => i <= u32::from(wanted.outs),
                };
                differ |= on == shut.contains(&(input, i));
            }
        }
        differ.then(|| unsafe { ((*ports).while_running)(self.fx) } == 0)
    }
    /// Threads for a plugin that wants to share out its work, made ahead.
    pub(super) fn hire(&self) {
        let Some(exec) = self.extension::<Exec>(c"clap.thread-pool") else {
            return;
        };
        self.room.fx.store(self.fx.cast_mut().cast(), SeqCst);
        // The threads end before the plugin does, as it takes the pool down.
        let (fx, exec) = (self.fx as usize, exec as usize);
        let task = move |i: u32| {
            let (fx, exec) = (fx as *const Raw, exec as *const Exec);
            AUDIO.set(true);
            unsafe { ((*exec).exec)(fx, i) };
            AUDIO.set(false);
        };
        let _ = self.room.pool.set(Pool::new(room::who(), task));
    }
    fn key_names(&self) -> Vec<KeyName> {
        let mut out = vec![];
        let Some(names) = self.extension::<NoteNames>(c"clap.note-name") else {
            return out;
        };
        let port = self.notes.map_or(0, |n| n.0 as i16);
        for i in 0..unsafe { ((*names).count)(self.fx) }.min(MOST as u32) {
            let mut raw: RawKey = unsafe { std::mem::zeroed() };
            if unsafe { ((*names).get)(self.fx, i, &mut raw) } == 0
                || !(raw.port == -1 || raw.port == port)
            {
                continue;
            }
            let part = |x: i16, most: u8| u8::try_from(x).ok().filter(|x| *x < most);
            if raw.key > 127 || raw.channel > 15 {
                continue;
            }
            out.push(KeyName {
                key: part(raw.key, 128),
                channel: part(raw.channel, 16),
                name: unsafe { label(&mut raw.name) },
            });
        }
        // A name for one key counts for more than one for all of them.
        out.sort_by_key(|k| (k.key.is_none(), k.channel.is_none()));
        out
    }
    fn remote_pages(&self) -> Vec<Page> {
        let mut out = vec![];
        let remotes =
            self.either::<Remotes>(c"clap.remote-controls/2", c"clap.remote-controls.draft/2");
        let Some(remotes) = remotes else { return out };
        for i in 0..unsafe { ((*remotes).count)(self.fx) }.min(MOST as u32) {
            let mut raw: RawPage = unsafe { std::mem::zeroed() };
            if unsafe { ((*remotes).get)(self.fx, i, &mut raw) } == 0 {
                continue;
            }
            out.push(Page {
                id: raw.id,
                section: unsafe { label(&mut raw.section) },
                name: unsafe { label(&mut raw.name) },
                params: raw.params.map(|p| Some(p).filter(|p| *p != ANY)),
                preset: raw.preset != 0,
            });
        }
        out
    }
    fn speaks(&self) -> Vec<String> {
        let mut out = vec![];
        let ports = self.extension::<NotePorts>(c"clap.note-ports");
        if let (Some(ports), Some((port, _))) = (ports, self.notes) {
            let mut info: NotePortInfo = unsafe { std::mem::zeroed() };
            unsafe { ((*ports).get)(self.fx, port.into(), 1, &mut info) };
            let names = ["Notes with expression", "MIDI", "MIDI with MPE", "MIDI 2"];
            for (i, name) in names.iter().enumerate() {
                if info.dialects & 1 << i != 0 {
                    let first = info.preferred == 1 << i;
                    out.insert(if first { 0 } else { out.len() }, name.to_string());
                }
            }
        }
        out
    }
    pub(super) fn offered(&self) -> Offers {
        let port = |input: bool, i: u32| -> Option<Port> {
            let (name, channels) = self.port(input, i)?;
            Some(Port {
                name,
                channels: channels as u8,
                main: i < if input { self.mains.get() as u32 } else { 1 },
                on: !self.shut.borrow().contains(&(input, i)),
            })
        };
        let ports = |input| {
            let count = self.port_count(input).min(MAX_BUSES as u32);
            (0..count).filter_map(|i| port(input, i)).collect()
        };
        let voices = self
            .extension::<VoiceInfo>(c"clap.voice-info")
            .and_then(|v| {
                let mut raw: RawVoices = unsafe { std::mem::zeroed() };
                let done = unsafe { ((*v).get)(self.fx, &mut raw) } != 0;
                done.then(|| Voices {
                    now: raw.now,
                    most: raw.most.max(raw.now),
                    overlap: raw.flags & 1 != 0,
                })
            });
        let (layouts, layout) = self.layouts();
        Offers {
            keys: self.key_names(),
            pages: self.remote_pages(),
            voices,
            inputs: ports(true),
            outputs: ports(false),
            layouts,
            layout,
            speaks: self.speaks(),
            takes: self.notes.is_some_and(|n| n.1 == MIDI_NOTES) || self.midi.get(),
            gives: self.sends_notes,
            marks: self.indication().is_some(),
            track: self.track().is_some(),
            menu: self.menus().is_some(),
            ..Offers::default()
        }
    }
    fn indication(&self) -> Option<*const Indication> {
        let before = c"clap.param-indication.draft/4";
        self.either(c"clap.param-indication/4", before)
    }
    fn track(&self) -> Option<*const TrackChanged> {
        self.either(c"clap.track-info/1", c"clap.track-info.draft/1")
    }
    fn menus(&self) -> Option<*const Menus> {
        self.either(c"clap.context-menu/1", c"clap.context-menu.draft/0")
    }
    fn mark(&self, all: &[Mark]) -> Result<()> {
        let show = self.indication().context("The plugin shows no marks")?;
        let mut before = self.marked.borrow_mut();
        // Whatever is not named any more is as if nothing had ever happened.
        let gone = before.iter().filter(|m| !all.iter().any(|x| x.id == m.id));
        let blank = gone.map(|m| Mark {
            curve: Default::default(),
            control: None,
            ..m.clone()
        });
        for m in blank.collect::<Vec<_>>().iter().chain(all) {
            if before.contains(m) {
                continue;
            }
            let color = Color {
                alpha: 255,
                rgb: m.color,
            };
            let name = CString::new(m.control.clone().unwrap_or_default())?;
            let (color, words) = match m.control {
                Some(_) => (&raw const color, name.as_ptr()),
                None => (null(), null()),
            };
            let shade = Color {
                alpha: 255,
                rgb: m.color,
            };
            let shade = match m.curve {
                super::super::offers::Curve::None => null(),
                _ => &raw const shade,
            };
            unsafe {
                let mapped = m.control.is_some().into();
                ((*show).mapping)(self.fx, m.id, mapped, color, words, words);
                ((*show).automation)(self.fx, m.id, m.curve as u32, shade);
            }
        }
        *before = all.to_vec();
        Ok(())
    }
    pub(super) fn told(&self, what: &Tell) -> Result<()> {
        match what {
            Tell::Track(t) => {
                *locked(&self.room.track) = Some(t.clone());
                if let Some(track) = self.track() {
                    unsafe { ((*track).changed)(self.fx) };
                }
                Ok(())
            }
            Tell::Marks(all) => self.mark(all),
            Tell::Layout(id) => self.rested(|| self.select(*id)),
            Tell::Pick(param, action) => {
                let menus = self.menus().context("The plugin has no menu")?;
                let target = Target::of(*param);
                let done = unsafe { ((*menus).perform)(self.fx, &target, *action) };
                ensure!(done != 0, "The plugin did not do that");
                Ok(())
            }
            Tell::Program(..) => bail!("The plugin has no programs"),
            // Not for the plugin.
            Tell::Desk(_) => Ok(()),
        }
    }
    pub(super) fn entries(&self, param: Option<u32>) -> Result<Vec<Item>> {
        let Some(menus) = self.menus() else {
            return Ok(vec![]);
        };
        let mut fill = Filling::default();
        let builder = Builder {
            list: &mut fill,
            add: add_item,
            supports,
        };
        unsafe { ((*menus).populate)(self.fx, &Target::of(param), &builder) };
        Ok(fill.items)
    }
    pub(super) fn save_for(&self, what: Purpose) -> Result<Vec<u8>> {
        let Some(state) = self.extension::<StateFor>(c"clap.state-context/2") else {
            return self.plain_state();
        };
        let mut data = vec![];
        let stream = OutputStream {
            data: &mut data,
            write,
        };
        let done = unsafe { ((*state).save)(self.fx, &stream, what as u32) };
        ensure!(done != 0, "The plugin cannot save its state");
        Ok(data)
    }
    pub(super) fn load_for(&self, what: Purpose, saved: &[u8]) -> Result<()> {
        let Some(state) = self.extension::<StateFor>(c"clap.state-context/2") else {
            return self.restore(saved);
        };
        // The stream does not outlive this call.
        let mut rest: &'static [u8] =
            unsafe { std::slice::from_raw_parts(saved.as_ptr(), saved.len()) };
        let stream = InputStream {
            rest: &mut rest,
            read,
        };
        let done = unsafe { ((*state).load)(self.fx, &stream, what as u32) };
        ensure!(done != 0, "The plugin rejected its saved state");
        Ok(())
    }
}
