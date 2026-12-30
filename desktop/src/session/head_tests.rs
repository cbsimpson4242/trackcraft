// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use crate::audio::device_tests::largest;

/// The text is the same, whether it is made in memory or on the way to the
/// file, and is read the same.
#[test]
fn long_headers_are_the_same_text() -> Result<()> {
    let mut s = Session::demo()?;
    for i in 0..3_000 {
        s.tracks[i % 4].lane.name = format!("Name \"{i}\" ä");
        let t = s.tracks[i % 4].clone();
        if i < 60 {
            s.tracks.push(t);
        }
    }
    let (m, ..) = s.manifest();
    let (mut a, mut b) = (vec![], vec![]);
    write_from(&m, &mut a, u64::MAX)?;
    write_from(&m, &mut b, 1_000)?;
    assert!(a == b && a[8..] == serde_json::to_vec(&m)?);
    let left = a.len() as u64;
    for short in [0, u64::MAX] {
        let mut input = &a[..];
        let back: Manifest = read_from(&mut input, left, short)?;
        assert!(input.is_empty());
        assert!(serde_json::to_vec(&back)? == a[8..]);
        // What follows belongs to someone else.
        let mut more = a.clone();
        more.extend(b"RIFF");
        let mut input = &more[..];
        read_from::<Manifest>(&mut input, left + 4, short)?;
        assert_eq!(input, b"RIFF");
        // Text behind the end, or an end before that of the text.
        for (by, len) in [(4i64, left + 4), (-4, left)] {
            let mut bad = more.clone();
            let size = (left - 8).wrapping_add_signed(by);
            bad[..8].copy_from_slice(&size.to_le_bytes());
            assert!(read_from::<Manifest>(&mut &bad[..], len, short).is_err());
        }
    }
    Ok(())
}

/// Whatever the length says, there is never room for more than the file has.
#[test]
fn lengths_that_lie_are_refused_without_room_for_them() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("lie.tcs");
    let sizes = [
        1_000,
        32 << 20,
        (32 << 20) + 1,
        MAX_HEADER,
        MAX_HEADER + 1,
        u64::MAX,
    ];
    for size in sizes {
        let mut file = b"TCSTUD01".to_vec();
        file.extend(size.to_le_bytes());
        file.extend(b"{\"tracks\":[");
        std::fs::write(&path, &file)?;
        let mut e = None;
        let most = largest(|| e = Session::open(&path).err());
        let e = e.expect("refused").to_string();
        let want = match size > MAX_HEADER {
            true => "Manifest too large",
            false => "The project file is cut short",
        };
        assert_eq!(e, want, "{size}");
        assert!(most < 1 << 16, "{size}: {most} bytes at once");
    }
    // A file that is really that long, but holds nothing of the kind.
    let mut file = File::create(&path)?;
    file.write_all(b"TCSTUD01")?;
    file.write_all(&MAX_HEADER.to_le_bytes())?;
    file.set_len(16 + MAX_HEADER)?;
    let mut e = None;
    let most = largest(|| e = Session::open(&path).err());
    assert!(e.is_some() && most <= 1 << 20, "{most} bytes at once");
    Ok(())
}

/// A text that goes on for longer than the limit is given up on the way.
#[test]
#[ignore = "makes a gigabyte of text"]
fn headers_end_at_a_gigabyte() -> Result<()> {
    struct Long(u64);
    impl Serialize for Long {
        fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
            // Each is 2^20 letters, a comma and two quotes.
            let word = "x".repeat((1 << 20) - 3);
            s.collect_seq((0..self.0).map(|_| &word))
        }
    }
    struct None(u64);
    impl Write for None {
        fn write(&mut self, data: &[u8]) -> io::Result<usize> {
            self.0 += data.len() as u64;
            Ok(data.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    // One more letter for the brackets, less a comma.
    let mut out = None(0);
    write(&Long(1023), &mut out)?;
    assert_eq!(out.0, 8 + (1023 << 20) + 1);
    let mut out = None(0);
    let e = write(&Long(1024), &mut out).unwrap_err().to_string();
    assert!(e.contains("up to 1024 MiB") && out.0 == 0, "{e}");
    Ok(())
}
