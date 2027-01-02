// SPDX-License-Identifier: GPL-3.0-or-later
//! What VST3 has beyond sound, notes and parameters: programs, menus, the place
//! where a plugin is, what a state is for, and audio in 64 bits.
use super::*;
use crate::audio::plugins::offers::{
    self, Deed, Item, KeyName, Offers, Port, Programs, Purpose, Tell, What,
};

const HANDLER3: Uid = uid(0x69F11617, 0xD26B400D, 0xA4B6B964, 0x7B6EBBAB);
const MENU: Uid = uid(0x2E93C863, 0x0C9C4588, 0x97DBECF5, 0xAD17817D);
const TARGET: Uid = uid(0x3CDF2E75, 0x85D34144, 0xBF86D36B, 0xD7C4894D);
const UNIT_HANDLER: Uid = uid(0x4B5147F8, 0x4654486B, 0x8DAB30BA, 0x163A3C56);
const UNIT_HANDLER2: Uid = uid(0xF89F8CDF, 0x699E4BA5, 0x96AAC9A4, 0x81452B01);
const SUPPORT: Uid = uid(0x4FB58B9E, 0x9EAA4E0F, 0xAB361C1C, 0xCCB56FEA);
const STREAM_ATTRIBUTES: Uid = uid(0xD6CE2FFC, 0xEFAF4B8C, 0x9E74F1BB, 0x12DA44B4);
const INFO_LISTENER: Uid = uid(0x0F194781, 0x8D984ADA, 0xBBA0C1EF, 0xC011D8D0);
const AUTOMATION: Uid = uid(0xB4E8287F, 0x1BB346AA, 0x83A46667, 0x68937BAB);
const PHYSICAL: Uid = uid(0xB03078FF, 0x94D24AC8, 0x90CCD303, 0xD4133324);
/// Parts of a plugin that are made use of, for one that asks.
const USED: [Uid; 13] = [
    COMPONENT,
    PROCESSOR,
    CONTROLLER,
    CONNECTION,
    PLUG_VIEW,
    NOTE_EXPRESSION,
    MIDI_MAPPING,
    UNITS,
    SCALE,
    INFO_LISTENER,
    AUTOMATION,
    PHYSICAL,
    TARGET,
];

// ---- What the program offers -------------------------------------------------

#[repr(C)]
pub(super) struct SupportVtable {
    base: Unknown,
    supported: unsafe extern "C" fn(This, *const Uid) -> Code,
}
query!(query_support, SUPPORT);
static SUPPORT_TABLE: &SupportVtable = &SupportVtable {
    base: Unknown {
        query: query_support,
        add: fixed,
        release: fixed,
    },
    supported,
};
unsafe extern "C" fn supported(_: This, id: *const Uid) -> Code {
    if !id.is_null() && USED.contains(&*id) {
        OK
    } else {
        FALSE
    }
}
/// Another interface of the program itself.
pub(super) fn app_part(id: &Uid) -> Option<This> {
    (*id == SUPPORT).then(|| (&raw const SUPPORT_TABLE).cast_mut().cast())
}

