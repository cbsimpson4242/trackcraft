// SPDX-License-Identifier: GPL-3.0-or-later
//! Dragging out on Wayland. The compositor leads the drag from the moment that
//! it begins: it moves the picture, asks what is below the pointer, and says at
//! the end what came of it. It only lets a drag begin while the button is down
//! that it told of, which is why this listens to the pointer besides SDL.
use super::{
    copied, dragged, late,
    wl::{int, object, uint, Face, Heard, Kind, Proxy, Wire, NEW},
    written, End, Line, News, Order, Patience, Picture, Window,
};
use std::{
    collections::HashMap,
    fs::File,
    io::Write,
    os::fd::{AsRawFd, FromRawFd, OwnedFd},
    path::PathBuf,
    time::{Duration, Instant},
};

const LEFT: u32 = 0x110;
const ESCAPE: u32 = 1;
const COPY: u32 = 1;
const STEP: Duration = Duration::from_millis(50);

/// The globals, and what was heard of the pointer and the keys.
pub struct Desk {
    wire: Wire,
    compositor: Proxy,
    shm: Proxy,
    seat: Proxy,
    manager: Proxy,
    registry: Proxy,
    pointer: Option<Proxy>,
    keyboard: Option<Proxy>,
    /// The number of the press of the button, as long as it is down.
    pressed: Option<u32>,
    /// The number of the last thing that the user did here.
    serial: Option<u32>,
}
// SAFETY: the objects belong to the queue of `wire`, which one thread has.
unsafe impl Send for Desk {}

