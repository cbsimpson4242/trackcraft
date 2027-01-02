// SPDX-License-Identifier: GPL-3.0-or-later
//! Clients on the loopback interface against the whole program, at a port that
//! the system chooses as free.
use super::{
    super::{
        places::{self, Kind},
        station_tests::own,
        tests::{at, near, wide, Rig},
        *,
    },
    host::{self, allowed, Setup, CLIENTS, VERBS},
    osc::{self, Arg, Message},
    server,
};
use std::{
    net::{SocketAddr, UdpSocket},
    time::SystemTime,
};

struct Client {
    socket: UdpSocket,
    to: SocketAddr,
    /// Messages that came and were not looked at yet.
    got: Vec<Message>,
}
fn int(n: i32) -> Arg {
    Arg::Int(n)
}
fn float(n: f32) -> Arg {
    Arg::Float(n)
}
fn text(t: &str) -> Arg {
    Arg::Text(t.into())
}
fn m(address: &str, args: &[Arg]) -> Message {
    Message::new(address, args.to_vec())
}
impl Client {
    fn new(r: &Rig) -> Result<Self> {
        let socket = UdpSocket::bind(("127.0.0.1", 0))?;
        socket.set_nonblocking(true)?;
        let to = r.control.net.listening().context("Not listening")?;
        Ok(Self {
            socket,
            to,
            got: vec![],
        })
    }
    fn raw(&self, r: &mut Rig, bytes: &[u8]) -> Result<()> {
        self.hand_over(r, bytes)?;
        r.tick()
    }
    /// Send it, and wait until the program has it.
    fn hand_over(&self, r: &Rig, bytes: &[u8]) -> Result<()> {
        let before: u64 = r.control.net.counts().iter().sum();
        self.socket.send_to(bytes, self.to)?;
        // The thread that listens counts what it has handed over.
        let began = Instant::now();
        while r.control.net.counts().iter().sum::<u64>() == before {
            assert!(began.elapsed() < Duration::from_secs(5), "nothing came");
            std::thread::sleep(Duration::from_millis(1));
        }
        Ok(())
    }
    /// Send a message and let the program act on it.
    fn send(&self, r: &mut Rig, address: &str, args: &[Arg]) -> Result<()> {
        self.raw(r, &osc::write(&m(address, args)))
    }
    fn bundle(&self, r: &mut Rig, tag: u64, all: &[Message]) -> Result<()> {
        let mut b = b"#bundle\0".to_vec();
        b.extend(tag.to_be_bytes());
        for x in all {
            let x = osc::write(x);
            b.extend((x.len() as u32).to_be_bytes());
            b.extend(x);
        }
        self.raw(r, &b)
    }
    /// Everything that has come. On loopback it is there once it is sent.
    fn take(&mut self) -> Vec<Message> {
        let mut buf = [0; osc::PACKET];
        while let Ok(n) = self.socket.recv(&mut buf) {
            let all = osc::read(&buf[..n]).expect("answers are whole");
            self.got.extend(all.into_iter().map(|x| x.1));
        }
        std::mem::take(&mut self.got)
    }
    fn ask(&mut self, r: &mut Rig, address: &str) -> Result<Vec<Message>> {
        self.take();
        self.send(r, "/get", &[text(address)])?;
        // What it follows as well is left out.
        Ok(self.take())
    }
    /// The one value of an address.
    fn value(&mut self, r: &mut Rig, address: &str) -> Result<Arg> {
        let all = self.ask(r, address)?;
        assert_eq!(all.len(), 1, "{address}: {all:?}");
        assert_eq!(all[0].address, address, "{all:?}");
        Ok(all[0].args[0].clone())
    }
}
fn listen(a: Studio) -> Result<(Rig, Client)> {
    let mut r = Rig::new(a, &[("dev", "Device")])?;
    r.net_change(|s| (s.on, s.port) = (true, 0));
    let c = Client::new(&r)?;
    Ok((r, c))
}
fn mixer() -> Result<Studio> {
    let mut a = wide()?;
    for (i, name) in ["Hall", "Plate", "Echo"].into_iter().enumerate() {
        let bus = audio::routing::Bus {
            id: i as u16 + 4,
            name: name.into(),
            ..Default::default()
        };
        a.now.session.routing.buses.push(bus);
    }
    a.tidy();
    Ok(a)
}

#[test]
fn nobody_is_listened_to_until_it_is_turned_on_and_then_only_from_here() -> Result<()> {
    let off = Setup::default();
    assert!(!off.on && !off.everywhere && off.port >= 1024);
    let mut r = Rig::new(Studio::new(None)?, &[])?;
    r.tick()?;
    assert!(r.control.net.listening().is_none() && !r.control.net.busy());
    r.net_change(|s| s.port = 0);
    r.tick()?;
    assert!(
        r.control.net.listening().is_none(),
        "a port alone does nothing"
    );
    r.net_toggle()?;
    let at = r.control.net.listening().unwrap();
    assert!(at.ip().is_loopback(), "{at}");
    assert!(r.status.contains("This computer only"), "{}", r.status);
    assert!(server::host(false).is_loopback() && server::host(true).is_unspecified());
    // Off again, the port is free at once.
    r.net_toggle()?;
    assert!(r.control.net.listening().is_none());
    let mine = UdpSocket::bind(at)?;
    // A port that is taken is said to be, and tried again.
    r.net_change(|s| (s.on, s.port) = (true, at.port()));
    assert!(
        r.control.net.trouble().unwrap().contains("in use"),
        "{:?}",
        r.control.net.trouble()
    );
    drop(mine);
    r.net_change(|_| {});
    assert_eq!(r.control.net.listening(), Some(at));
    // Kept with the settings of the program.
    let kept =
        std::fs::read_to_string(r.control.folder.as_ref().unwrap().join("controllers.json"))?;
    assert!(kept.contains("\"on\": true") && kept.contains("\"everywhere\": false"));
    Ok(())
}

