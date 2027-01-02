// SPDX-License-Identifier: GPL-3.0-or-later
//! The thread that waits for packets. It reads them, counts those that are
//! none, and hands over the rest with the moment they came. It never waits for
//! the program: when that falls behind, packets are left out and counted.
use super::osc::{self, Message};
use crate::lang::Context;
use anyhow::Result;
use std::{
    io::ErrorKind,
    net::{Ipv4Addr, SocketAddr, UdpSocket},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
        mpsc::{sync_channel, Receiver},
        Arc,
    },
    time::{Duration, Instant},
};

/// Packets that wait for the program.
const WAITING: usize = 1024;

pub struct Packet {
    pub from: SocketAddr,
    pub at: Instant,
    pub messages: Vec<(u64, Message)>,
}
#[derive(Default)]
pub struct Counts {
    pub taken: AtomicU64,
    /// Malformed or too large.
    pub ignored: AtomicU64,
    /// Fine, but there was no room.
    pub lost: AtomicU64,
}
pub struct Server {
    socket: UdpSocket,
    pub at: SocketAddr,
    pub packets: Receiver<Packet>,
    pub counts: Arc<Counts>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}
/// Which way packets may come from: this computer alone, unless `everywhere`.
pub fn host(everywhere: bool) -> Ipv4Addr {
    match everywhere {
        true => Ipv4Addr::UNSPECIFIED,
        false => Ipv4Addr::LOCALHOST,
    }
}
impl Server {
    pub fn start(port: u16, everywhere: bool) -> Result<Self> {
        let socket = UdpSocket::bind((host(everywhere), port))
            .with_context(|| told!("Port {port} is in use or not allowed", port))?;
        // Long enough to rest, and short enough to end soon.
        socket.set_read_timeout(Some(Duration::from_millis(50)))?;
        let at = socket.local_addr()?;
        let (tx, packets) = sync_channel(WAITING);
        let counts = Arc::new(Counts::default());
        let stop = Arc::new(AtomicBool::new(false));
        let (ear, tally, quit) = (socket.try_clone()?, counts.clone(), stop.clone());
        let thread = std::thread::Builder::new().name("network-control".into());
        let thread = thread.spawn(move || {
            // One byte more than is read, to know a packet that is too large.
            let mut buf = vec![0; osc::PACKET + 1];
            while !quit.load(Relaxed) {
                let (n, from) = match ear.recv_from(&mut buf) {
                    Ok(x) => x,
                    Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                        continue;
                    }
                    // A client that has gone may be told of here.
                    Err(_) => {
                        std::thread::sleep(Duration::from_millis(1));
                        continue;
                    }
                };
                let at = Instant::now();
                let Some(messages) = osc::read(&buf[..n]) else {
                    tally.ignored.fetch_add(1, Relaxed);
                    continue;
                };
                let sent = tx.try_send(Packet { from, at, messages });
                let count = if sent.is_ok() {
                    &tally.taken
                } else {
                    &tally.lost
                };
                count.fetch_add(1, Relaxed);
            }
        })?;
        Ok(Self {
            socket,
            at,
            packets,
            counts,
            stop,
            thread: Some(thread),
        })
    }
    pub fn send(&self, to: SocketAddr, bytes: &[u8]) {
        // Nobody may be there any more, which is no fault of anyone here.
        let _ = self.socket.send_to(bytes, to);
    }
}
impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}