#[repr(C)]
pub(super) struct ThirdVtable {
    base: Unknown,
    menu: unsafe extern "C" fn(This, This, *const u32) -> This,
}
#[repr(C)]
pub(super) struct UnitVtable {
    base: Unknown,
    selected: unsafe extern "C" fn(This, i32) -> Code,
    programs: unsafe extern "C" fn(This, i32, i32) -> Code,
}
#[repr(C)]
pub(super) struct Unit2Vtable {
    base: Unknown,
    buses: unsafe extern "C" fn(This) -> Code,
}
query!(query_third, HANDLER3);
query!(query_unit, UNIT_HANDLER);
query!(query_unit2, UNIT_HANDLER2);
pub(super) static THIRD: ThirdVtable = ThirdVtable {
    base: Unknown {
        query: query_third,
        add: fixed,
        release: fixed,
    },
    menu: create_menu,
};
pub(super) static UNIT: UnitVtable = UnitVtable {
    base: Unknown {
        query: query_unit,
        add: fixed,
        release: fixed,
    },
    selected: unit_selected,
    programs: programs_changed,
};
pub(super) static UNIT2: Unit2Vtable = Unit2Vtable {
    base: Unknown {
        query: query_unit2,
        add: fixed,
        release: fixed,
    },
    buses: buses_changed,
};
/// Another interface of the same office.
pub(super) unsafe fn office_part(office: *const Office, id: &Uid) -> Option<This> {
    match *id {
        HANDLER2 => Some(desk!(office, second)),
        HANDLER3 => Some(desk!(office, third)),
        UNIT_HANDLER => Some(desk!(office, unit)),
        UNIT_HANDLER2 => Some(desk!(office, unit2)),
        _ => None,
    }
}
/// The program has no pages for single parts, so there is nothing to follow.
unsafe extern "C" fn unit_selected(_: This, _: i32) -> Code {
    OK
}
unsafe extern "C" fn programs_changed(this: This, _: i32, _: i32) -> Code {
    office!(this, unit).room.tell(News::Offers);
    OK
}
unsafe extern "C" fn buses_changed(this: This) -> Code {
    office!(this, unit2).room.tell(News::Offers);
    OK
}

// ---- Menus -------------------------------------------------------------------

