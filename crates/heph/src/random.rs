//! Bytes from the system's own source of randomness, and bytes written as hex.

use std::fmt::Write as _;
use std::io::Read as _;

/// `N` random bytes.
///
/// # Errors
///
/// Returns why the system's source could not be read.
pub fn bytes<const N: usize>() -> std::io::Result<[u8; N]> {
    let mut bytes = [0_u8; N];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes)
}

/// The bytes as two lower-case hex digits each.
#[must_use]
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut hex, byte| {
        // Writing into a string cannot fail.
        let _ = write!(hex, "{byte:02x}");
        hex
    })
}