#[test]
fn every_address_that_has_a_value_tells_it() -> Result<()> {
    let (mut r, mut c) = listen(mixer()?)?;
    let mut seen = 0;
    for p in places::all() {
        if matches!(p.kind, Kind::Action(_) | Kind::Gate) {
            continue;
        }
        let address = p.address().replace("/n", "/1").replace(
            "/...",
            match p.parts[0] {
                "command_name" | "command_ready" => "/edit.undo",
                "param" => "/track/1/mixer/volume",
                _ => "/mixer/volume",
            },
        );
        // A name such as /name has no number in it.
        let address = address
            .replace("/1ame", "/name")
            .replace("/1umber", "/number");
        let address = address.replace("/1ext", "/next");
        let all = c.ask(&mut r, &address)?;
        assert_eq!(all.len(), 1, "{address}: {all:?}");
        assert_eq!(all[0].address, address, "{}: {all:?}", p.path);
        seen += 1;
        if p.kind == Kind::Setting {
            for (name, ..) in places::ASPECTS {
                let all = c.ask(&mut r, &format!("{address}/{name}"))?;
                assert_ne!(all[0].address, "/error", "{address}/{name}: {all:?}");
            }
        }
    }
    assert!(seen > 100, "{seen}");
    Ok(())
}

#[test]
fn each_family_of_addresses_does_what_it_says() -> Result<()> {
    let (mut r, mut c) = listen(mixer()?)?;
    r.a.live.desk = Some(vec![]);
    c.send(&mut r, "/transport/play", &[])?;
    assert!(r.play.is_some());
    assert_eq!(c.value(&mut r, "/transport/playing")?, int(1));
    c.send(&mut r, "/transport/stop", &[])?;
    assert!(r.play.is_none());
    c.send(&mut r, "/transport/loop", &[int(1)])?;
    assert!(r.looping);
    c.send(&mut r, "/transport/position", &[float(4.)])?;
    assert_eq!(r.cursor, 96_000);
    assert_eq!(c.value(&mut r, "/transport/position")?, int(4));
    // A button that sends 1 and 0 does it once.
    c.send(&mut r, "/transport/bars", &[int(1)])?;
    let at_bar = r.cursor;
    assert_eq!(at_bar, 192_000);
    let looping = r.control.click;
    c.send(&mut r, "/command/transport.click", &[int(1)])?;
    c.send(&mut r, "/command/transport.click", &[int(0)])?;
    assert_ne!(r.control.click, looping);
    // Tracks by number, by bank and by cursor.
    c.send(&mut r, "/tracks/3/level", &[float(0.25)])?;
    near(at(&r, 2, &Param::Volume), 0.25);
    c.send(&mut r, "/tracks/3/select", &[])?;
    assert_eq!(r.now.track, 2);
    c.send(&mut r, "/track/pan", &[float(1.)])?;
    near(at(&r, 2, &Param::Balance), 1.);
    assert!(matches!(c.value(&mut r, "/track/pan/text")?, Arg::Text(t) if t.contains('R')));
    c.send(&mut r, "/track/name", &[text("Solo voice")])?;
    assert_eq!(r.now.session.tracks[2].lane.name, "Solo voice");
    c.send(&mut r, "/bank/start", &[int(9)])?;
    c.send(&mut r, "/bank/track/2/mute", &[int(1)])?;
    assert!(r.now.session.tracks[9].lane.mute);
    // Buses and the master.
    c.send(&mut r, "/bus/2/level", &[float(0.1)])?;
    let bus = r.now.session.routing.buses[1].id;
    near(
        auto::read(&r.now.session, Owner::Bus(bus), &Param::Volume).unwrap(),
        0.1,
    );
    assert_eq!(c.value(&mut r, "/bus/3/name")?, text("Echo"));
    c.send(&mut r, "/master/level", &[float(0.5)])?;
    assert!((r.now.session.master - 0.75).abs() < 1e-3);
    // The device in focus and its pages.
    let first = r.remote(0).unwrap();
    assert_eq!(c.value(&mut r, "/device/knob/1/name")?, text(&first.name));
    c.send(&mut r, "/device/knob/1", &[float(1.)])?;
    near(r.remote(0).unwrap().value, 1.);
    c.send(&mut r, "/device/next", &[])?;
    assert_ne!(r.control.focus.device, 0);
    // Any setting there is, by its address.
    c.send(&mut r, "/param/track/1/mixer/pan", &[float(0.)])?;
    near(at(&r, 0, &Param::Balance), 0.);
    // Undo, notes and a line at the foot of the window.
    c.send(&mut r, "/history/undo", &[])?;
    assert!(at(&r, 0, &Param::Balance) > 0.);
    c.send(&mut r, "/program/status", &[text("Hello")])?;
    assert_eq!(r.status, "Hello");
    let play = m("/notes/play", &[int(60), float(0.5)]);
    c.hand_over(&r, &osc::write(&play))?;
    let played = r.control_messages();
    let on = LiveMidi::On {
        channel: 0,
        key: 60,
        velocity: 64,
    };
    assert!(played.iter().any(|x| x.1 == on), "{played:?}");
    // Who forgets to let go, and goes, leaves nothing behind.
    r.net_forget(0);
    let off = r.control_messages();
    assert!(
        off.iter()
            .any(|x| matches!(x.1, LiveMidi::Off { key: 60, .. })),
        "{off:?}"
    );
    // What makes no sense is answered with why.
    for (address, args, why) in [
        ("/nothing/here", vec![], "nothing at /nothing/here"),
        ("/track/meter", vec![int(1)], "can only be read"),
        ("/tracks/0/level", vec![], "nothing at"),
        ("/param/track/1/no/such", vec![], "nothing at"),
        ("/track/level", vec![text("loud")], "number"),
        ("/command/no.such", vec![], "nothing at"),
        ("/get", vec![], "takes an address"),
        ("/list", vec![text("track/99")], "There is no track/99"),
        ("/cursor", vec![int(1)], "own or selection"),
    ] {
        c.take();
        c.send(&mut r, address, &args)?;
        let all = c.take();
        let told = matches!(&all[..], [x] if x.address == "/error" && matches!(&x.args[0], Arg::Text(t) if t.contains(why)));
        assert!(told, "{address}: {all:?}");
    }
    // And every word for clients is one that is known.
    for (verb, ..) in VERBS {
        c.take();
        c.send(&mut r, verb, &[text("/track/name")])?;
        let all = c.take();
        let missing =
            |x: &Message| matches!(&x.args[..], [Arg::Text(t)] if t.contains("nothing at"));
        assert!(!all.iter().any(missing), "{verb}: {all:?}");
    }
    Ok(())
}