#[repr(C)]
#[derive(Clone, Copy)]
struct RawItem {
    name: [u16; 128],
    tag: i32,
    flags: i32,
}
#[repr(C)]
struct Target {
    base: Unknown,
    execute: unsafe extern "C" fn(This, i32) -> Code,
}
#[repr(C)]
struct MenuVtable {
    base: Unknown,
    count: unsafe extern "C" fn(This) -> i32,
    get: unsafe extern "C" fn(This, i32, *mut RawItem, *mut This) -> Code,
    add: unsafe extern "C" fn(This, *const RawItem, This) -> Code,
    remove: unsafe extern "C" fn(This, *const RawItem, This) -> Code,
    popup: unsafe extern "C" fn(This, i32, i32) -> Code,
}
struct Line {
    raw: RawItem,
    target: Option<Com<Target>>,
    /// Put there by the program, which shows it on its own.
    ours: bool,
}
/// The plugin's part of a menu that it last put up.
#[derive(Default)]
pub(super) struct Popped {
    param: Option<u32>,
    lines: Vec<Line>,
}
#[repr(C)]
struct ContextMenu {
    vtable: &'static MenuVtable,
    references: AtomicU32,
    office: *const Office,
    param: Option<u32>,
    lines: Vec<Line>,
}
query!(query_menu, MENU);
static MENU_TABLE: MenuVtable = MenuVtable {
    base: Unknown {
        query: query_menu,
        add: menu_add_reference,
        release: menu_release,
    },
    count: menu_count,
    get: menu_get,
    add: menu_add,
    remove: menu_remove,
    popup: menu_popup,
};
unsafe extern "C" fn create_menu(this: This, _view: This, param: *const u32) -> This {
    let office: *const Office = office!(this, third);
    let param = (!param.is_null()).then(|| *param);
    let mut lines = vec![];
    // Plugins may copy these into a menu of their own.
    for (tag, deed) in Deed::ALL.iter().enumerate().filter(|_| param.is_some()) {
        let mut name = [0; 128];
        put(&mut name, deed.name());
        lines.push(Line {
            raw: RawItem {
                name,
                tag: tag as i32,
                flags: 0,
            },
            target: Some(Doer::create(office, param)),
            ours: true,
        });
    }
    Box::into_raw(Box::new(ContextMenu {
        vtable: &MENU_TABLE,
        references: 1.into(),
        office,
        param,
        lines,
    }))
    .cast()
}
pub(super) fn put(to: &mut [u16], text: &str) {
    let last = to.len() - 1;
    for (x, c) in to[..last].iter_mut().zip(text.encode_utf16()) {
        *x = c;
    }
}
unsafe extern "C" fn menu_add_reference(this: This) -> u32 {
    (*this.cast::<ContextMenu>())
        .references
        .fetch_add(1, Relaxed)
        + 1
}
unsafe extern "C" fn menu_release(this: This) -> u32 {
    let left = (*this.cast::<ContextMenu>())
        .references
        .fetch_sub(1, Release)
        - 1;
    if left == 0 {
        fence(Acquire);
        drop(Box::from_raw(this.cast::<ContextMenu>()));
    }
    left
}
unsafe extern "C" fn menu_count(this: This) -> i32 {
    let lines = &(*this.cast::<ContextMenu>()).lines;
    lines.len() as i32
}
/// The target comes without a reference of its own.
unsafe extern "C" fn menu_get(this: This, i: i32, out: *mut RawItem, target: *mut This) -> Code {
    let lines = &(*this.cast::<ContextMenu>()).lines;
    let Some(line) = usize::try_from(i).ok().and_then(|i| lines.get(i)) else {
        return INVALID;
    };
    if !out.is_null() {
        *out = line.raw;
    }
    if !target.is_null() {
        *target = line.target.as_ref().map_or(null_mut(), |t| t.0);
    }
    OK
}
unsafe extern "C" fn menu_add(this: This, item: *const RawItem, target: This) -> Code {
    let lines = &mut (*this.cast::<ContextMenu>()).lines;
    if item.is_null() || lines.len() >= offers::MOST {
        return INVALID;
    }
    lines.push(Line {
        raw: *item,
        target: (!target.is_null()).then(|| Com::share(target)),
        ours: false,
    });
    OK
}
unsafe extern "C" fn menu_remove(this: This, item: *const RawItem, target: This) -> Code {
    if item.is_null() {
        return INVALID;
    }
    let lines = &mut (*this.cast::<ContextMenu>()).lines;
    let of = |l: &Line| l.target.as_ref().map_or(null_mut(), |t| t.0);
    let same = |l: &Line| l.raw.tag == (*item).tag && of(l) == target;
    match lines.iter().position(same) {
        Some(i) => {
            lines.remove(i);
            OK
        }
        None => FALSE,
    }
}
/// The program shows it in its own window, and does not make the plugin wait.
unsafe extern "C" fn menu_popup(this: This, _: i32, _: i32) -> Code {
    let menu = &mut *this.cast::<ContextMenu>();
    let office = &*menu.office;
    if !office.room.editing.load(SeqCst) {
        return FALSE;
    }
    let mut lines = std::mem::take(&mut menu.lines);
    lines.retain(|l| !l.ours);
    // The old ones may call the plugin as they go.
    let old = locked(&office.popped).replace(Popped {
        param: menu.param,
        lines,
    });
    drop(old);
    office.room.tell(News::Menu(menu.param));
    OK
}
/// Does what an entry of the program stands for.
#[repr(C)]
struct Doer {
    vtable: &'static Target,
    references: AtomicU32,
    office: *const Office,
    param: Option<u32>,
}
query!(query_doer, TARGET);
static DOER: Target = Target {
    base: Unknown {
        query: query_doer,
        add: doer_add,
        release: doer_release,
    },
    execute: doer_execute,
};
impl Doer {
    fn create(office: *const Office, param: Option<u32>) -> Com<Target> {
        let new = Box::into_raw(Box::new(Self {
            vtable: &DOER,
            references: 1.into(),
            office,
            param,
        }));
        Com(new.cast(), PhantomData)
    }
}
unsafe extern "C" fn doer_add(this: This) -> u32 {
    (*this.cast::<Doer>()).references.fetch_add(1, Relaxed) + 1
}
unsafe extern "C" fn doer_release(this: This) -> u32 {
    let left = (*this.cast::<Doer>()).references.fetch_sub(1, Release) - 1;
    if left == 0 {
        fence(Acquire);
        drop(Box::from_raw(this.cast::<Doer>()));
    }
    left
}
unsafe extern "C" fn doer_execute(this: This, tag: i32) -> Code {
    let doer = &*this.cast::<Doer>();
    let deed = usize::try_from(tag).ok().and_then(|i| Deed::ALL.get(i));
    let (Some(deed), Some(param)) = (deed, doer.param) else {
        return INVALID;
    };
    (*doer.office).room.tell(News::Do(param, *deed));
    OK
}

