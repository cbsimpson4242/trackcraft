// SPDX-License-Identifier: GPL-3.0-or-later
//! The way to a sound server, against a stand-in for the client library: the
//! same functions, and behind them a server that a test can stop, start and set.
use super::*;
use crate::audio::io::server::Server;
use std::{
    ffi::{c_char, c_int, c_ulong, c_void, CStr, CString},
    sync::{Mutex, MutexGuard},
};
use trackcraft_native::server as native;

struct FakePort {
    name: CString,
    flags: c_ulong,
    /// Read and written by the callback without a lock, as with the real one.
    data: Vec<f32>,
}
#[derive(Default)]
struct Fake {
    up: bool,
    rate: u32,
    block: u32,
    /// Outputs and inputs of the sound card.
    cards: (usize, usize),
    late: (u32, u32),
    names: Vec<String>,
    ports: Vec<usize>,
    cables: Vec<(String, String)>,
    process: Option<(native::OnFrames, usize)>,
    on_buffer: Option<(native::OnFrames, usize)>,
    on_xrun: Option<(native::OnXrun, usize)>,
    on_shutdown: Option<(native::OnShutdown, usize)>,
    active: bool,
    clients: i32,
    rolling: bool,
    frame: u32,
    allocated: u64,
}
static FAKE: Mutex<Option<Fake>> = Mutex::new(None);
/// There is one library, so one test at a time.
static TURN: Mutex<()> = Mutex::new(());
const CLIENT: usize = 64;

fn with<T>(f: impl FnOnce(&mut Fake) -> T) -> T {
    f(FAKE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_default())
}
fn text(p: *const c_char) -> String {
    unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
}
fn port(p: usize) -> &'static mut FakePort {
    unsafe { &mut *(p as *mut FakePort) }
}

