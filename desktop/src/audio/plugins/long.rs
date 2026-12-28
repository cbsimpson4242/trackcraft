// SPDX-License-Identifier: GPL-3.0-or-later
//! Exclusive messages on their way to and from plugins.
//!
//! They can be of any size, so each block has one buffer that is made ahead and
//! takes what fits. Nothing is allocated for them on the thread that mixes. A
//! message is whole, from its first byte 0xF0 to its last byte 0xF7. What is too
//! long, or too much for one block, is left out and counted.
use super::*;

/// Longest message, with its first and last byte.
pub const LONGEST: usize = 64 << 10;
/// Bytes and messages that one block may bring, each way.
pub const ROOM: usize = 64 << 10;
pub const MOST: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Piece {
    at: u16,
    from: u32,
    size: u32,
}
/// The messages of one block, in time order.
#[derive(Debug)]
pub struct Long {
    list: Vec<Piece>,
    bytes: Vec<u8>,
    /// Left out since this was last cleared.
    pub dropped: u32,
}
impl Default for Long {
    fn default() -> Self {
        Self {
            list: Vec::with_capacity(MOST),
            bytes: Vec::with_capacity(ROOM),
            dropped: 0,
        }
    }
}
/// Whether this is one whole message.
pub fn whole(data: &[u8]) -> bool {
    let inside = data.len() >= 2 && data[0] == 0xf0 && data[data.len() - 1] == 0xf7;
    inside && data[1..data.len() - 1].iter().all(|b| *b < 0x80)
}
impl Long {
    /// Has no room, and stands in for a list that is taken out.
    pub fn none() -> Self {
        Self {
            list: vec![],
            bytes: vec![],
            dropped: 0,
        }
    }
    pub fn is_empty(&self) -> bool {
        self.list.is_empty() && self.dropped == 0
    }
    pub fn clear(&mut self) {
        self.list.clear();
        self.bytes.clear();
        self.dropped = 0;
    }
    /// Keeps a message, or counts it as dropped.
    pub fn push(&mut self, at: u16, data: &[u8]) -> bool {
        let fits = data.len() <= LONGEST
            && self.bytes.len() + data.len() <= ROOM
            && self.list.len() < MOST
            && whole(data);
        if !fits {
            self.dropped += 1;
            return false;
        }
        let piece = Piece {
            at,
            from: self.bytes.len() as u32,
            size: data.len() as u32,
        };
        self.bytes.extend_from_slice(data);
        self.list.push(piece);
        helper::in_order(&mut self.list, |p| p.at);
        true
    }
    pub fn iter(&self) -> impl Iterator<Item = (u16, &[u8])> {
        let part = |p: &Piece| &self.bytes[p.from as usize..][..p.size as usize];
        self.list.iter().map(move |p| (p.at, part(p)))
    }
    /// Adds those of another list, all of them at `at` if that is given.
    pub fn add(&mut self, other: &Self, at: Option<u16>) {
        for (own, data) in other.iter() {
            self.push(at.unwrap_or(own), data);
        }
        self.dropped += other.dropped;
    }
    pub fn write(&self, out: &mut Vec<u8>) {
        out.extend(self.dropped.to_ne_bytes());
        out.extend((self.list.len() as u32).to_ne_bytes());
        for (at, data) in self.iter() {
            out.extend(at.to_ne_bytes());
            out.extend((data.len() as u32).to_ne_bytes());
            out.extend(data);
        }
    }
    /// Takes the place of what is here, and returns what follows in `data`.
    pub fn read<'a>(&mut self, data: &'a [u8]) -> Result<&'a [u8]> {
        const BAD: &str = "Invalid exclusive messages";
        let mut rest = data;
        let number = |rest: &mut &[u8]| -> Result<u32> {
            let (n, more) = rest.split_at_checked(4).context(BAD)?;
            *rest = more;
            Ok(u32::from_ne_bytes(n.try_into()?))
        };
        self.clear();
        let dropped = number(&mut rest)?;
        let count = number(&mut rest)?;
        ensure!(count as usize <= MOST, BAD);
        for _ in 0..count {
            let (at, more) = rest.split_at_checked(2).context(BAD)?;
            rest = more;
            let size = number(&mut rest)? as usize;
            let (bytes, more) = rest.split_at_checked(size).context(BAD)?;
            rest = more;
            ensure!(self.push(u16::from_ne_bytes([at[0], at[1]]), bytes), BAD);
        }
        self.dropped = dropped;
        Ok(rest)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_keep_their_order_and_never_outgrow_their_room() -> Result<()> {
        let mut all = Long::default();
        let (list, bytes) = (all.list.as_ptr(), all.bytes.as_ptr());
        assert!(all.push(9, &[0xf0, 1, 2, 0xf7]) && all.push(3, &[0xf0, 0xf7]));
        assert!(all.push(9, &[0xf0, 5, 0xf7]));
        for bad in [
            &[][..],
            &[0xf0],
            &[0xf0, 1],
            &[0xf0, 0x80, 0xf7],
            &[1, 0xf7],
        ] {
            assert!(!all.push(0, bad), "{bad:?}");
        }
        let want: Vec<(u16, &[u8])> = vec![
            (3, &[0xf0, 0xf7]),
            (9, &[0xf0, 1, 2, 0xf7]),
            (9, &[0xf0, 5, 0xf7]),
        ];
        assert_eq!(all.iter().collect::<Vec<_>>(), want);
        let mut data = vec![];
        all.write(&mut data);
        data.extend(b"more");
        let mut back = Long::default();
        assert_eq!(back.read(&data)?, b"more");
        assert_eq!((back.iter().collect::<Vec<_>>(), back.dropped), (want, 5));
        for cut in 0..data.len() - 4 {
            assert!(back.read(&data[..cut]).is_err());
        }
        all.clear();
        let mut big = vec![0; LONGEST + 1];
        (big[0], big[LONGEST]) = (0xf0, 0xf7);
        assert!(!all.push(0, &big));
        big.remove(1);
        assert!(all.push(0, &big) && !all.push(0, &[0xf0, 0xf7]));
        all.clear();
        assert_eq!(
            (0..1000).filter(|_| all.push(0, &[0xf0, 0xf7])).count(),
            MOST
        );
        assert_eq!(all.dropped as usize, 1000 - MOST);
        assert!(std::ptr::eq(list, all.list.as_ptr()) && std::ptr::eq(bytes, all.bytes.as_ptr()));
        Ok(())
    }
}