// ---- Streams that say what they are for --------------------------------------

#[repr(C)]
pub(super) struct AboutVtable {
    base: Unknown,
    file: unsafe extern "C" fn(This, *mut u16) -> Code,
    attributes: unsafe extern "C" fn(This) -> This,
}
pub(super) static ABOUT: AboutVtable = AboutVtable {
    base: Unknown {
        query: query_about,
        add: fixed,
        release: fixed,
    },
    file: about_file,
    attributes: about_attributes,
};
query!(query_about, STREAM_ATTRIBUTES);
/// The interface of a stream with this name, if there is one.
pub(super) fn stream_part(stream: *const Stream, id: &Uid) -> Option<This> {
    (*id == STREAM_ATTRIBUTES).then(|| unsafe { (&raw const (*stream).about).cast_mut().cast() })
}
unsafe extern "C" fn about_file(_: This, name: *mut u16) -> Code {
    if !name.is_null() {
        *name = 0;
    }
    FALSE
}
unsafe extern "C" fn about_attributes(this: This) -> This {
    (*this
        .byte_sub(std::mem::offset_of!(Stream, about))
        .cast::<Stream>())
    .attributes
}
impl Stream {
    /// One that a plugin can ask what its state is for. Presets do not say
    /// anything, as the format has no word for an ordinary one.
    pub(super) fn meant(data: &[u8], what: Purpose) -> Self {
        let new = Self::new(data);
        if what != Purpose::Preset {
            let text: Vec<u16> = "Project\0".encode_utf16().collect();
            unsafe { set_text(new.attributes, c"StateType".as_ptr(), text.as_ptr()) };
        }
        new
    }
}

// ---- Audio in 64 bits --------------------------------------------------------

/// The same buses in 64 bits, for a plugin that works with nothing else.
#[derive(Default)]
pub(super) struct Wide {
    data: Vec<Vec<f64>>,
    pointers: Vec<*mut f64>,
}
impl Wide {
    pub(super) fn new(buses: &[Bus]) -> Vec<Self> {
        let one = |b: &Bus| Self {
            data: vec![vec![0.; MAX_FRAMES]; b.data.len()],
            pointers: vec![null_mut(); b.data.len()],
        };
        buses.iter().map(one).collect()
    }
    fn pointers(&mut self) -> *mut *mut f64 {
        for (p, d) in self.pointers.iter_mut().zip(&mut self.data) {
            *p = d.as_mut_ptr();
        }
        self.pointers.as_mut_ptr()
    }
    /// Puts these buffers in the place of the others.
    pub(super) fn enter(all: &mut [Self], from: &[Bus], frames: usize, to: &mut [Buffers]) {
        for ((wide, bus), raw) in all.iter_mut().zip(from).zip(to) {
            for (w, b) in wide.data.iter_mut().zip(&bus.data) {
                for (x, y) in w[..frames].iter_mut().zip(b) {
                    *x = f64::from(*y);
                }
            }
            raw.data = wide.pointers().cast();
        }
    }
    pub(super) fn leave(all: &[Self], to: &mut [Bus], frames: usize) {
        for (wide, bus) in all.iter().zip(to) {
            for (w, b) in wide.data.iter().zip(&mut bus.data) {
                for (x, y) in b[..frames].iter_mut().zip(w) {
                    *x = *y as f32;
                }
            }
        }
    }
}
/// A bit for each channel that is nothing but zeros.
pub(super) fn quiet(bus: &Bus, frames: usize) -> u64 {
    let mut flags = 0;
    for (i, channel) in bus.data.iter().enumerate() {
        if channel[..frames].iter().all(|x| *x == 0.) {
            flags |= 1 << i;
        }
    }
    flags
}
/// Channels that the plugin calls silent are, whatever it left in them.
pub(super) fn hush(bus: &mut Bus, flags: u64, frames: usize) {
    for (i, channel) in bus.data.iter_mut().enumerate() {
        if flags >> i & 1 != 0 {
            channel[..frames].fill(0.);
        }
    }
}