impl Desk {
    /// # Safety
    /// `display` is an open `wl_display` that outlives this.
    pub unsafe fn open(display: *mut std::ffi::c_void) -> Option<Self> {
        let wire = Wire::open(display)?;
        let registry = wire.registry()?;
        wire.hear(registry, Kind::Registry);
        wire.roundtrip();
        let globals: HashMap<String, (u32, u32)> = wire
            .take()
            .into_iter()
            .filter_map(|h| match h {
                Heard::Global(name, kind, version) => Some((kind, (name, version))),
                _ => None,
            })
            .collect();
        let bind = |kind: &str, face, least: u32, most: u32| {
            let (name, version) = *globals.get(kind)?;
            let there = version >= least;
            there.then(|| wire.bind(registry, name, face, version.min(most)))?
        };
        // The third version says how a drag ended, and every desktop has it.
        let manager = bind("wl_data_device_manager", Face::Manager, 3, 3);
        let compositor = bind("wl_compositor", Face::Compositor, 3, 4);
        let shm = bind("wl_shm", Face::Shm, 1, 1);
        let seat = bind("wl_seat", Face::Seat, 3, 5);
        let (Some(manager), Some(compositor), Some(shm), Some(seat)) =
            (manager, compositor, shm, seat)
        else {
            for made in [manager, compositor, shm, seat, Some(registry)] {
                made.into_iter().for_each(|p| wire.forget(p, None));
            }
            return None;
        };
        wire.hear(seat, Kind::Seat);
        wire.roundtrip();
        Some(Self {
            wire,
            compositor,
            shm,
            seat,
            manager,
            registry,
            pointer: None,
            keyboard: None,
            pressed: None,
            serial: None,
        })
    }
    /// The seat has a pointer or keys, or has them no more.
    fn abilities(&mut self, bits: u32) {
        let w = &self.wire;
        for (bit, one, face, kind) in [
            (1, &mut self.pointer, Face::Pointer, Kind::Pointer),
            (2, &mut self.keyboard, Face::Keyboard, Kind::Keyboard),
        ] {
            // SAFETY: the seat is alive. Its requests 0 and 1 make the two,
            // and 1 and 0 of those give them up again.
            unsafe {
                match (bits & bit != 0, one.is_some()) {
                    (true, false) => {
                        *one = w.make(self.seat, bit - 1, &mut [NEW], face, 5);
                        one.iter().for_each(|p| w.hear(*p, kind));
                    }
                    (false, true) => {
                        let code = if bit == 1 { 1 } else { 0 };
                        one.take().into_iter().for_each(|p| w.forget(p, Some(code)));
                    }
                    _ => {}
                }
            }
        }
    }
    /// Something to hand over, in the types given.
    fn source<'a>(&self, kinds: impl Iterator<Item = &'a str>, drag: bool) -> Option<Proxy> {
        let w = &self.wire;
        // SAFETY: the manager is alive; codes and arguments as the protocol
        // has them for version 3. The texts live until the call is over.
        unsafe {
            let source = w.make(self.manager, 0, &mut [NEW], Face::Source, 3)?;
            w.hear(source, Kind::Source);
            for k in kinds {
                let k = std::ffi::CString::new(k).ok()?;
                w.tell(source, 0, &mut [super::wl::Arg { s: k.as_ptr() }]);
            }
            if drag {
                w.tell(source, 2, &mut [uint(COPY)]);
            }
            Some(source)
        }
    }
    fn device(&self) -> Option<Proxy> {
        // SAFETY: manager and seat are alive.
        unsafe {
            let mut args = [NEW, object(self.seat)];
            self.wire.make(self.manager, 1, &mut args, Face::Device, 3)
        }
    }
    /// The device goes, but not before everything that is under way to it has
    /// come. An offer to one that is gone would never be numbered here, and
    /// the library takes the next one for an error of the compositor.
    fn release(&self, device: Proxy) {
        // SAFETY: alive until here.
        unsafe {
            self.wire.tell(device, 2, &mut [NEW]);
            self.wire.roundtrip();
            self.wire.forget(device, None);
        }
    }
    /// The surface that goes along with the pointer, and what holds its picture.
    fn icon(&self, p: &Picture) -> Option<[Proxy; 2]> {
        let (w, h) = (p.width as i32, p.height as i32);
        let whole = p.scale.max(1.) as i32;
        if w <= 0 || h <= 0 || w % whole != 0 || h % whole != 0 {
            return None;
        }
        let file = shared(&p.pixels)?;
        let wire = &self.wire;
        // SAFETY: all objects are alive; codes and arguments as the protocol
        // has them. The library keeps a copy of the open file.
        unsafe {
            let mut args = [NEW, int(file.as_raw_fd()), int(p.pixels.len() as i32)];
            let pool = wire.make(self.shm, 0, &mut args, Face::Pool, 1)?;
            // Four bytes for a pixel with how much it covers.
            let mut args = [NEW, int(0), int(w), int(h), int(w * 4), uint(0)];
            let buffer = wire.make(pool, 0, &mut args, Face::Buffer, 1);
            wire.forget(pool, Some(1));
            let surface = wire.make(self.compositor, 0, &mut [NEW], Face::Surface, 3);
            match (surface, buffer) {
                (Some(s), Some(b)) => {
                    wire.tell(s, 8, &mut [int(whole)]);
                    Some([s, b])
                }
                (s, b) => {
                    for made in [s, b].into_iter().flatten() {
                        wire.forget(made, Some(0));
                    }
                    None
                }
            }
        }
    }
    /// Show the picture, beside the pointer.
    fn show(&self, [surface, buffer]: [Proxy; 2]) {
        const FAR: i32 = i32::MAX;
        // SAFETY: both are alive.
        unsafe {
            let w = &self.wire;
            w.tell(surface, 1, &mut [object(buffer), int(14), int(14)]);
            w.tell(surface, 2, &mut [int(0), int(0), int(FAR), int(FAR)]);
            w.tell(surface, 6, &mut [NEW]);
        }
    }
}
impl Drop for Desk {
    fn drop(&mut self) {
        self.abilities(0);
        // SAFETY: all alive, and not used again.
        unsafe {
            let w = &self.wire;
            for one in [
                self.manager,
                self.compositor,
                self.shm,
                self.seat,
                self.registry,
            ] {
                w.forget(one, None);
            }
        }
        self.wire.flush();
    }
}
/// A file without a name that the compositor can read too.
fn shared(pixels: &[u8]) -> Option<File> {
    extern "C" {
        fn memfd_create(name: *const std::ffi::c_char, flags: u32) -> i32;
    }
    const CLOSE_ON_EXEC: u32 = 1;
    // SAFETY: the name is a text, and a new file belongs to nobody else.
    let mut file = unsafe {
        let fd = memfd_create(c"picture".as_ptr(), CLOSE_ON_EXEC);
        (fd >= 0).then(|| File::from_raw_fd(fd))?
    };
    file.write_all(pixels).ok()?;
    Some(file)
}