unsafe extern "C" fn client_open(
    name: *const c_char,
    options: c_int,
    status: *mut c_int,
) -> native::Client {
    assert_eq!(options, native::NO_START_SERVER);
    with(|f| {
        if !f.up {
            unsafe { *status = 0x11 };
            return std::ptr::null_mut();
        }
        f.clients += 1;
        f.names.push(text(name));
        CLIENT as native::Client
    })
}
unsafe extern "C" fn client_close(_: native::Client) -> c_int {
    with(|f| {
        f.clients -= 1;
        (f.active, f.process) = (false, None);
        for p in f.ports.drain(..) {
            drop(unsafe { Box::from_raw(p as *mut FakePort) });
        }
        f.cables.clear();
    });
    0
}
unsafe extern "C" fn set_process(_: native::Client, f: native::OnFrames, a: *mut c_void) -> c_int {
    with(|x| x.process = Some((f, a as usize)));
    0
}
unsafe extern "C" fn set_buffer(_: native::Client, f: native::OnFrames, a: *mut c_void) -> c_int {
    with(|x| x.on_buffer = Some((f, a as usize)));
    0
}
unsafe extern "C" fn set_rate(_: native::Client, _: native::OnFrames, _: *mut c_void) -> c_int {
    0
}
unsafe extern "C" fn set_xrun(_: native::Client, f: native::OnXrun, a: *mut c_void) -> c_int {
    with(|x| x.on_xrun = Some((f, a as usize)));
    0
}
unsafe extern "C" fn set_shutdown(_: native::Client, f: native::OnShutdown, a: *mut c_void) {
    with(|x| x.on_shutdown = Some((f, a as usize)));
}
unsafe extern "C" fn register(
    _: native::Client,
    name: *const c_char,
    kind: *const c_char,
    flags: c_ulong,
    _: c_ulong,
) -> native::Port {
    assert_eq!(text(kind), "32 bit float mono audio");
    let new = Box::new(FakePort {
        name: CString::new(format!("trackcraft:{}", text(name))).unwrap(),
        flags,
        data: vec![0.; 1 << 14],
    });
    let new = Box::into_raw(new);
    with(|f| f.ports.push(new as usize));
    new as native::Port
}
unsafe extern "C" fn get_buffer(p: native::Port, frames: u32) -> *mut c_void {
    let data = &mut port(p as usize).data;
    assert!(frames as usize <= data.len());
    data.as_mut_ptr() as *mut c_void
}
unsafe extern "C" fn port_name(p: native::Port) -> *const c_char {
    port(p as usize).name.as_ptr()
}
unsafe extern "C" fn port_latency(_: native::Port, mode: c_int, r: *mut native::Range) {
    let late = with(|f| match mode {
        native::PLAYBACK => f.late.0,
        _ => f.late.1,
    });
    unsafe { *r = native::Range { min: 0, max: late } };
}
/// The server only works them out again when a client asks for it.
unsafe extern "C" fn recompute(_: native::Client) -> c_int {
    with(|f| f.late = (f.block * 2, f.block));
    0
}
unsafe extern "C" fn activate(_: native::Client) -> c_int {
    with(|f| f.active = true);
    0
}
unsafe extern "C" fn deactivate(_: native::Client) -> c_int {
    with(|f| f.active = false);
    0
}
unsafe extern "C" fn sample_rate(_: native::Client) -> u32 {
    with(|f| f.rate)
}
unsafe extern "C" fn buffer_size(_: native::Client) -> u32 {
    with(|f| f.block)
}
unsafe extern "C" fn get_ports(
    _: native::Client,
    _: *const c_char,
    _: *const c_char,
    flags: c_ulong,
) -> *mut *const c_char {
    assert_ne!(flags & native::PORT_IS_PHYSICAL, 0);
    let (count, word) = with(|f| match flags & native::PORT_IS_INPUT {
        0 => (f.cards.1, "capture"),
        _ => (f.cards.0, "playback"),
    });
    if count == 0 {
        return std::ptr::null_mut();
    }
    let name = |i| CString::new(format!("system:{word}_{}", i + 1)).unwrap();
    let mut all: Vec<_> = (0..count)
        .map(|i| name(i).into_raw().cast_const())
        .collect();
    all.push(std::ptr::null());
    Box::leak(all.into_boxed_slice()).as_mut_ptr()
}
unsafe extern "C" fn free(_: *mut c_void) {}
unsafe extern "C" fn connect(_: native::Client, a: *const c_char, b: *const c_char) -> c_int {
    with(|f| f.cables.push((text(a), text(b))));
    0
}
unsafe extern "C" fn query(_: native::Client, _: *mut c_void) -> c_int {
    with(|f| f.rolling as c_int)
}
unsafe extern "C" fn frame(_: native::Client) -> u32 {
    with(|f| f.frame)
}
unsafe extern "C" fn start(_: native::Client) {
    with(|f| f.rolling = true);
}
unsafe extern "C" fn stop(_: native::Client) {
    with(|f| f.rolling = false);
}
unsafe extern "C" fn locate(_: native::Client, to: u32) -> c_int {
    with(|f| f.frame = to);
    0
}

type Open = unsafe extern "C" fn(*const c_char, c_int, *mut c_int) -> native::Client;
type OpenMore = unsafe extern "C" fn(*const c_char, c_int, *mut c_int, ...) -> native::Client;
fn calls() -> native::Calls {
    native::Calls {
        // SAFETY: a call with more arguments than it reads is the same call.
        client_open: unsafe { std::mem::transmute::<Open, OpenMore>(client_open) },
        client_close,
        set_process,
        set_buffer_size: set_buffer,
        set_sample_rate: set_rate,
        set_xrun,
        on_shutdown: set_shutdown,
        port_register: register,
        port_get_buffer: get_buffer,
        port_name,
        port_latency,
        recompute: Some(recompute),
        activate,
        deactivate,
        sample_rate,
        buffer_size,
        get_ports,
        connect,
        free,
        transport_query: query,
        transport_frame: frame,
        transport_start: start,
        transport_stop: stop,
        transport_locate: locate,
    }
}

