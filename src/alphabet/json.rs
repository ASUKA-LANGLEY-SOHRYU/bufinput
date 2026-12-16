//! Byte predicates for JSON lexical syntax.
//!
//! These predicates classify individual bytes. A parser still needs to
//! validate UTF-8, Unicode escapes, and the structure of strings and numbers.

/// Returns whether `byte` is JSON whitespace: space, tab, line feed, or carriage return.
pub fn whitespace(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | b'\r')
}

/// Returns whether `byte` can be part of the unescaped contents of a JSON string.
///
/// Rejects quotes, backslashes, and bytes below `0x20`. Non-ASCII bytes are
/// accepted here; the caller must separately validate UTF-8.
///
/// ```
/// use bufinput::{BufInput, alphabet::json::unescaped_string_byte};
///
/// let mut input = BufInput::new(r#"héllo\n""#.as_bytes());
/// assert_eq!(input.peek_while(unescaped_string_byte, 16).unwrap(), "héllo".as_bytes());
/// assert!(!unescaped_string_byte(b'"') && !unescaped_string_byte(0x1F));
/// ```
pub fn unescaped_string_byte(byte: u8) -> bool {
    byte >= 0x20 && !matches!(byte, b'"' | b'\\')
}

/// Returns whether `byte` completes a JSON escape immediately after a backslash.
///
/// The `u` in a Unicode escape is excluded because it requires four more
/// hexadecimal digits.
///
/// ```
/// use bufinput::alphabet::json::simple_escape;
///
/// assert!(simple_escape(b'n') && simple_escape(b'/'));
/// assert!(!simple_escape(b'u') && !simple_escape(b'\n'));
/// ```
pub fn simple_escape(byte: u8) -> bool {
    matches!(byte, b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't')
}

/// Returns whether `byte` is an ASCII digit from `1` through `9`.
pub fn nonzero_digit(byte: u8) -> bool {
    matches!(byte, b'1'..=b'9')
}