/// What is on its way out.
struct Drag {
    source: Proxy,
    device: Proxy,
    icon: Option<[Proxy; 2]>,
    offers: Vec<Proxy>,
    held: bool,
    files: Option<Vec<PathBuf>>,
    /// Asked for before the files were there.
    asking: Vec<(String, OwnedFd)>,
    asked: bool,
    /// The type and the action of what is below both suit.
    target: bool,
    action: bool,
    told: bool,
    /// Over a window of this program again, and over which.
    home: Option<u64>,
    dropped: Option<Instant>,
    /// It ended in this program, and only the rest is handed over.
    over: bool,
}
struct Out {
    desk: Desk,
    line: Line,
    /// The last drag ended outside, before SDL told that the button is up.
    gone: bool,
    patience: Patience,
    drag: Option<Drag>,
    clip: Option<(Proxy, Vec<PathBuf>)>,
    /// A drag has begun since the last press.
    after: bool,
}

pub(super) fn run(desk: Desk, line: Line, patience: Patience) {
    let mut out = Out {
        desk,
        line,
        gone: false,
        patience,
        drag: None,
        clip: None,
        after: false,
    };
    let mut well = true;
    loop {
        for heard in out.desk.wire.take() {
            out.hear(heard);
        }
        while let Some(order) = out.line.next() {
            if !out.order(order) {
                out.finish(End::Cancelled);
                out.unclip();
                return;
            }
        }
        out.late();
        if !well {
            out.finish(End::Failed);
            while !matches!(out.line.orders.recv(), Err(_) | Ok(Order::Quit)) {}
            out.unclip();
            return;
        }
        let most = out.drag.is_some().then_some(STEP);
        let fd = out.desk.wire.fd;
        well = out.desk.wire.read(|| out.line.wait(fd, most));
    }
}
impl Out {
    fn order(&mut self, order: Order) -> bool {
        match order {
            Order::Quit => return false,
            // SDL sees the pointer outside as long as the button is down.
            Order::Watch(_) => self.gone = false,
            Order::Idle => {}
            Order::Begin {
                picture,
                from,
                held,
            } => {
                self.finish(End::Cancelled);
                self.gone = false;
                if !self.begin(picture, from, held) {
                    self.line.tell(News::End(End::Cancelled));
                }
            }
            Order::Files(files) => {
                if let Some(d) = &mut self.drag {
                    for (kind, to) in std::mem::take(&mut d.asking) {
                        give(&kind, &files, to);
                    }
                    d.files = Some(files);
                    // Only now can it be asked to hurry.
                    d.dropped = d.dropped.map(|_| Instant::now());
                }
            }
            Order::Failed => self.finish(End::Failed),
            Order::Cancel => self.finish(End::Cancelled),
            Order::Settle(tell) => {
                let _ = tell.send(self.gone || self.drag.as_ref().is_some_and(|d| !d.over));
            }
            Order::Clipboard(files, tell) => {
                let _ = tell.send(self.copy(files));
            }
        }
        true
    }
    fn begin(&mut self, picture: Option<Picture>, from: Option<Window>, held: bool) -> bool {
        let (Some(serial), Some(from)) = (self.desk.pressed, from) else {
            // The button is up already, and no drag may begin.
            return false;
        };
        let d = &self.desk;
        let Some(source) = d.source(dragged(), true) else {
            return false;
        };
        let Some(device) = d.device() else {
            // SAFETY: made above, and used by nothing yet.
            unsafe { d.wire.forget(source, Some(1)) };
            return false;
        };
        let icon = picture.and_then(|p| d.icon(&p));
        // SAFETY: the window waits for this order before it can be closed.
        unsafe {
            d.wire.hear(device, Kind::Device);
            let surface = icon.map_or(std::ptr::null_mut(), |i| i[0]);
            let mut args = [
                object(source),
                object(from.number as Proxy),
                object(surface),
                uint(serial),
            ];
            d.wire.tell(device, 0, &mut args);
        }
        icon.into_iter().for_each(|i| d.show(i));
        self.after = true;
        self.drag = Some(Drag {
            source,
            device,
            icon,
            offers: vec![],
            held,
            files: None,
            asking: vec![],
            asked: false,
            target: false,
            action: false,
            told: false,
            home: None,
            dropped: None,
            over: false,
        });
        true
    }
    fn copy(&mut self, files: Vec<PathBuf>) -> bool {
        let d = &self.desk;
        let Some(serial) = d.serial else { return false };
        let (Some(source), Some(device)) = (d.source(copied(), false), d.device()) else {
            return false;
        };
        // SAFETY: both were made just now.
        unsafe {
            d.wire.hear(device, Kind::Device);
            d.wire.tell(device, 1, &mut [object(source), uint(serial)]);
        }
        self.unclip();
        self.clip = Some((source, files));
        // What is on the clipboard stays when the device goes. A compositor
        // that does not agree says so meanwhile.
        self.desk.release(device);
        for heard in self.desk.wire.take() {
            self.hear(heard);
        }
        self.clip.is_some()
    }
    fn unclip(&mut self) {
        if let Some((source, _)) = self.clip.take() {
            // SAFETY: alive until here.
            unsafe { self.desk.wire.forget(source, Some(1)) };
        }
    }
    /// It is over, or there was none.
    fn finish(&mut self, end: End) {
        let Some(d) = self.drag.take() else { return };
        // SAFETY: all alive until here. Without its source, a drag that still
        // goes on is ended by the compositor.
        unsafe {
            let w = &self.desk.wire;
            for one in d.offers {
                w.forget(one, Some(2));
            }
            w.forget(d.source, Some(1));
            for one in d.icon.into_iter().flatten() {
                w.forget(one, Some(0));
            }
        }
        self.desk.release(d.device);
        self.desk.pressed = None;
        if !d.over {
            self.gone = end != End::Home;
            self.line.tell(News::End(end));
        }
    }
    fn late(&mut self) {
        let Some(d) = &self.drag else { return };
        let waits = d.dropped.filter(|_| d.files.is_some());
        if waits.is_some_and(|since| late(since, self.patience.taking)) {
            let end = if d.asked { End::Taken } else { End::Silent };
            self.finish(end);
        }
    }
    /// What is below may have changed its mind.
    fn takes(&mut self) {
        let Some(d) = &mut self.drag else { return };
        let takes = d.target && d.action && d.home.is_none();
        if std::mem::replace(&mut d.told, takes) != takes {
            self.line.tell(News::Over(takes));
        }
    }
    fn hear(&mut self, heard: Heard) {
        let drag = self.drag.as_ref().map(|d| d.source as usize);
        let clip = self.clip.as_ref().map(|c| c.0 as usize);
        match heard {
            Heard::Global(..) => {}
            Heard::Abilities(bits) => self.desk.abilities(bits),
            Heard::Pointer(over) => {
                if over
                    && self
                        .drag
                        .as_ref()
                        .is_some_and(|d| d.dropped.is_none() && !d.over)
                {
                    // The pointer is as free as before a drag. It was let go
                    // before the compositor knew of it.
                    self.finish(End::Cancelled);
                }
            }
            Heard::Button {
                serial,
                button,
                down,
            } => {
                self.desk.serial = Some(serial);
                if button == LEFT {
                    self.desk.pressed = down.then_some(serial);
                    if self
                        .drag
                        .as_ref()
                        .is_some_and(|d| d.dropped.is_none() && !d.over)
                    {
                        self.finish(End::Cancelled);
                    }
                    if down && std::mem::take(&mut self.after) {
                        self.line.tell(News::Press);
                    }
                }
            }
            Heard::Focus(serial) => self.desk.serial = Some(serial),
            Heard::Key { serial, key, down } => {
                self.desk.serial = Some(serial);
                let going = self.drag.as_ref().is_some_and(|d| d.dropped.is_none());
                if key == ESCAPE && down && going {
                    self.finish(End::Cancelled);
                }
            }
            Heard::Send(who, kind, to) if Some(who) == drag => {
                let Some(d) = &mut self.drag else { return };
                d.asked |= d.dropped.is_some();
                match &d.files {
                    Some(files) => give(&kind, files, to),
                    None => d.asking.push((kind, to)),
                }
            }
            Heard::Send(who, kind, to) if Some(who) == clip => {
                if let Some((_, files)) = &self.clip {
                    give(&kind, files, to);
                }
            }
            Heard::Send(..) => {}
            Heard::Target(who, takes) if Some(who) == drag => {
                if let Some(d) = &mut self.drag {
                    d.target = takes;
                }
                self.takes();
            }
            Heard::Action(who, action) if Some(who) == drag => {
                if let Some(d) = &mut self.drag {
                    d.action = action != 0;
                }
                self.takes();
            }
            Heard::Dropped(who) if Some(who) == drag => {
                if let Some(d) = &mut self.drag {
                    d.dropped = Some(Instant::now());
                }
            }
            Heard::Finished(who) if Some(who) == drag => self.finish(End::Taken),
            Heard::Ended(who) if Some(who) == clip => self.unclip(),
            Heard::Ended(who) if Some(who) == drag => {
                let taking = self
                    .drag
                    .as_ref()
                    .is_some_and(|d| d.dropped.is_some() && d.told);
                self.finish(if taking { End::Vanished } else { End::Refused });
            }
            Heard::Target(..)
            | Heard::Action(..)
            | Heard::Dropped(_)
            | Heard::Finished(_)
            | Heard::Ended(_) => {}
            Heard::Offer(one) => match &mut self.drag {
                Some(d) => d.offers.push(one as Proxy),
                // SAFETY: new, and used by nothing.
                None => unsafe { self.desk.wire.forget(one as Proxy, Some(2)) },
            },
            Heard::Enter {
                serial,
                surface,
                at: (x, y),
                offer,
            } => {
                let Some(d) = self.drag.as_mut().filter(|d| !d.over) else {
                    return;
                };
                d.home = Some(surface);
                if !d.held {
                    // SDL agrees to it as well, but only when it gets to it,
                    // and until then a drop would come to nothing.
                    let offer = offer as Proxy;
                    if d.offers.contains(&offer) {
                        let list = super::wl::Arg {
                            s: c"text/uri-list".as_ptr(),
                        };
                        // SAFETY: one of the offers that are alive.
                        unsafe {
                            let w = &self.desk.wire;
                            w.tell(offer, 0, &mut [uint(serial), list]);
                            w.tell(offer, 4, &mut [uint(COPY), uint(COPY)]);
                        }
                    }
                    self.line.tell(News::Back(Some((surface, x, y))));
                }
                self.takes();
            }
            Heard::Motion(x, y) => {
                let Some(d) = self.drag.as_ref().filter(|d| !d.held && !d.over) else {
                    return;
                };
                if let Some(surface) = d.home {
                    self.line.tell(News::Back(Some((surface, x, y))));
                }
            }
            Heard::Leave => {
                let Some(d) = self.drag.as_mut().filter(|d| !d.over) else {
                    return;
                };
                // Behind a drop it leaves as well.
                if d.home.take().is_some() && !d.held && d.dropped.is_none() {
                    self.line.tell(News::Left);
                }
            }
            Heard::Drop => {
                let Some(d) = self.drag.as_mut().filter(|d| !d.over) else {
                    return;
                };
                // SDL takes the files now, as it takes all others, and gets
                // them from here. The program knows better what it was.
                d.over = true;
                let end = if d.held { End::Refused } else { End::Home };
                self.line.tell(News::End(end));
            }
        }
    }
}
/// Write what is asked for. Whoever asked may read it slowly or never, so this
/// waits for nobody.
fn give(kind: &str, files: &[PathBuf], to: OwnedFd) {
    let Some(data) = written(kind, files) else {
        return;
    };
    let _ = std::thread::Builder::new()
        .name("handing over".into())
        .spawn(move || File::from(to).write_all(&data));
}
