// SPDX-License-Identifier: GPL-3.0-or-later
//! Hands the connections of a new guest to a process that is already running.
//! Only the system can move an open descriptor into another process; it goes
//! along with a few bytes on a socket.
use super::*;
use std::{ffi::c_void, os::fd::FromRawFd};

/// Two connections: one for blocks and one for everything else.
const COUNT: usize = 2;

#[repr(C)]
struct Piece {
    base: *mut c_void,
    size: usize,
}
#[repr(C)]
struct Message {
    name: *mut c_void,
    name_size: u32,
    pieces: *mut Piece,
    piece_count: usize,
    control: *mut Control,
    control_size: usize,
    flags: i32,
}
/// A header with its descriptors, padded to whole words as the system wants it.
#[repr(C)]
struct Control {
    size: usize,
    level: i32,
    kind: i32,
    fds: [i32; COUNT],
}
const SOCKET_LEVEL: i32 = 1;
const RIGHTS: i32 = 1;
/// Closed again when a child of this process starts another program.
const CLOSE_ON_EXEC: i32 = 0x4000_0000;
extern "C" {
    fn sendmsg(fd: i32, message: *const Message, flags: i32) -> isize;
    fn recvmsg(fd: i32, message: *mut Message, flags: i32) -> isize;
}
const _: () = assert!(size_of::<Control>().is_multiple_of(size_of::<usize>()));

fn message(piece: &mut Piece, control: &mut Control) -> Message {
    Message {
        name: std::ptr::null_mut(),
        name_size: 0,
        pieces: piece,
        piece_count: 1,
        control,
        control_size: size_of::<Control>(),
        flags: 0,
    }
}
/// Sends the number of a guest with its connections.
pub fn send(door: &UnixStream, who: u64, ends: [&UnixStream; COUNT]) -> std::io::Result<()> {
    let mut data = who.to_ne_bytes();
    let mut piece = Piece {
        base: data.as_mut_ptr().cast(),
        size: data.len(),
    };
    let mut control = Control {
        size: size_of::<Control>(),
        level: SOCKET_LEVEL,
        kind: RIGHTS,
        fds: ends.map(|e| e.as_raw_fd()),
    };
    let message = message(&mut piece, &mut control);
    // SAFETY: everything that the message points at lives until the call ends.
    match unsafe { sendmsg(door.as_raw_fd(), &message, 0) } {
        8 => Ok(()),
        _ => Err(std::io::Error::last_os_error()),
    }
}
/// The next guest, or None once nobody is at the door any more.
pub fn receive(door: &UnixStream) -> Option<(u64, [UnixStream; COUNT])> {
    let mut data = [0u8; 8];
    let mut piece = Piece {
        base: data.as_mut_ptr().cast(),
        size: data.len(),
    };
    let mut control = Control {
        size: 0,
        level: 0,
        kind: 0,
        fds: [-1; COUNT],
    };
    let mut message = message(&mut piece, &mut control);
    // SAFETY: as above, and the system writes within the sizes given.
    let got = unsafe { recvmsg(door.as_raw_fd(), &mut message, CLOSE_ON_EXEC) };
    let whole = got == 8 && control.size == size_of::<Control>() && control.kind == RIGHTS;
    // SAFETY: the system has just made these descriptors for this process.
    whole.then(|| {
        let ends = control.fds.map(|fd| unsafe { UnixStream::from_raw_fd(fd) });
        (u64::from_ne_bytes(data), ends)
    })
}

#[cfg(test)]
#[test]
fn connections_arrive_open_and_with_their_number() {
    let (door, inside) = UnixStream::pair().unwrap();
    let ((mut a, b), (mut c, d)) = (UnixStream::pair().unwrap(), UnixStream::pair().unwrap());
    send(&door, 77, [&b, &d]).unwrap();
    drop((b, d));
    let (who, [mut b, mut d]) = receive(&inside).unwrap();
    assert_eq!(who, 77);
    a.write_all(b"one").unwrap();
    c.write_all(b"two").unwrap();
    let mut data = [0; 3];
    b.read_exact(&mut data).unwrap();
    assert_eq!(&data, b"one");
    d.read_exact(&mut data).unwrap();
    assert_eq!(&data, b"two");
    drop(door);
    assert!(receive(&inside).is_none());
}
