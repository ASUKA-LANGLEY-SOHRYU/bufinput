#[cfg(any(
    feature = "http-alphabets",
    feature = "json-alphabets",
    feature = "core-alphabets"
))]
pub mod alphabet;
#[path = "bufinput.rs"]
mod input;
pub mod pattern;

#[cfg(feature = "macros")]
extern crate self as bufinput;

#[cfg(feature = "macros")]
/// Compiles a byte pattern into a [`pattern::Pattern`] at compile time.
///
/// Use byte literals, `{predicate}` for an expression of type `fn(u8) -> bool`,
/// parentheses for grouping, and `|` for alternatives. The postfix operators
/// `?`, `+`, and `*` bind to the preceding atom or group; concatenation binds
/// more tightly than `|`. Empty groups and alternatives are invalid.
///
/// ```
/// use bufinput::{BufInput, pattern};
///
/// fn alpha(byte: u8) -> bool {
///     matches!(byte, b'a'..=b'z' | b'A'..=b'Z')
/// }
///
/// static WORD: pattern::Pattern = pattern!({alpha}+ (b'-' {alpha}+)?);
/// let mut input = BufInput::new(&b"foo-bar,"[..]);
/// assert_eq!(input.peek_pattern(&WORD, 32).unwrap().unwrap(), b"foo-bar");
/// ```
///
/// ```compile_fail
/// let _ = bufinput::pattern!(b'a' |);
/// ```
///
/// ```compile_fail
/// let _ = bufinput::pattern!(b'a'+?);
/// ```
pub use bufinput_macros::pattern;
pub use input::BufInput;
pub use input::Error;