#[test]
fn a_launcher_and_drum_pads_are_reached() -> Result<()> {
    let mut a = wide()?;
    a.now.session.tracks[0].lane.slots = Some(vec![None; 8]);
    a.now.session.set_slot(0, 1, Some(0))?;
    a.grid_tidy();
    let (mut r, mut c) = listen(a)?;
    r.a.live.desk = Some(vec![]);
    assert_eq!(c.value(&mut r, "/grid/cell/1/2/state")?, text("loaded"));
    assert_eq!(c.value(&mut r, "/grid/cell/1/1/state")?, text("empty"));
    c.send(&mut r, "/grid/cell/1/2/press", &[int(1)])?;
    c.send(&mut r, "/grid/cell/1/2/press", &[int(0)])?;
    r.run(4_800)?;
    assert_eq!(r.live.state(0, 1), launch::Now::Playing);
    assert_eq!(c.value(&mut r, "/grid/cell/1/2/state")?, text("playing"));
    // How far it is can be read, and cannot be moved.
    assert_eq!(c.value(&mut r, "/grid/cell/1/2/turn")?, text("Round 1"));
    assert_eq!(c.value(&mut r, "/grid/column/1/turn")?, text("Round 1"));
    assert_eq!(c.value(&mut r, "/remote/turn")?, text("Round 1"));
    let name = c.value(&mut r, "/grid/cell/1/2/name")?;
    let long = c.value(&mut r, "/remote/clip")?;
    assert_eq!(c.value(&mut r, "/grid/column/1/clip")?, long);
    assert_ne!((name, long), (text(""), text("")));
    let before = r.live.part(0);
    c.send(&mut r, "/grid/cell/1/2/progress", &[float(0.9)])?;
    c.send(&mut r, "/remote/progress", &[float(0.9)])?;
    assert!(r.live.part(0).unwrap() < 0.5 && before.unwrap() < 0.5);
    c.send(&mut r, "/grid/stop", &[])?;
    r.run(200_000)?;
    assert_ne!(r.live.state(0, 1), launch::Now::Playing);
    c.send(&mut r, "/grid/row/2/launch", &[])?;
    r.run(200_000)?;
    assert_eq!(r.live.state(0, 1), launch::Now::Playing);
    r.pause()
}

#[test]
fn bundles_wait_for_their_time_and_come_in_order() -> Result<()> {
    let (mut r, c) = listen(wide()?)?;
    let level = |v: f32| m("/tracks/1/level", &[float(v)]);
    // At once, all of it, the last one last.
    c.bundle(
        &mut r,
        1,
        &[level(0.1), m("/tracks/2/mute", &[int(1)]), level(0.7)],
    )?;
    near(at(&r, 0, &Param::Volume), 0.7);
    assert!(r.now.session.tracks[1].lane.mute);
    // Two that wait, sent in the wrong order.
    let now = SystemTime::now();
    let later = |ms| osc::tag(now + Duration::from_millis(ms));
    c.bundle(&mut r, later(1600), &[level(0.4)])?;
    c.bundle(&mut r, later(1400), &[level(0.2)])?;
    near(at(&r, 0, &Param::Volume), 0.7);
    while SystemTime::now() < now + Duration::from_millis(1410) {
        std::thread::sleep(Duration::from_millis(5));
    }
    r.tick()?;
    let first = at(&r, 0, &Param::Volume);
    if SystemTime::now() < now + Duration::from_millis(1600) {
        near(first, 0.2);
    }
    while SystemTime::now() < now + Duration::from_millis(1610) {
        std::thread::sleep(Duration::from_millis(5));
    }
    r.tick()?;
    near(at(&r, 0, &Param::Volume), 0.4);
    // One whose time has gone is not lost. One for next year is.
    let past = osc::tag(now - Duration::from_secs(5));
    c.bundle(&mut r, past, &[level(0.9)])?;
    near(at(&r, 0, &Param::Volume), 0.9);
    let ignored = r.control.net.counts()[1];
    c.bundle(
        &mut r,
        osc::tag(now + Duration::from_secs(3600)),
        &[level(0.)],
    )?;
    assert_eq!(r.control.net.counts()[1], ignored + 1);
    Ok(())
}

#[test]
fn a_pattern_stands_for_every_address_that_it_fits() -> Result<()> {
    let (mut r, mut c) = listen(mixer()?)?;
    c.send(&mut r, "/bank/track/*/mute", &[int(1)])?;
    let muted = r.now.session.tracks.iter().map(|t| t.lane.mute);
    assert_eq!(muted.filter(|m| *m).count(), 8);
    c.send(&mut r, "/tracks/{2,4}/{level,pan}", &[float(0.125)])?;
    for (i, param, moved) in [
        (1, Param::Volume, true),
        (1, Param::Balance, true),
        (3, Param::Volume, true),
        (2, Param::Volume, false),
        (4, Param::Balance, false),
    ] {
        assert_eq!(
            (at(&r, i, &param) - 0.125).abs() < 1e-3,
            moved,
            "{i} {param:?}"
        );
    }
    let names = c.ask(&mut r, "/bus/[1-2]/name")?;
    assert_eq!(
        names,
        [
            m("/bus/1/name", &[text("Hall")]),
            m("/bus/2/name", &[text("Plate")])
        ]
    );
    let all = c.ask(&mut r, "/param/track/1/mixer/*")?;
    assert!(
        all.iter()
            .any(|x| x.address == "/param/track/1/mixer/volume"),
        "{all:?}"
    );
    // What is done is done once for each, and commands are not done in heaps.
    let before = r.now.id;
    c.take();
    c.send(&mut r, "/command/track.*", &[])?;
    assert_eq!(r.now.id, before);
    assert_eq!(c.take()[0].address, "/error");
    // One that would go on for ever is given up.
    let began = crate::audio::pace::Watch::start();
    let long = format!("/tracks/{}/level", "*?".repeat(200));
    c.send(&mut r, &long, &[float(0.)])?;
    c.send(&mut r, "/param/*/*/*/*/*/*/*/*", &[])?;
    assert!(
        began.elapsed() < Duration::from_secs(3),
        "{:?}",
        began.elapsed()
    );
    Ok(())
}

