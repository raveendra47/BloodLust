//! The host against servers that do as badly as they are told, with files whose every byte is known.
#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::result_large_err,
    reason = "a test stops where it is"
)]

mod behind;
mod calls;
mod chaos;
mod ftp;
mod pace;
mod rig;
mod server;
mod veins;
mod whole;

/// Eight bytes of the file at a time, different everywhere, so that a byte at a wrong place shows.
fn word(seed: u64, at: u64) -> [u8; 8] {
    let mut mixed = (seed << 48 ^ at).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    mixed ^= mixed >> 32;
    mixed.wrapping_mul(0xd6e8_feb8_6659_fd93).to_le_bytes()
}

/// The bytes from `from` to `until` of the file with this seed. It has as many as anyone wants.
pub(crate) fn content(seed: u64, from: u64, until: u64) -> Vec<u8> {
    let words = (from / 8)..until.div_ceil(8);
    let bytes: Vec<u8> = words.flat_map(|at| word(seed, at)).collect();
    let skip = usize::try_from(from % 8).unwrap();
    let length = usize::try_from(until - from).unwrap();
    bytes[skip..skip + length].to_vec()
}
