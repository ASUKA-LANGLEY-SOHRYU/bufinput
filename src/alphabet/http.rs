//! Byte predicates for HTTP field syntax.

use crate::alphabet::core::{alpha, digit, htab, sp, vchar};

/// Returns whether `byte` is allowed in an HTTP token (`tchar`).
///
/// ```
/// use bufinput::{BufInput, alphabet::http::token};
///
/// let mut input = BufInput::new(&b"X-Test9: value"[..]);
/// assert_eq!(input.peek_while(token, 16).unwrap(), b"X-Test9");
/// ```
pub fn token(byte: u8) -> bool {
    matches!(
        byte,
        b'!' | b'#'
            | b'$'
            | b'%'
            | b'&'
            | b'\''
            | b'*'
            | b'+'
            | b'-'
            | b'.'
            | b'^'
            | b'_'
            | b'`'
            | b'|'
            | b'~'
    ) || digit(byte)
        || alpha(byte)
}

/// Returns whether `byte` is a space or horizontal tab.
pub fn whitespace(byte: u8) -> bool {
    sp(byte) || htab(byte)
}

/// Returns whether `byte` is HTTP `obs-text` (`0x80` through `0xFF`).
pub fn obs_text(byte: u8) -> bool {
    matches!(byte, 0x80..=0xFF)
}

/// Returns whether `byte` is allowed unescaped inside an HTTP quoted string (`qdtext`).
///
/// ```
/// use bufinput::alphabet::http::{qdtext, quoted_pair_byte};
///
/// assert!(qdtext(b'\t') && qdtext(0x80));
/// assert!(!qdtext(b'"') && !qdtext(b'\\') && !qdtext(0x7F));
/// assert!(quoted_pair_byte(b'"') && quoted_pair_byte(b'\\'));
/// assert!(!quoted_pair_byte(b'\n') && !quoted_pair_byte(0x7F));
/// ```
pub fn qdtext(byte: u8) -> bool {
    whitespace(byte) || matches!(byte, b'!' | b'#'..=b'[' | b']'..=b'~') || obs_text(byte)
}

/// Returns whether `byte` may immediately follow a backslash in an HTTP quoted pair.
pub fn quoted_pair_byte(byte: u8) -> bool {
    whitespace(byte) || vchar(byte) || obs_text(byte)
}