#[test]
fn clients_are_told_what_they_follow_and_no_more_often_than_they_asked() -> Result<()> {
    let (mut r, mut a) = listen(wide()?)?;
    let mut b = Client::new(&r)?;
    a.send(&mut r, "/subscribe", &[text("/tracks/1/level"), int(200)])?;
    // The value now comes first.
    r.tick()?;
    let first = a.take();
    assert_eq!(first.len(), 1, "{first:?}");
    assert_eq!(first[0].address, "/tracks/1/level");
    b.send(&mut r, "/subscribe", &[text("/tracks/*/mute")])?;
    r.tick()?;
    assert_eq!(b.take().len(), 20);
    // Moved very often for a second.
    let began = Instant::now();
    let mut k = 0;
    while began.elapsed() < Duration::from_millis(1000) {
        k += 1;
        r.param_moved(Owner::Track(0), Param::Volume, (k % 100) as f32 / 100.)?;
        r.tick()?;
        std::thread::sleep(Duration::from_millis(2));
    }
    let long = began.elapsed().as_millis() as usize;
    r.param_moved(Owner::Track(0), Param::Volume, 0.33)?;
    std::thread::sleep(Duration::from_millis(210));
    r.tick()?;
    let told = a.take();
    assert!(
        (3..=long / 200 + 2).contains(&told.len()),
        "{} of {k} in {long}",
        told.len()
    );
    // The last one always comes.
    assert!(matches!(told.last().unwrap().args[0], Arg::Float(v) if (v - 0.33).abs() < 1e-3));
    assert!(b.take().is_empty(), "that is none of its business");
    r.action(Mute(3))?;
    r.tick()?;
    let told = b.take();
    assert_eq!(told, [m("/tracks/4/mute", &[int(1)])]);
    assert!(a.take().is_empty());
    // A track that comes later is followed as well.
    let t = r.now.session.tracks[0].clone();
    r.now.session.tracks.push(t);
    r.a.tidy();
    r.now.id += 1_000_000;
    r.tick()?;
    assert!(b.take().iter().any(|x| x.address == "/tracks/21/mute"));
    // Enough of it.
    b.send(&mut r, "/unsubscribe", &[text("/tracks/*/mute")])?;
    a.send(&mut r, "/unsubscribe", &[])?;
    r.action(Mute(3))?;
    r.param_moved(Owner::Track(0), Param::Volume, 0.9)?;
    std::thread::sleep(Duration::from_millis(210));
    r.tick()?;
    assert!(a.take().is_empty() && b.take().is_empty());
    // No faster than fifty times a second, whatever is asked for.
    a.send(&mut r, "/subscribe", &[text("/tracks/1/level"), int(0)])?;
    r.tick()?;
    a.take();
    let began = Instant::now();
    let mut k = 0;
    while began.elapsed() < Duration::from_millis(400) {
        k += 1;
        r.param_moved(Owner::Track(0), Param::Volume, (k % 90) as f32 / 100.)?;
        r.tick()?;
    }
    let most = began.elapsed().as_millis() as usize / 20 + 2;
    let told = a.take().len();
    assert!(told <= most && told > 1, "{told} of {k}");
    Ok(())
}

#[test]
fn several_clients_look_at_different_tracks_and_come_and_go() -> Result<()> {
    let (mut r, mut a) = listen(wide()?)?;
    let mut b = Client::new(&r)?;
    a.send(&mut r, "/cursor", &[text("own")])?;
    a.send(&mut r, "/track/number", &[int(6)])?;
    assert_eq!(r.now.track, 0);
    a.send(&mut r, "/track/level", &[float(0.)])?;
    b.send(&mut r, "/track/level", &[float(1.)])?;
    near(at(&r, 5, &Param::Volume), 0.);
    near(at(&r, 0, &Param::Volume), 1.);
    assert_eq!(a.value(&mut r, "/track/number")?, int(6));
    assert_eq!(b.value(&mut r, "/track/number")?, int(1));
    a.send(&mut r, "/cursor", &[text("selection")])?;
    assert_eq!(a.value(&mut r, "/track/number")?, int(1));
    b.take();
    b.send(&mut r, "/ping", &[])?;
    assert_eq!(b.take(), [m("/pong", &[])]);
    // Answers of others are not answered, or two would never end.
    b.send(&mut r, "/pong", &[])?;
    b.send(&mut r, "/error", &[text("There is nothing at /pong")])?;
    assert!(b.take().is_empty());
    // Addresses of a track, one for each setting.
    a.take();
    a.send(&mut r, "/list", &[text("track/1")])?;
    let all = a.take();
    let count = auto::list(&r.now.session, Owner::Track(0)).len();
    assert!(all.len() > 10 && all.len() <= count + 1);
    assert_eq!(all.last().unwrap().args, [int(all.len() as i32 - 1)]);
    let Arg::Text(one) = &all[0].args[0] else {
        panic!()
    };
    assert_ne!(a.ask(&mut r, one)?[0].address, "/error");
    // More than there is room for: whoever was silent longest makes way.
    let mut more = vec![];
    for _ in 0..CLIENTS {
        let c = Client::new(&r)?;
        c.send(&mut r, "/ping", &[])?;
        more.push(c);
    }
    assert_eq!(r.control.net.clients.len(), CLIENTS);
    let from = a.socket.local_addr()?;
    assert!(r.control.net.clients.iter().all(|c| c.at != from));
    // Whoever says nothing for a long time is forgotten.
    let old = Instant::now().checked_sub(Duration::from_secs(121));
    if let Some(old) = old {
        r.control.net.clients.iter_mut().for_each(|c| c.heard = old);
        r.tick()?;
        assert!(r.control.net.clients.is_empty());
    }
    Ok(())
}

