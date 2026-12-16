//! Basic ASCII byte predicates.

/// Returns whether `byte` is an ASCII digit (`0` through `9`).
pub fn digit(byte: u8) -> bool {
    matches!(byte, b'0'..=b'9')
}

/// Returns whether `byte` is an ASCII letter (`A`–`Z` or `a`–`z`).
pub fn alpha(byte: u8) -> bool {
    matches!(byte, b'A'..=b'Z' | b'a'..=b'z')
}

/// Returns whether `byte` is an ASCII hexadecimal digit (`0`–`9`, `A`–`F`, or `a`–`f`).
///
/// ```
/// use bufinput::alphabet::core::hexdig;
///
/// assert!(hexdig(b'9') && hexdig(b'F') && hexdig(b'f'));
/// assert!(!hexdig(b'G'));
/// ```
pub fn hexdig(byte: u8) -> bool {
    digit(byte) || matches!(byte, b'A'..=b'F' | b'a'..=b'f')
}

/// Returns whether `byte` is an ASCII space (ABNF `SP`).
pub fn sp(byte: u8) -> bool {
    byte == b' '
}

/// Returns whether `byte` is an ASCII horizontal tab (ABNF `HTAB`).
pub fn htab(byte: u8) -> bool {
    byte == b'\t'
}

/// Returns whether `byte` is visible ASCII (`!` through `~`, ABNF `VCHAR`).
pub fn vchar(byte: u8) -> bool {
    matches!(byte, b'!'..=b'~')
}