struct Desk {
    rig: Rig,
    /// What every output port played, one after the other.
    tape: Vec<Vec<f32>>,
    at: usize,
    _turn: MutexGuard<'static, ()>,
}
fn desk(rate: u32, block: u32, cards: (usize, usize)) -> Desk {
    let turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    with(|f| {
        *f = Fake {
            up: true,
            rate,
            block,
            cards,
            late: (block * 2, block),
            ..Fake::default()
        }
    });
    Desk {
        rig: Rig::new(Box::new(Server::with(calls())), Default::default()),
        tape: vec![],
        at: 0,
        _turn: turn,
    }
}
impl Desk {
    /// One callback of the server. Every input hears its own number and noise.
    fn turn(&mut self) {
        let (run, frames, ports) = with(|f| {
            let run = f.process.filter(|_| f.active && f.up);
            (run, f.block, f.ports.clone())
        });
        let Some((process, arg)) = run else { return };
        let inputs = ports
            .iter()
            .filter(|p| port(**p).flags == native::PORT_IS_INPUT);
        for (c, p) in inputs.enumerate() {
            for i in 0..frames as usize {
                port(*p).data[i] = noise(self.at + i) / (c + 1) as f32;
            }
        }
        let made = device_tests::allocations(|| {
            process(frames, arg as *mut c_void);
        });
        let outputs = ports
            .iter()
            .filter(|p| port(**p).flags == native::PORT_IS_OUTPUT);
        for (c, p) in outputs.enumerate() {
            if self.tape.len() <= c {
                self.tape.push(vec![]);
            }
            self.tape[c].extend_from_slice(&port(*p).data[..frames as usize]);
        }
        self.at += frames as usize;
        with(|f| {
            f.allocated += made;
            f.frame += frames * f.rolling as u32;
        });
    }
    /// Until so many frames of the performance were heard.
    fn play(&mut self, p: &Playback, frames: u64) {
        let until = Instant::now() + Duration::from_secs(20);
        while p.position() < frames {
            assert!(Instant::now() < until, "the server's client does not play");
            // As a server does, leave the program the time that it needs.
            if p.board.horizon() < (p.position() + 1_024).min(p.end.get()) {
                thread::sleep(Duration::from_micros(300));
                continue;
            }
            self.turn();
        }
    }
}

#[test]
fn a_client_with_named_ports_plays_and_records_at_the_servers_pace() -> Result<()> {
    let mut d = desk(48_000, 256, (4, 6));
    let mut names = Side::default();
    names.rename(Mono(1), "Bass");
    d.rig.call(names, Side::default());
    let shape = d.rig.output()?;
    assert_eq!((shape.channels, shape.rate, shape.block), (4, 48_000, 256));
    assert_eq!(d.rig.input()?.channels, 6);
    let (named, cables) = with(|f| {
        assert!(f.names.iter().all(|n| n == "trackcraft"));
        assert_eq!(f.clients, 1);
        let named: Vec<_> = f
            .ports
            .iter()
            .map(|p| text(port(*p).name.as_ptr()))
            .collect();
        (named, f.cables.clone())
    });
    assert_eq!(named[0], "trackcraft:out_1");
    assert_eq!(
        named[4..7],
        ["trackcraft:in_1", "trackcraft:in_2 Bass", "trackcraft:in_3"]
    );
    assert_eq!(cables.len(), 10);
    let cable = |a: &str, b: &str| cables.contains(&(a.into(), b.into()));
    assert!(cable("trackcraft:out_3", "system:playback_3"));
    assert!(cable("system:capture_6", "trackcraft:in_6"));

    let mut b = track("B", 30_000, |n| noise(n as usize + 50));
    b.lane.routing.output = Output::Port(Pair(2));
    let s = song(vec![track("A", 30_000, |n| noise(n as usize)), b]);
    let p = play(&d.rig, &s)?;
    let mut line = takes::Line::through(&d.rig, 6)?;
    let dir = tempdir()?;
    let keep = takes::Keep {
        dir: dir.path().into(),
        depth: takes::Depth::Float,
        scratch: None,
    };
    let lane = takes::Lane {
        name: "Bass".into(),
        picks: vec![1],
    };
    d.play(&p, 2_000);
    let mut reel = line.record(&keep, &[lane], Rate::FILE)?;
    d.play(&p, 28_000);
    let from = zero(&p);
    for n in 0..27_000 {
        assert_eq!(d.tape[0][from + n], noise(n));
        assert_eq!(d.tape[2][from + n], noise(n + 50));
    }
    line.finish();
    reel.stop()?;
    let began = reel.began().context("nothing came")? as usize;
    let took = tape(&reel.files[0])?;
    assert!(took.len() > 20_000);
    for (n, x) in took.iter().enumerate() {
        assert_eq!(x[0], noise(began + n) / 2.);
    }
    let r = d.rig.report();
    assert_eq!((r.late_out, r.late_in), (512, 256));
    assert_eq!(r.round_trip(), 16.);

    // Another buffer in the middle of the song is told, and heard by nobody.
    with(|f| f.block = 64);
    let (told, arg) = with(|f| f.on_buffer).unwrap();
    told(64, arg as *mut c_void);
    let news = d.rig.tick();
    assert!(
        matches!(&news, Some(News::Told(t)) if t.contains("64")),
        "{news:?}"
    );
    let (xrun, arg) = with(|f| f.on_xrun).unwrap();
    xrun(arg as *mut c_void);
    assert_eq!(d.rig.tick(), None);
    let r = d.rig.report();
    assert_eq!((r.dropouts, r.late_out, r.late_in), (1, 128, 64));
    d.play(&p, 29_500);
    assert!((0..29_000).all(|n| d.tape[0][from + n] == noise(n)));
    assert_eq!(with(|f| f.allocated), 0);
    Ok(())
}