#[test]
fn garbage_is_ignored_and_counted() -> Result<()> {
    let (mut r, mut c) = listen(wide()?)?;
    let before = r.now.id;
    let fine = osc::write(&m("/tracks/1/level", &[float(0.)]));
    let mut bad: Vec<Vec<u8>> = vec![
        vec![],
        vec![0],
        b"/tracks/1/level".to_vec(),
        b"tracks\0\0,\0\0\0".to_vec(),
        b"#bundle\0".to_vec(),
        [&b"#bundle\0\0\0\0\0\0\0\0\x01"[..], &[255, 255, 255, 255]].concat(),
        // Said to be longer than it is, or shorter.
        fine[..fine.len() - 1].to_vec(),
        fine[..fine.len() - 4].to_vec(),
        [&fine[..], &[0; 4]].concat(),
        // Larger than any packet that is read.
        vec![b'/'; osc::PACKET + 1],
        vec![0; 60_000],
    ];
    // Noise that is the same every time.
    let mut seed = 1u64;
    for n in 0..150 {
        let noise = (0..n * 3 + 1).map(|_| {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 56) as u8
        });
        bad.push(noise.collect());
    }
    let n = bad.len() as u64;
    for b in bad {
        c.raw(&mut r, &b)?;
    }
    assert_eq!(r.control.net.counts(), [0, n, 0]);
    assert!(r.now.id == before && r.control.net.clients.is_empty() && c.take().is_empty());
    // Whole messages with strange things in them.
    let odd = [
        m("/tracks/1/level", &[float(f32::NAN)]),
        m("/tracks/1/level", &[float(f32::INFINITY)]),
        m("/tracks/1/level", &[Arg::Double(-1e300)]),
        m("/tracks/99999999999999999999/level", &[float(1.)]),
        m("/transport/position", &[Arg::Double(1e300)]),
        m("/transport/position", &[int(-5)]),
        m("/transport/tempo", &[Arg::Long(i64::MIN)]),
        m("/bank/size", &[int(1_000_000)]),
        m("/bank/move", &[int(i32::MIN)]),
        m("/grid/move", &[int(i32::MAX), int(i32::MIN)]),
        m("/notes/play", &[int(4000), int(9)]),
        m("/notes/control", &[int(-1), Arg::Nil]),
        m("/track/name", &[Arg::Blob(vec![1; 300])]),
        m("/track/name", &[text(&"x".repeat(4000))]),
        m("/subscribe", &[text("/*/*/*"), float(-1e30)]),
        m("/get", &[text("")]),
        m("/", &[]),
        m("/////", &[]),
        m("/param/track/1/", &[]),
    ];
    for x in &odd {
        c.raw(&mut r, &osc::write(x))?;
    }
    assert!(r.now.session.tracks[0].lane.volume.is_finite());
    let name = r.now.session.tracks[0].lane.name.len();
    assert!(name <= 200, "{name}");
    assert_eq!(r.now.session.tracks.len(), 20);
    c.take();
    c.send(&mut r, "/ping", &[])?;
    assert!(c.take().contains(&m("/pong", &[])));
    Ok(())
}

#[test]
fn nothing_that_comes_in_touches_files_or_starts_programs() -> Result<()> {
    let (mut r, mut c) = listen(wide()?)?;
    let all = commands::registry();
    let (yes, no): (Vec<_>, Vec<_>) = all.list.iter().partition(|x| allowed(&x.id));
    // Those of use on a stage.
    for id in [
        "edit.undo",
        "track.next",
        "track.duplicate",
        "launcher.next",
        "transport.click",
        "tempo.up",
        "clips.loop",
        "clips.link",
        "launcher.link",
        "launcher.mark",
        "launcher.best",
        "launcher.takes",
        "launcher.set.rounds",
        "launcher.set.then-play",
        "launcher.automation",
        "launcher.alone",
        "launcher.pattern",
        "launcher.same",
        "clips.pattern",
        "clips.same",
        "notes.pattern",
        "notes.same",
        "notes.next-clip",
        "lanes.back-all",
        "lanes.write",
        "lanes.read",
        "lanes.carry",
        "lanes.show-setting",
        "events.split",
        "events.quantize",
        "modulator.around",
        "modulator.keys-line",
        "modulator.numbers",
        "modulator.keys-split",
        "modulator.keys-octaves",
        "shape.edit",
        "table.edit",
        "board.up",
        "board.line",
        "board.remove",
        "stem.drums",
        "stem.select",
        "stem.solo",
        "stem.mute",
        "stem.trim-down",
        "view.stems",
        "spread.up",
        "spread.reseed",
        "rows.toggle",
        "rows.write",
        "source.choose",
        "source.place",
        "source.listeners",
        "midi.split",
        "midi.whole",
    ] {
        assert!(allowed(id), "{id}");
    }
    assert!(allowed("edit.undo") && allowed("track.duplicate") && yes.len() > 60);
    // The row of devices is worked by whoever sits here, as the list beside it.
    let row: Vec<_> = all.list.iter().filter(|x| x.id.starts_with("row.")).collect();
    assert!(row.len() > 20 && row.iter().all(|x| !allowed(&x.id)));
    for id in [
        "cue.late",
        "midi.heard",
        "file.new",
        "file.save",
        "file.save-as",
        "file.open",
        "project.close",
        "project.collect",
        "project.rate-up",
        "project.rate-down",
        "project.recent",
        "network.toggle",
        "controllers.reload",
        "track.bounce",
        "focus.raise",
        "focus.next",
        "inspector.open",
        "spread.type",
        "values.centre",
        "mixer.open",
        "view.theme",
        "view.scale-up",
        "view.scale-auto",
        "go.display",
        "control.learn-last",
        "go.network",
        "go.controllers",
        "launcher.comment",
        "nest.value-layers",
        "nest.pad-effects",
        "preset.next",
        "preset.replace",
        "browse.use",
        "browse.all",
        "browse.delete",
        "browse.inside",
        "start.inside",
        "browser.popup",
        "plugin.reload",
        "engine.reset",
        "go.audio",
        "display.save",
        "bounce.in-place",
        "master.record",
        "master.holds",
        "patch.load",
        "patch.save",
        "audio.waves",
        "help.write-manual",
        "help.speak",
        "project.reopen-all",
        "sync.session",
        "sync.together",
        "sync.lead",
        "sync.follow",
        "sync.send",
        "go.sync",
        "go.sync-midi",
        "clips.export",
        "go.files-out",
        "out.copy",
        "out.show",
        "out.tracks",
        "out.loop",
        "out.take",
        "out.slice",
        "out.preset",
        "out.made",
        "out.audio",
        "out.notes",
        "out.names",
        "out.folder",
        "out.empty",
        "out.cancel",
        "clips.export-track",
        "lanes.device",
        "events.bounce",
        "shape.save",
        "shape.choose",
        "table.save",
        "table.choose",
        "bench.formula",
        "bench.cut",
        "bench.new",
        "bench.use",
        "bench.save",
        "bench.up",
        "board.save",
        "board.add",
        "board.pictures",
        "board.sort",
        "board.sort-back",
        "preset.save-curve",
        "plugin.look",
        "plugin.look-at-start",
        "plugin.format",
        "plugin.exchange",
        "source.hear",
        "plugin.add-folder",
        "plugin.bring-back",
        "plugin.presets",
        "plugin.send-message",
        "plugin.menu",
        "plugin.parameter-menu",
        "stems.split",
        "stems.cancel",
        "file.export-types",
        "go.start",
        "go.templates",
        "track.new",
        "track.new-instrument",
        "track.new-plain",
        "track.save-default",
        "stock.use",
        "stock.discard",
        "stock.empty",
        "stock.save",
        "start.use",
        "start.remove",
        "start.folder",
        "start.add-folder",
    ] {
        assert!(!allowed(id), "{id}");
    }
    // Words that have to do with files or the settings of the program.
    let words = [
        "file",
        "folder on disk",
        "export",
        "import",
        "save",
        "open project",
        "disk",
        "preset",
        "template",
        "snapshot",
        "backup",
        "plug-in",
        "quit",
        "comment",
        "browser",
        "script",
        "network",
    ];
    for x in &yes {
        let says = format!("{} {}", x.name, x.about).to_lowercase();
        let bad = words.iter().find(|w| says.contains(**w));
        // Those only show a page, and this one says that it stays out of files.
        if x.id.starts_with("go.") || x.id == "transport.click" {
            continue;
        }
        assert!(
            bad.is_none(),
            "{} is allowed, and it says {bad:?}: {says}",
            x.id
        );
    }
    // Each of the others is refused, and nothing happens.
    let (before, tabs, status) = (r.now.id, r.tab_count(), r.status.clone());
    for x in &no {
        c.take();
        c.send(&mut r, &format!("/command/{}", x.id), &[])?;
        let told = c.take();
        let refused = |x: &Message| matches!(&x.args[0], Arg::Text(t) if t.contains("cannot be run from the network"));
        assert!(told.len() == 1 && refused(&told[0]), "{}: {told:?}", x.id);
    }
    assert_eq!(
        (r.now.id, r.tab_count(), r.job.is_some()),
        (before, tabs, false)
    );
    assert_eq!(r.status, status);
    Ok(())
}

