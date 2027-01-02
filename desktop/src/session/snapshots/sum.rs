// SPDX-License-Identifier: GPL-3.0-or-later
//! SHA-256 (FIPS 180-4), by which pieces of audio are told apart and damage is
//! noticed. Nobody has ever found two contents with the same one. Whoever reuses
//! a piece compares its bytes all the same, see `store.rs`.
use anyhow::{ensure, Context, Result};
use serde::{de::Error, Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;

const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];
const START: [u32; 8] = [
    0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
];

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Sum([u8; 32]);
impl Sum {
    pub fn of(bytes: &[u8]) -> Self {
        let mut h = Hasher::new();
        h.push(bytes);
        h.finish()
    }
    pub fn bytes(&self) -> &[u8; 32] {
        &self.0
    }
    /// The one that this text stands for, which is written in one way only.
    pub fn read(text: &str) -> Result<Self> {
        ensure!(text.len() == 64, "Not a sum");
        let digit = |b: u8| match b {
            b'0'..=b'9' => Some(b - b'0'),
            b'a'..=b'f' => Some(b - b'a' + 10),
            _ => None,
        };
        let mut out = [0; 32];
        for (x, pair) in out.iter_mut().zip(text.as_bytes().as_chunks::<2>().0) {
            let (a, b) = (digit(pair[0]), digit(pair[1]));
            *x = a.zip(b).map(|(a, b)| a << 4 | b).context("Not a sum")?;
        }
        Ok(Self(out))
    }
}
impl fmt::Display for Sum {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|b| write!(f, "{b:02x}"))
    }
}
impl fmt::Debug for Sum {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self}")
    }
}
impl Serialize for Sum {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}
impl<'de> Deserialize<'de> for Sum {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        let text = std::borrow::Cow::<str>::deserialize(d)?;
        Self::read(&text).map_err(D::Error::custom)
    }
}

/// Takes the sum of what comes bit by bit.
pub struct Hasher {
    state: [u32; 8],
    rest: [u8; 64],
    count: u64,
}
impl Hasher {
    pub fn new() -> Self {
        Self {
            state: START,
            rest: [0; 64],
            count: 0,
        }
    }
    pub fn push(&mut self, mut bytes: &[u8]) {
        let held = (self.count % 64) as usize;
        self.count += bytes.len() as u64;
        if held > 0 {
            let n = bytes.len().min(64 - held);
            self.rest[held..held + n].copy_from_slice(&bytes[..n]);
            bytes = &bytes[n..];
            if held + n < 64 {
                return;
            }
            blocks(&mut self.state, &[self.rest]);
        }
        let (whole, rest) = bytes.as_chunks::<64>();
        blocks(&mut self.state, whole);
        self.rest[..rest.len()].copy_from_slice(rest);
    }
    pub fn finish(mut self) -> Sum {
        let bits = self.count * 8;
        self.push(&[0x80]);
        let held = (self.count % 64) as usize;
        let zeros = (64 + 56 - held) % 64;
        self.push(&[0; 64][..zeros]);
        self.push(&bits.to_be_bytes());
        let mut out = [0; 32];
        for (to, x) in out.as_chunks_mut::<4>().0.iter_mut().zip(self.state) {
            *to = x.to_be_bytes();
        }
        Sum(out)
    }
}

fn blocks(state: &mut [u32; 8], all: &[[u8; 64]]) {
    #[cfg(target_arch = "x86_64")]
    if quick::there() {
        // SAFETY: the processor has just said that it knows these instructions.
        return unsafe { quick::blocks(state, all) };
    }
    plain(state, all);
}
fn plain(state: &mut [u32; 8], all: &[[u8; 64]]) {
    for block in all {
        let mut w = [0u32; 64];
        for (x, b) in w.iter_mut().zip(block.as_chunks::<4>().0) {
            *x = u32::from_be_bytes(*b);
        }
        for i in 16..64 {
            let (a, b) = (w[i - 15], w[i - 2]);
            let a = a.rotate_right(7) ^ a.rotate_right(18) ^ a >> 3;
            let b = b.rotate_right(17) ^ b.rotate_right(19) ^ b >> 10;
            w[i] = w[i - 16].wrapping_add(a).wrapping_add(w[i - 7]).wrapping_add(b);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;
        for (k, w) in K.iter().zip(w) {
            let big = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let one = h.wrapping_add(big).wrapping_add(e & f ^ !e & g);
            let one = one.wrapping_add(*k).wrapping_add(w);
            let big = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let two = big.wrapping_add(a & b ^ a & c ^ b & c);
            (h, g, f, e) = (g, f, e, d.wrapping_add(one));
            (d, c, b, a) = (c, b, a, one.wrapping_add(two));
        }
        for (x, y) in state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
            *x = x.wrapping_add(y);
        }
    }
}