#[test]
fn the_client_stays_and_comes_back_with_the_server() -> Result<()> {
    let mut d = desk(44_100, 128, (2, 0));
    // It connects by itself, for others to find it.
    let news = d.rig.tick();
    assert!(
        matches!(&news, Some(News::Told(t)) if t.contains("JACK")),
        "{news:?}"
    );
    assert_eq!(with(|f| f.clients), 1);
    let s = song(vec![track("A", 60_000, |n| noise(n as usize))]);
    let p = play(&d.rig, &s)?;
    d.play(&p, 4_000);
    // The server ends.
    let (gone, arg) = with(|f| {
        (f.up, f.active) = (false, false);
        f.on_shutdown.unwrap()
    });
    gone(arg as *mut c_void);
    let news = d.rig.tick().or_else(|| d.rig.tick());
    assert!(
        matches!(&news, Some(News::Lost(t)) if t.contains("no JACK server")),
        "{news:?}"
    );
    assert!(p.done());
    drop(p);
    assert!(play(&d.rig, &s).is_err());
    assert_eq!(with(|f| f.clients), 0);
    // It starts again, with another rate.
    with(|f| (f.up, f.rate) = (true, 96_000));
    let until = Instant::now() + Duration::from_secs(10);
    while d.rig.tick() != Some(News::Back("the JACK server".into())) {
        assert!(Instant::now() < until);
        thread::sleep(Duration::from_millis(20));
    }
    let p = play(&d.rig, &s)?;
    assert_eq!(d.rig.output()?.rate, 96_000);
    d.play(&p, 4_000);
    // Two are the most that it gives where there is no card at all.
    drop(p);
    d.rig = Rig::new(Box::new(Server::with(calls())), Default::default());
    with(|f| f.cards = (0, 0));
    assert_eq!(d.rig.output()?.channels, 2);
    Ok(())
}

#[test]
fn the_servers_transport_is_followed_and_led() -> Result<()> {
    let d = desk(96_000, 128, (2, 2));
    assert_eq!(d.rig.transport(), None);
    d.rig.output()?;
    assert_eq!(d.rig.transport(), Some((false, 0)));
    // Frames of the song on the server's own scale.
    d.rig.roll(true, Some(24_000));
    assert_eq!(with(|f| (f.rolling, f.frame)), (true, 48_000));
    assert_eq!(d.rig.transport(), Some((true, 24_000)));
    d.rig.roll(false, None);
    assert_eq!(d.rig.transport(), Some((false, 24_000)));
    Ok(())
}

#[test]
fn noise_on_the_servers_input_is_no_test_signal() -> Result<()> {
    let mut d = desk(48_000, 128, (2, 2));
    let mut probe = Probe::start(&d.rig, Pair(0), Mono(0))?;
    let until = Instant::now() + Duration::from_secs(30);
    // The noise on the input is not the signal.
    let e = loop {
        if let Some(found) = probe.poll() {
            break found.unwrap_err().to_string();
        }
        assert!(Instant::now() < until);
        d.turn();
        thread::sleep(Duration::from_micros(50));
    };
    assert!(e.contains("Check the cable"), "{e}");
    Ok(())
}