/// All of the start page, templates, defaults, other projects and exports, down
/// to the last command, so that one that is added there is asked about here.
#[test]
fn every_command_about_projects_templates_and_exports_is_refused() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().canonicalize()?;
    let (mut r, mut c) = listen(wide()?)?;
    r.shelf.root = Some(root.clone());
    let kinds = [
        "Files",
        "Projects",
        "Library",
        "Start page",
        "Templates page",
        "Browser",
        "Presets",
        "Bounce",
    ];
    let starts = [
        "file.",
        "project.",
        "start.",
        "stock.",
        "browse.",
        "preset.",
        "bounce.",
        "master.",
        "track.new",
        "track.save",
        "go.start",
        "go.templates",
    ];
    let all = commands::registry().list.iter().filter(|x| {
        kinds.contains(&x.category) || starts.iter().any(|s| x.id.starts_with(s))
    });
    let all: Vec<_> = all.collect();
    // Each of these beginnings stands for something.
    for s in starts {
        assert!(all.iter().any(|x| x.id.starts_with(s)), "{s}");
    }
    let files = || -> Result<Vec<PathBuf>> {
        let mut out = vec![];
        let mut open = vec![root.clone()];
        while let Some(d) = open.pop() {
            for e in std::fs::read_dir(d)? {
                let path = e?.path();
                if path.is_dir() {
                    open.push(path.clone());
                }
                out.push(path);
            }
        }
        out.sort();
        Ok(out)
    };
    let before = (files()?, r.now.id, r.tab_count(), r.undo.len());
    let pages = (r.front.open, r.stock.open, r.mastering_busy());
    for x in &all {
        assert!(!allowed(&x.id), "{}", x.id);
        c.take();
        c.send(&mut r, &format!("/command/{}", x.id), &[])?;
        let told = c.take();
        let refused = |m: &Message| {
            matches!(&m.args[0], Arg::Text(t) if t.contains("cannot be run from the network"))
        };
        assert!(told.len() == 1 && refused(&told[0]), "{}: {told:?}", x.id);
        assert!(r.a.desk.dialog.is_none() && r.a.desk.entry.is_none(), "{}", x.id);
    }
    assert_eq!(before, (files()?, r.now.id, r.tab_count(), r.undo.len()));
    assert_eq!(pages, (r.front.open, r.stock.open, r.mastering_busy()));
    Ok(())
}
/// Tracks can be put into a folder from the network, but the default for new
/// folders is a file of the user, which is not read for that.
#[test]
fn defaults_are_not_loaded_for_the_network() -> Result<()> {
    use crate::session::catalog::{shelf::keep_usual, usual::Kind};
    let dir = tempfile::tempdir()?;
    let (mut r, c) = listen(wide()?)?;
    r.shelf.root = Some(dir.path().canonicalize()?);
    let templates = r.template_dir().context("No folder for templates")?;
    let mut like = r.now.session.clone();
    like.tracks.truncate(1);
    like.fold_tracks(&[0], "Mine")?;
    keep_usual(&templates, Kind::Folder, &like, &Default::default())?;
    assert!(r.usual_piece(Kind::Folder)?.is_some());
    let tracks = r.now.session.tracks.len();
    c.send(&mut r, "/command/track.group", &[])?;
    assert_eq!(r.now.session.folders.len(), 1);
    assert_eq!(r.now.session.tracks.len(), tracks);
    // Whoever sits here has it as before.
    r.action(Undo)?;
    r.group_tracks()?;
    assert_eq!(r.now.session.tracks.len(), tracks + 1);
    Ok(())
}

/// Every command of the histograms, the step rows and the strum patterns is one
/// that may come in or one that may not. Those that may open no dialog, start no
/// job, and are done with the step or the notes that are chosen here.
#[test]
fn every_command_of_the_note_tools_is_allowed_or_refused_on_purpose() -> Result<()> {
    const REFUSED: [&str; 5] = [
        // These ask for a number in a dialog.
        "spread.type",
        "values.centre",
        "values.spread",
        "values.chaos",
        // How the inspector looks is a setting of the program.
        "values.histograms",
    ];
    let mut a = wide()?;
    let seq = session::Sequence::new(120, 2);
    let t = session::sequence_track("Notes".into(), seq, session::Voice::Saw, 0, &[])?;
    a.now.session.tracks[0] = t;
    a.now.track = 0;
    a.midi_effects_for_test([session::notefx::Kind::Rows])?;
    let (mut r, mut c) = listen(a)?;
    let all = commands::registry().list.iter();
    let new = |id: &str| ["spread.", "values.", "rows."].iter().any(|f| id.starts_with(f));
    let all: Vec<_> = all.filter(|x| new(&x.id)).collect();
    assert!(all.len() >= 35, "{}", all.len());
    for x in all {
        let may = allowed(&x.id);
        assert_eq!(may, !REFUSED.contains(&&*x.id), "{}", x.id);
        r.perform(commands::index("rows.open"))?;
        let tabs = r.tab_count();
        c.take();
        c.send(&mut r, &format!("/command/{}", x.id), &[])?;
        let refused = |m: &Message| matches!(m.args.first(), Some(Arg::Text(t)) if t.contains("cannot be run from the network"));
        let told = c.take();
        assert_eq!(told.iter().any(refused), !may, "{}: {told:?}", x.id);
        assert!(!r.typing() && r.browser.form.is_none(), "{} asks for something", x.id);
        assert!(r.job.is_none() && r.tab_count() == tabs, "{}", x.id);
    }
    Ok(())
}