/// The same with the instructions that many processors have for it, about six
/// times as fast.
#[cfg(target_arch = "x86_64")]
mod quick {
    use super::K;
    use std::arch::x86_64::*;

    pub fn there() -> bool {
        is_x86_feature_detected!("sha")
            && is_x86_feature_detected!("ssse3")
            && is_x86_feature_detected!("sse4.1")
    }
    #[target_feature(enable = "sha,ssse3,sse4.1")]
    pub unsafe fn blocks(state: &mut [u32; 8], all: &[[u8; 64]]) {
        // SAFETY: all reads and writes are of 16 bytes inside of the arrays, and
        // none of them has to be aligned.
        unsafe {
            let order = _mm_set_epi64x(0x0c0d0e0f08090a0b, 0x0405060700010203);
            // They want the eight words as ABEF and CDGH.
            let low = _mm_loadu_si128(state.as_ptr().cast());
            let high = _mm_loadu_si128(state.as_ptr().add(4).cast());
            let low = _mm_shuffle_epi32::<0xb1>(low);
            let high = _mm_shuffle_epi32::<0x1b>(high);
            let mut abef = _mm_alignr_epi8::<8>(low, high);
            let mut cdgh = _mm_blend_epi16::<0xf0>(high, low);
            for block in all {
                let (one, two) = (abef, cdgh);
                let mut w = [_mm_setzero_si128(); 4];
                for (i, w) in w.iter_mut().enumerate() {
                    let words = _mm_loadu_si128(block.as_ptr().add(i * 16).cast());
                    *w = _mm_shuffle_epi8(words, order);
                }
                for i in 0..16 {
                    if i >= 4 {
                        // The next four words out of the sixteen before.
                        let [a, b, c, d] = w;
                        let sum = _mm_add_epi32(_mm_sha256msg1_epu32(a, b), _mm_alignr_epi8::<4>(d, c));
                        w = [b, c, d, _mm_sha256msg2_epu32(sum, d)];
                    }
                    let now = w[i.min(3)];
                    let k = _mm_loadu_si128(K.as_ptr().add(i * 4).cast());
                    let x = _mm_add_epi32(now, k);
                    cdgh = _mm_sha256rnds2_epu32(cdgh, abef, x);
                    abef = _mm_sha256rnds2_epu32(abef, cdgh, _mm_shuffle_epi32::<0x0e>(x));
                }
                abef = _mm_add_epi32(abef, one);
                cdgh = _mm_add_epi32(cdgh, two);
            }
            let low = _mm_shuffle_epi32::<0x1b>(abef);
            let high = _mm_shuffle_epi32::<0xb1>(cdgh);
            let abcd = _mm_blend_epi16::<0xf0>(low, high);
            let efgh = _mm_alignr_epi8::<8>(high, low);
            _mm_storeu_si128(state.as_mut_ptr().cast(), abcd);
            _mm_storeu_si128(state.as_mut_ptr().add(4).cast(), efgh);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sums_are_those_of_the_standard() {
        let of = |text: &[u8]| Sum::of(text).to_string();
        assert_eq!(
            of(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            of(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            of(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
        assert_eq!(
            of(&vec![b'a'; 1_000_000]),
            "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
        );
        let sum = Sum::of(b"abc");
        assert_eq!(Sum::read(&sum.to_string()).unwrap(), sum);
        for bad in ["", "ba78", &"g".repeat(64), &sum.to_string().to_uppercase()] {
            assert!(Sum::read(bad).is_err(), "{bad}");
        }
    }

    /// Both ways of working it out agree, however the bytes are handed over.
    #[test]
    fn both_ways_and_all_portions_give_the_same_sum() {
        let mut seed = 7u32;
        let mut next = || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 24) as u8
        };
        let all: Vec<u8> = (0..64 * 40).map(|_| next()).collect();
        for n in 0..=40 {
            let (mut a, mut b) = (START, START);
            plain(&mut a, &all.as_chunks::<64>().0[..n]);
            blocks(&mut b, &all.as_chunks::<64>().0[..n]);
            assert_eq!(a, b);
        }
        for len in (0..200).chain([1000, all.len()]) {
            let whole = Sum::of(&all[..len]);
            for portion in [1, 3, 55, 63, 64, 65, 130] {
                let mut h = Hasher::new();
                all[..len].chunks(portion).for_each(|c| h.push(c));
                assert_eq!(h.finish(), whole, "{len} in {portion}");
            }
        }
    }
}