// ---- What is asked of the plugin ---------------------------------------------

#[repr(C)]
struct InfoListener {
    base: Unknown,
    set: unsafe extern "C" fn(This, This) -> Code,
}
#[repr(C)]
struct AutomationState {
    base: Unknown,
    set: unsafe extern "C" fn(This, i32) -> Code,
}
#[repr(C)]
struct PhysicalMapping {
    base: Unknown,
    get: unsafe extern "C" fn(This, i32, i16, *mut PhysicalList) -> Code,
}
#[repr(C)]
struct PhysicalList {
    count: u32,
    map: *mut [u32; 2],
}
/// The kinds of note expression behind pressure and a move along the key, for a
/// plugin that names them.
pub(super) type Moves = [Option<u32>; 2];

struct List {
    id: i32,
    name: String,
    count: i32,
}
struct Unit {
    id: i32,
    name: String,
    list: i32,
}

impl Vst3 {
    fn part<V>(&self, id: &Uid) -> Option<Com<V>> {
        self.controller.as_ref()?.query(id)
    }
    pub(super) fn moves(&self) -> Moves {
        const NONE: u32 = u32::MAX;
        let Some(m) = self.part::<PhysicalMapping>(&PHYSICAL) else {
            return [None; 2];
        };
        // Pressure is number 2, and the place along a key number 1.
        let mut map = [[2, NONE], [1, NONE]];
        let mut list = PhysicalList {
            count: 2,
            map: map.as_mut_ptr(),
        };
        match unsafe { (m.v().get)(m.0, 0, 0, &mut list) } {
            OK => map.map(|m| Some(m[1]).filter(|id| *id != NONE)),
            _ => [None; 2],
        }
    }
    fn units(&self) -> Vec<Unit> {
        let Some(u) = self.part::<Units>(&UNITS) else {
            return vec![];
        };
        let count = unsafe { (u.v().count)(u.0) }.clamp(0, offers::MOST as i32);
        let all = (0..count).filter_map(|i| {
            let mut info: UnitInfo = unsafe { std::mem::zeroed() };
            let code = unsafe { (u.v().unit)(u.0, i, &mut info) };
            (code == OK).then(|| Unit {
                id: info.id,
                name: wide(&info.name),
                list: info.programs,
            })
        });
        all.collect()
    }
    fn lists(&self, u: &Com<Units>) -> Vec<List> {
        let count = unsafe { (u.v().lists)(u.0) }.clamp(0, 1024);
        let all = (0..count).filter_map(|i| {
            let mut info: ListInfo = unsafe { std::mem::zeroed() };
            let code = unsafe { (u.v().list)(u.0, i, &mut info) };
            (code == OK).then(|| List {
                id: info.id,
                name: wide(&info.name),
                count: info.count.clamp(0, offers::MOST as i32),
            })
        });
        all.collect()
    }
    /// Every list of programs, with the parameter that chooses from it.
    fn all_programs(&self) -> Vec<Programs> {
        let Some((u, e)) = self.part::<Units>(&UNITS).zip(self.controller.as_ref()) else {
            return vec![];
        };
        let units = self.units();
        let choosers: Vec<_> = self
            .infos()
            .filter(|i| i.flags & CHANGES_PROGRAM != 0 && i.steps > 0)
            .map(|i| (i.unit, i.id, i.steps))
            .collect();
        let mut out = vec![];
        for list in self.lists(&u) {
            let names = (0..list.count).map(|i| {
                let mut name = [0; 128];
                let code = unsafe { (u.v().program)(u.0, list.id, i, name.as_mut_ptr()) };
                match wide(&name) {
                    text if code == OK && !text.is_empty() => text,
                    _ => told!("Program {what}", what = i + 1),
                }
            });
            let names: Vec<_> = names.collect();
            // Several parts can choose from the same list, each on its own.
            let mut users: Vec<_> = units.iter().filter(|u| u.list == list.id).collect();
            let root = Unit {
                id: 0,
                name: String::new(),
                list: list.id,
            };
            if users.is_empty() {
                users.push(&root);
            }
            for unit in users {
                let chooser = choosers.iter().find(|c| c.0 == unit.id);
                let now = chooser.map(|(_, id, steps)| {
                    let value = unsafe { (e.v().get)(e.0, *id) };
                    (value * f64::from(*steps)).round().max(0.) as usize
                });
                out.push(Programs {
                    list: list.id,
                    unit: unit.id,
                    part: unit.name.clone(),
                    name: list.name.clone(),
                    names: names.clone(),
                    param: chooser.map(|c| c.1),
                    now: now.filter(|n| *n < names.len()),
                });
            }
        }
        out
    }
    /// Names of single keys, which belong to the program of a part.
    fn key_names(&self, programs: &[Programs]) -> Vec<KeyName> {
        let Some(u) = self.part::<Units>(&UNITS) else {
            return vec![];
        };
        let unit = |channel: i32| {
            let mut unit = 0;
            let code = unsafe { (u.v().by_bus)(u.0, EVENT, 0, 0, channel, &mut unit) };
            if code == OK {
                unit
            } else {
                0
            }
        };
        let parts: Vec<i32> = (0..16).map(unit).collect();
        let same = parts.iter().all(|p| *p == parts[0]);
        let mut out = vec![];
        for (channel, part) in parts.iter().enumerate().take(if same { 1 } else { 16 }) {
            let Some(p) = programs.iter().find(|p| p.unit == *part) else {
                continue;
            };
            let now = p.now.unwrap_or(0) as i32;
            if unsafe { (u.v().has_pitch_names)(u.0, p.list, now) } != OK {
                continue;
            }
            for key in 0..128u8 {
                let mut name = [0; 128];
                let to = name.as_mut_ptr();
                let code = unsafe { (u.v().pitch_name)(u.0, p.list, now, key.into(), to) };
                let name = wide(&name);
                if code == OK && !name.is_empty() {
                    out.push(KeyName {
                        key: Some(key),
                        channel: (!same).then_some(channel as u8),
                        name,
                    });
                }
            }
        }
        out
    }
    pub(super) fn offered(&self) -> Offers {
        let wanted = self.wanted.get();
        let ports = |direction: i32| -> Vec<Port> {
            let count = self.buses(AUDIO, direction).clamp(0, MAX_BUSES as i32);
            let on = |i: i32| match direction {
                0 => wanted.input(i as usize, self.mains()),
                _ => i <= i32::from(wanted.outs),
            };
            let one = |i| {
                let info = self.bus(AUDIO, direction, i)?;
                Some(Port {
                    name: wide(&info.name),
                    channels: info.channels.clamp(0, 64) as u8,
                    main: i < if direction == 0 { self.mains() as i32 } else { 1 },
                    on: on(i),
                })
            };
            (0..count).filter_map(one).collect()
        };
        let mut speaks = vec![];
        if self.buses(EVENT, 0) > 0 {
            speaks.push(match self.voice().feel {
                Feel::Notes(_) => "Notes with expression",
                Feel::Channels => "Notes, each on a channel of its own",
                Feel::Pressure => "Notes",
            });
        }
        let programs = self.all_programs();
        Offers {
            keys: self.key_names(&programs),
            programs,
            inputs: ports(0),
            outputs: ports(1),
            speaks: speaks.into_iter().map(String::from).collect(),
            takes: self.buses(EVENT, 0) > 0,
            gives: self.buses(EVENT, 1) > 0,
            marks: self.part::<AutomationState>(&AUTOMATION).is_some(),
            track: self.part::<InfoListener>(&INFO_LISTENER).is_some(),
            doubles: self.voice().doubles,
            ..Offers::default()
        }
    }
    pub(super) fn hear(&self, what: &Tell) -> Result<()> {
        match what {
            Tell::Track(t) => {
                let Some(to) = self.part::<InfoListener>(&INFO_LISTENER) else {
                    return Ok(());
                };
                let name: Vec<u16> = t.name.encode_utf16().take(127).chain([0]).collect();
                let list = Attributes::create();
                unsafe {
                    set_text(list, c"channel name".as_ptr(), name.as_ptr());
                    let size = name.len() as i64 - 1;
                    set_int(list, c"channel name length".as_ptr(), size);
                    if let Some([r, g, b]) = t.color {
                        let color = u32::from_be_bytes([255, r, g, b]);
                        set_int(list, c"channel color".as_ptr(), color.into());
                    }
                    // Plugins come ahead of the fader.
                    set_int(list, c"channel plugin location".as_ptr(), 0);
                    (to.v().set)(to.0, list);
                    attributes_release(list);
                }
                Ok(())
            }
            Tell::Marks(all) => {
                use offers::Curve::*;
                let any = |of: &[offers::Curve]| all.iter().any(|m| of.contains(&m.curve));
                let reads = i32::from(any(&[Present, Playing, Overriding, Recording]));
                let writes = i32::from(any(&[Recording]));
                if let Some(to) = self.part::<AutomationState>(&AUTOMATION) {
                    unsafe { (to.v().set)(to.0, reads | writes << 1) };
                }
                Ok(())
            }
            Tell::Layout(_) => bail!("The plugin has no other choice of channels"),
            // Not for the plugin.
            Tell::Desk(_) => Ok(()),
            Tell::Pick(param, entry) => {
                // It may put up another menu from in there.
                let found = {
                    let popped = locked(&self.office.popped);
                    let popped = popped.as_ref().filter(|p| p.param == *param);
                    let line = popped.and_then(|p| p.lines.get(*entry as usize));
                    line.map(|l| {
                        let share = |t: &Com<Target>| unsafe { Com::<Target>::share(t.0) };
                        (l.target.as_ref().map(share), l.raw.tag)
                    })
                };
                let (target, tag) = found.context("The menu is not there any more")?;
                let target = target.context("The plugin did not say what this does")?;
                let done = unsafe { (target.v().execute)(target.0, tag) };
                ensure!(done == OK, "The plugin did not do that");
                Ok(())
            }
            Tell::Program(list, i) => {
                let all = self.all_programs();
                let p = all
                    .iter()
                    .find(|p| p.list == *list && p.param.is_some())
                    .context("The plugin does not let anyone choose from this list")?;
                let steps = self.infos().find(|x| Some(x.id) == p.param);
                let steps = steps.map_or(0, |x| x.steps);
                ensure!(*i < p.names.len() && *i as i32 <= steps, "No such program");
                if let Some(u) = self.part::<Units>(&UNITS) {
                    unsafe { (u.v().select)(u.0, p.unit) };
                }
                self.set(p.param.unwrap(), *i as f64 / f64::from(steps));
                self.settle();
                self.office.room.tell(News::Values);
                Ok(())
            }
        }
    }
    /// The format has no way to ask for these. They are those that the plugin
    /// itself last put up for this parameter.
    pub(super) fn entries(&self, param: Option<u32>) -> Vec<Item> {
        const SEPARATOR: i32 = 1;
        const DISABLED: i32 = 2;
        const CHECKED: i32 = 4;
        const START: i32 = 8;
        const END: i32 = 16;
        let popped = locked(&self.office.popped);
        let mut depth = 0u8;
        let mut out = vec![];
        for (i, line) in popped
            .iter()
            .filter(|p| p.param == param)
            .flat_map(|p| p.lines.iter().enumerate())
        {
            let flags = line.raw.flags;
            let what = match flags {
                f if f & END != 0 => {
                    depth = depth.saturating_sub(1);
                    continue;
                }
                f if f & START != 0 => What::Menu,
                f if f & SEPARATOR != 0 => What::Line,
                _ => What::Entry(i as u32),
            };
            out.push(Item {
                text: wide(&line.raw.name),
                on: flags & DISABLED == 0 || what == What::Menu,
                checked: flags & CHECKED != 0,
                depth,
                what,
            });
            depth = depth.saturating_add(u8::from(what == What::Menu));
        }
        out
    }
}