/// All of the commands for tools, stretching, operators, event curves, relative
/// curves, automation clips, fingers and pens, one by one: what a message may
/// run, and what it may not.
#[test]
fn every_command_for_tools_curves_and_fingers_was_decided_on() {
    let families = [
        "Tools",
        "Select",
        "Layers",
        "Views",
        "Snapping",
        "Touch and pen",
        "Stretch modes",
        "Stretch page",
        "Arrangement: marked time",
        "Arrangement: select alike",
        "Arrangement: events in clips",
        "Notes: select alike",
        "Notes: layers",
        "Notes and events: curves",
        "Events: choose alike",
        "Events: chance and repeats",
        "Events: curves for settings",
        "Event curves: ",
        "Automation lanes: clips",
        "Automation clips: ",
    ];
    // Others joined a kind that was there before.
    let single = [
        "automation.kind",
        "automation.flatten",
        "lanes.flatten",
        "lanes.kind",
        "lanes.kind-back",
        "lanes.kind-offset",
        "lanes.kind-own",
        "lanes.kind-scale",
        "lanes.relative",
        "lanes.write-here",
        "lanes.rule",
        "lanes.rule-back",
        "lanes.rule-project",
        "lanes.rule-follow",
        "lanes.rule-stay",
        "lanes.rule-lock",
        "lanes.tool-knife",
    ];
    let new = |c: &&commands::Command| {
        families.iter().any(|f| c.category.starts_with(f)) || single.contains(&&*c.id)
    };
    let all: Vec<_> = commands::registry().list.iter().filter(new).collect();
    let mut no: Vec<&str> = all.iter().map(|c| &*c.id).filter(|id| !allowed(id)).collect();
    // Stretching and the page for it work on files of audio, as the editor for
    // audio clips does, and what a finger or a pen does is a setting of the
    // program.
    no.retain(|id| !id.starts_with("stretch.") && !id.starts_with("keys."));
    no.sort_unstable();
    let known = [
        // A library on disk.
        "blocks.load",
        // They ask for a text.
        "blocks.name",
        "blocks.save",
        // Everything about writing is refused by its name.
        "clips.write-out",
        // It takes the next thing that is touched here.
        "curves.learn",
        "events.write-out",
        "events.write-stretch",
        "go.keys",
        "go.touch",
        "lanes.write-here",
        "range.repeat",
        "touch.keys",
        "touch.mode",
        "touch.ring",
    ];
    assert_eq!(no, known);
    assert!(!all.iter().any(|c| c.id.starts_with("stretch.") && allowed(&c.id)));
    assert!(!all.iter().any(|c| c.id.starts_with("keys.") && allowed(&c.id)));
    assert!(all.len() > 200, "{}", all.len());
}

#[test]
fn a_script_talks_to_the_addresses_it_may() -> Result<()> {
    let far = UdpSocket::bind(("127.0.0.1", 0))?;
    far.set_read_timeout(Some(Duration::from_secs(5)))?;
    let other = UdpSocket::bind(("127.0.0.1", 0))?;
    other.set_nonblocking(true)?;
    let to = far.local_addr()?;
    let code = format!(
        "button a note 1\nbutton b note 2\nbutton c note 3\nlight l note 9\nlet x = 0\nshow l = x\n\
         on a pressed(v)\nosc(1, \"/pads/one\", 7, 0.5, \"hey\", on)\nend\n\
         on b pressed(v)\nosc(\"{to}\", \"/pads/two\")\nend\n\
         on c pressed(v)\nosc(\"{}\", \"/pads/no\")\nend\n\
         on osc \"/tablet/*\" (address, values)\nx = values[1]\nlog(address)\nend",
        other.local_addr()?
    );
    let mut r = own(Studio::new(None)?, &code)?;
    let press = |r: &mut Rig, key: u8| r.send(&[0x90, key, 1, 0x80, key, 0]);
    // Nowhere, until the page allows an address. The server may stay off.
    press(&mut r, 1)?;
    assert!(r.control.stations.list[0].faults[0]
        .0
        .text
        .contains("not allowed"));
    r.station_change(0, |s| s.allowed = vec![to.to_string()])?;
    r.control.stations.list[0].faults.clear();
    let mut buf = [0; 512];
    press(&mut r, 1)?;
    let n = far.recv(&mut buf)?;
    let got = osc::read(&buf[..n]).unwrap();
    assert_eq!(
        got[0].1,
        m("/pads/one", &[int(7), float(0.5), text("hey"), int(1)])
    );
    press(&mut r, 2)?;
    let n = far.recv(&mut buf)?;
    assert_eq!(osc::read(&buf[..n]).unwrap()[0].1.address, "/pads/two");
    press(&mut r, 3)?;
    assert!(r.control.stations.list[0].faults[0]
        .0
        .text
        .contains("not allowed"));
    assert!(other.recv(&mut buf).is_err());
    // And back, once the program listens.
    r.net_change(|s| (s.on, s.port) = (true, 0));
    let c = Client {
        socket: far,
        to: r.control.net.listening().unwrap(),
        got: vec![],
    };
    r.back();
    c.send(&mut r, "/tablet/fader", &[int(55)])?;
    r.tick()?;
    assert!(r.back().windows(3).any(|w| w == [0x90, 9, 55]));
    // Whatever the script has no use for goes where it always goes.
    c.send(&mut r, "/tracks/1/level", &[float(0.5)])?;
    near(at(&r, 0, &Param::Volume), 0.5);
    r.station_change(0, |s| s.allowed.clear())?;
    r.tick()?;
    r.back();
    c.send(&mut r, "/tablet/fader", &[int(77)])?;
    r.tick()?;
    assert!(
        !r.back().windows(3).any(|w| w == [0x90, 9, 77]),
        "it is not allowed any more"
    );
    Ok(())
}

