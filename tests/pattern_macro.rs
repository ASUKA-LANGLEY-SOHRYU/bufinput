#![cfg(feature = "macros")]

use bufinput::{BufInput, Error, pattern};

fn digit(byte: u8) -> bool {
    byte.is_ascii_digit()
}

fn nonzero(byte: u8) -> bool {
    matches!(byte, b'1'..=b'9')
}

#[test]
fn pattern_builds_a_static_json_number_table() {
    static NUMBER: pattern::Pattern = pattern!(
        b'-'?
        (b'0' | {nonzero} {digit}*)
        (b'.' {digit}+)?
        ((b'e' | b'E') (b'+' | b'-')? {digit}+)?
    );

    for (bytes, expected) in [
        (b"-12.5e+2,".as_slice(), b"-12.5e+2".as_slice()),
        (b"0,", b"0"),
        (b"1E9", b"1E9"),
    ] {
        let mut input = BufInput::with_capacity(bytes, 1).unwrap();
        assert_eq!(
            input.peek_pattern(&NUMBER, 16).unwrap().as_deref(),
            Some(expected)
        );
        assert_eq!(input.current().unwrap(), bytes.first());
    }

    for bytes in [b"12.".as_slice(), b"12e+,", b"+12"] {
        let mut input = BufInput::new(bytes);
        assert_eq!(input.peek_pattern(&NUMBER, 16).unwrap(), None);
        assert_eq!(input.current().unwrap(), bytes.first());
    }
}

#[test]
#[allow(clippy::manual_is_ascii_check)]
fn pattern_accepts_braced_bytes_and_closures() {
    let pattern = pattern!({|byte| matches!(byte, b'A'..=b'Z')}? {b' '}+);
    let mut input = BufInput::new(&b"A  !"[..]);

    assert!(matches!(
        input.peek_pattern(&pattern, 2),
        Err(Error::OutputTooSmall)
    ));
    assert_eq!(
        input.peek_pattern(&pattern, 3).unwrap().as_deref(),
        Some(b"A  ".as_slice())
    );
}

#[test]
fn pattern_concatenation_binds_tighter_than_alternation() {
    let pattern = pattern!(b'a' b'b' | b'c');

    for (bytes, matched) in [(b"ab".as_slice(), true), (b"c", true), (b"ac", false)] {
        let mut input = BufInput::new(bytes);
        assert_eq!(input.peek_pattern(&pattern, 2).unwrap().is_some(), matched);
    }
}
