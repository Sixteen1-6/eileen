//! The key of a state: two states with one key are taken for one.

use std::hash::Hasher;

/// Hashes a state a number at a time. The search makes a key for each of some millions of steps,
/// and in a build with no optimisation [`crate::hash::TraceHash`]'s byte at a time takes most of
/// its time. No run compares a key with another computer's.
#[derive(Debug, Default)]
pub(super) struct Key(u64);

impl Hasher for Key {
    fn finish(&self) -> u64 {
        self.0
    }

    /// Mixes `i` in with the finaliser of splitmix64, which spreads every bit over the whole word.
    fn write_u64(&mut self, i: u64) {
        let z = (self.0 ^ i).wrapping_add(0x9e37_79b9_7f4a_7c15);
        let z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        self.0 = z ^ (z >> 31);
    }

    /// The variant of an enum.
    fn write_isize(&mut self, i: isize) {
        self.write_u64(u64::try_from(i).unwrap_or(u64::MAX));
    }

    fn write_u8(&mut self, i: u8) {
        self.write_u64(u64::from(i));
    }

    fn write_u32(&mut self, i: u32) {
        self.write_u64(u64::from(i));
    }

    fn write_usize(&mut self, i: usize) {
        self.write_u64(u64::try_from(i).unwrap_or(u64::MAX));
    }

    fn write_u128(&mut self, i: u128) {
        self.write_u64(u64::try_from(i >> 64).unwrap_or(u64::MAX));
        self.write_u64(u64::try_from(i & u128::from(u64::MAX)).unwrap_or(u64::MAX));
    }

    fn write(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.write_u64(u64::from(*byte));
        }
    }
}