/// Both are off until somebody turns them on, and neither takes a port of the
/// other, whatever is typed or stands in a file.
#[test]
fn network_control_and_the_clock_of_a_session_keep_out_of_each_others_way() -> Result<()> {
    use crate::studio::{commands::index, shell_tests::key, sync::PORTS};
    use anyhow::Context as _;
    let mut a = Studio::new(None)?;
    let first = Setup::default();
    assert!(!first.on && !first.everywhere && !host::clock(first.port));
    assert!(!a.control.net.set.on && a.sync_mark().is_none());
    let typed = |a: &mut Studio, text: &str| -> Result<u16> {
        a.perform(index("go.network"))?;
        a.refresh_tools(740.);
        let k = a.panel.tools.iter().position(|t| t.label == "Port");
        a.adjust(k.context("no port")?, 1)?;
        assert!(a.typing());
        key(a, "Ctrl+A")?;
        a.type_text(text)?;
        let _ = key(a, "Enter");
        if a.typing() {
            key(a, "Esc")?;
        }
        Ok(a.control.net.set.port)
    };
    for port in PORTS {
        let file = Setup {
            port,
            ..Setup::default()
        };
        assert_eq!(file.sane().port, host::PORT);
        assert_eq!(
            typed(&mut a, &port.to_string())?,
            host::PORT,
            "{}",
            a.status
        );
    }
    for port in [PORTS.start - 1, PORTS.end] {
        assert_eq!(typed(&mut a, &port.to_string())?, port, "{}", a.status);
    }
    assert!(!a.control.net.set.on);
    Ok(())
}

/// Remote pages, steps, markers, clips and the rest that came later: what a
/// script reaches is within reach here too, by the same rules.
#[test]
fn pages_steps_and_clips_are_reached_from_the_network() -> Result<()> {
    use crate::session::control::{Page, Slot};
    for id in [
        "remote.next-page",
        "remote.next-level",
        "remote.previous-level",
    ] {
        assert!(allowed(id), "{id}");
    }
    // What is made on the Remotes page is made by whoever sits there.
    let there = commands::registry().list.iter();
    let there: Vec<_> = there.filter(|c| c.category == remote::SHEET).collect();
    assert!(there.len() >= 15);
    for c in there {
        assert!(!allowed(&c.id), "{}", c.id);
    }
    let mut a = Studio::new(None)?;
    a.now.session.use_phrases_everywhere()?;
    let notes = a.now.session.tracks.iter();
    let i = notes
        .clone()
        .position(|t| t.lane.sequence.is_some())
        .unwrap();
    (a.now.track, a.now.clip) = (i, 0);
    let mut p = Page {
        name: "Blend".into(),
        tags: vec!["mix".into()],
        ..Default::default()
    };
    p.slots[0] = Some(Slot::new(Param::Volume));
    a.now.session.tracks[i].lane.strands.remotes.0 = vec![p];
    a.tidy();
    let (mut r, mut c) = listen(a)?;
    let troubles = |all: &[Message]| all.iter().any(|x| x.address == "/error");

    c.send(&mut r, "/track/find_page", &[text("mix")])?;
    assert_eq!(c.value(&mut r, "/remote/page_name")?, text("Blend"));
    c.send(&mut r, "/remote/knob/1", &[float(0.25)])?;
    near(at(&r, i, &Param::Volume), 0.25);

    c.send(&mut r, "/steps/key", &[int(1)])?;
    c.send(&mut r, "/steps/cell/2/1/velocity", &[float(1.)])?;
    assert_eq!(c.value(&mut r, "/steps/cell/2/1/state")?, text("start"));
    let row = c.ask(&mut r, "/steps/cell/*/1/state")?;
    assert_eq!(row.len(), 8);
    c.send(&mut r, "/steps/cell/2/1/on", &[int(0)])?;
    assert_eq!(c.value(&mut r, "/steps/cell/2/1/state")?, text("empty"));

    c.send(&mut r, "/markers/add", &[text("Verse")])?;
    assert_eq!(
        r.now
            .session
            .cues
            .iter()
            .filter(|f| f.name == "Verse")
            .count(),
        1
    );
    c.send(&mut r, "/key/scale", &[text("Minor")])?;
    assert_eq!(c.value(&mut r, "/key/scale")?, text("natural minor"));
    c.send(
        &mut r,
        "/automation/setting",
        &[text(&format!("track/{}/mixer/volume", i + 1))],
    )?;
    c.send(&mut r, "/automation/add", &[float(2.), float(0.5)])?;
    assert_eq!(
        auto::points(&r.now.session, Owner::Track(i), &Param::Volume)
            .unwrap()
            .len(),
        1
    );
    c.send(&mut r, "/modulators/add", &[text("Random")])?;
    c.send(&mut r, "/user/knob/2", &[float(0.5)])?;
    assert_eq!(c.value(&mut r, "/user/text/2")?, text("50%"));
    c.send(&mut r, "/program/message", &[text("Hello")])?;
    assert_eq!(r.notice(), Some("Hello"));

    // What is counted is changed one by one, and what is only read stays.
    let clips = r.now.session.tracks[i].lane.clips.len();
    c.take();
    c.send(&mut r, "/clips/*/delete", &[])?;
    assert!(troubles(&c.take()));
    assert_eq!(r.now.session.tracks[i].lane.clips.len(), clips);
    for (address, v) in [
        ("/clips/1/start", int(3)),
        ("/steps/count", int(3)),
        ("/remote/owner", text("Me")),
    ] {
        c.send(&mut r, address, &[v])?;
        assert!(troubles(&c.take()), "{address}");
    }
    c.send(&mut r, "/clips/1/delete", &[])?;
    assert_eq!(
        r.now.session.tracks[i].lane.clips.len(),
        clips.saturating_sub(1).max(1)
    );
    // Pages for a kind of device are a file of this computer.
    r.view_show(remote::Level::Kind)?;
    c.take();
    c.send(&mut r, "/command/remote.take", &[])?;
    assert!(troubles(&c.take()));
    Ok(())
}

#[path = "editor_tests.rs"]
mod editor_tests;
#[path = "gear_tests.rs"]
mod gear;

/// What goes by the focus of a page is for whoever sees it: the canvas of a
/// patch and the knobs in the list of devices.
#[test]
fn walks_along_pictures_stay_out_of_reach_of_the_network() {
    let all = &commands::registry().list;
    for (start, least) in [("patch.follow-cable", 1), ("tree.knob-", 6)] {
        let own: Vec<_> = all.iter().filter(|c| c.id.starts_with(start)).collect();
        assert!(own.len() >= least, "{start}");
        for c in own {
            assert!(!allowed(&c.id), "{}", c.id);
        }
    }
}
