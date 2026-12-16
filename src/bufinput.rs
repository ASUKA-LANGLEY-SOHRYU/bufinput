use std::{fmt, io::Read};

use crate::pattern::Pattern;

/// Buffered byte input with lookahead over a reader.
///
/// Lookahead can read ahead from the underlying reader while leaving the
/// logical position unchanged. [`consume`](Self::consume) and
/// [`expect`](Self::expect) can advance that position. If a reader returns
/// zero bytes, this input treats it as EOF.
///
/// # Examples
///
/// ```
/// use bufinput::BufInput;
///
/// let mut input = BufInput::with_capacity(&b"abc"[..], 2).unwrap();
/// let mut bytes = [0; 3];
/// input.peek_exact_into(&mut bytes).unwrap();
/// assert_eq!(&bytes, b"abc");
/// assert_eq!(input.consume(2).unwrap(), Some(b'a'));
/// assert_eq!(input.current().unwrap(), Some(&b'c'));
/// ```
pub struct BufInput<R> {
    reader: R,
    read_buffer: Vec<u8>,
    bytes_count: usize,
    carry_buffer: Vec<u8>,
    // Index into carry_buffer followed by read_buffer[..bytes_count].
    position: usize,
    eof: bool,
}

/// An error encountered when creating or reading from a [`BufInput`].
#[derive(Debug)]
pub enum Error {
    /// The requested read buffer capacity was zero.
    InvalidCapacity,
    /// The requested exact lookahead length was zero.
    InvalidSliceSize,
    /// The byte pattern was empty.
    EmptyPattern,
    /// The next bytes did not match the expected pattern.
    PatternMismatch,
    /// The lookahead could not be completed within the permitted output length.
    OutputTooSmall,
    /// The consume count was zero or a lookahead length overflowed.
    InvalidBytesCount,
    /// The input ended before the requested number of bytes was available.
    UnexpectedEof,
    /// An error returned by the underlying reader.
    IO(std::io::Error),
}

impl From<std::io::Error> for Error {
    fn from(value: std::io::Error) -> Self {
        Self::IO(value)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidCapacity => formatter.write_str("read buffer capacity must be nonzero"),
            Self::InvalidSliceSize => formatter.write_str("exact lookahead length must be nonzero"),
            Self::EmptyPattern => formatter.write_str("byte pattern must be nonempty"),
            Self::PatternMismatch => formatter.write_str("input does not match expected bytes"),
            Self::OutputTooSmall => formatter.write_str("lookahead exceeds the output limit"),
            Self::InvalidBytesCount => formatter.write_str("invalid consume count or peek offset"),
            Self::UnexpectedEof => formatter.write_str("unexpected end of input"),
            Self::IO(error) => write!(formatter, "input read failed: {error}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::IO(error) => Some(error),
            _ => None,
        }
    }
}

impl<R: Read> BufInput<R> {
    /// Creates an input with an 8 KiB read buffer.
    pub fn new(reader: R) -> Self {
        Self::with_capacity(reader, 8 * 1024).unwrap_or_else(|_| unreachable!())
    }

    /// Creates an input with a read buffer of `buf_capacity` bytes.
    ///
    /// This capacity controls the size of each read. Lookahead across multiple
    /// reads may use additional memory to preserve unread bytes.
    ///
    /// # Errors
    ///
    /// Returns `Error::InvalidCapacity` if `buf_capacity` is zero.
    pub fn with_capacity(reader: R, buf_capacity: usize) -> Result<Self, Error> {
        if buf_capacity == 0 {
            return Err(Error::InvalidCapacity);
        }

        Ok(BufInput {
            reader,
            read_buffer: vec![0; buf_capacity],
            bytes_count: 0,
            carry_buffer: Vec::new(),
            position: 0,
            eof: false,
        })
    }

    /// Returns the byte at a zero-based `offset` from the current position
    /// without consuming it. Returns `Ok(None)` if the offset is at or past EOF.
    ///
    /// # Errors
    ///
    /// Returns `Error::InvalidBytesCount` if `offset` is `usize::MAX`,
    /// or `Error::IO` if the underlying reader fails.
    pub fn peek(&mut self, offset: usize) -> Result<Option<&u8>, Error> {
        if !self.fill_to(offset.checked_add(1).ok_or(Error::InvalidBytesCount)?)? {
            return Ok(None);
        }

        Ok(Some(self.buffered_byte(self.position + offset)))
    }

    /// Returns the current byte without consuming it, reading if necessary.
    /// Returns `Ok(None)` at EOF.
    ///
    /// # Errors
    ///
    /// Returns `Error::IO` if the underlying reader fails.
    pub fn current(&mut self) -> Result<Option<&u8>, Error> {
        self.peek(0)
    }

    /// Consumes `count` bytes and returns the first byte consumed.
    ///
    /// If fewer than `count` bytes remain, returns `Ok(None)` and leaves the
    /// logical position unchanged.
    ///
    /// # Errors
    ///
    /// Returns `Error::InvalidBytesCount` if `count` is zero,
    /// or `Error::IO` if the underlying reader fails. Neither error advances
    /// the logical position.
    pub fn consume(&mut self, count: usize) -> Result<Option<u8>, Error> {
        if count == 0 {
            return Err(Error::InvalidBytesCount);
        }

        if !self.fill_to(count)? {
            return Ok(None);
        }

        let first = *self.buffered_byte(self.position);
        self.advance(count);
        Ok(Some(first))
    }

    /// Consumes the next `pattern.len()` bytes if they match `pattern`.
    ///
    /// On any error, the logical input position remains unchanged.
    ///
    /// # Errors
    ///
    /// Returns `Error::EmptyPattern` if `pattern` is empty,
    /// `Error::UnexpectedEof` if fewer than `pattern.len()` bytes remain,
    /// `Error::PatternMismatch` if the next bytes differ from `pattern`,
    /// or `Error::IO` if the underlying reader fails.
    ///
    /// # Examples
    ///
    /// ```
    /// use bufinput::BufInput;
    ///
    /// let mut input = BufInput::with_capacity(&b"key::value"[..], 2).unwrap();
    /// input.expect(b"key::").unwrap();
    /// assert_eq!(input.current().unwrap(), Some(&b'v'));
    /// ```
    pub fn expect(&mut self, pattern: &[u8]) -> Result<(), Error> {
        if pattern.is_empty() {
            return Err(Error::EmptyPattern);
        }

        let (carry, read) = self.peek_exact_parts(pattern.len())?;
        let (expected_carry, expected_read) = pattern.split_at(carry.len());
        if carry != expected_carry || read != expected_read {
            return Err(Error::PatternMismatch);
        }

        self.advance(pattern.len());
        Ok(())
    }

    /// Returns consecutive bytes accepted by `accepts`, without consuming them.
    ///
    /// The predicate is called once per inspected byte, in input order.
    /// The first rejected byte is excluded. EOF or a rejection at the
    /// current position yields an empty vector.
    ///
    /// If `max_len` bytes are accepted, the next byte is checked to
    /// distinguish a complete prefix from one that exceeds the limit.
    /// This also applies when `max_len` is zero.
    ///
    /// # Errors
    ///
    /// Returns `Error::OutputTooSmall` if more than `max_len` consecutive
    /// bytes are accepted, `Error::IO` if the underlying reader fails, or
    /// `Error::InvalidBytesCount` if a lookahead offset overflows.
    /// The logical input position is unchanged on any error.
    ///
    /// # Examples
    ///
    /// ```
    /// use bufinput::BufInput;
    ///
    /// let mut input = BufInput::with_capacity(&b"123:rest"[..], 2).unwrap();
    /// let digits = input.peek_while(|byte| matches!(byte, b'0'..=b'9'), 3).unwrap();
    /// assert_eq!(digits, b"123");
    /// assert_eq!(input.current().unwrap(), Some(&b'1'));
    /// ```
    pub fn peek_while(
        &mut self,
        mut accepts: impl FnMut(u8) -> bool,
        max_len: usize,
    ) -> Result<Vec<u8>, Error> {
        let mut count = 0;
        while let Some(&byte) = self.peek(count)? {
            if !accepts(byte) {
                break;
            }
            if count == max_len {
                return Err(Error::OutputTooSmall);
            }
            count += 1;
        }

        if count == 0 {
            return Ok(Vec::new());
        }
        self.peek_exact(count)
    }

    /// Looks ahead for a complete match of `pattern` at the current position.
    ///
    /// The matcher follows the pattern until it cannot continue or reaches EOF.
    /// It returns `Ok(None)` if the pattern is incomplete at that point, even
    /// if a shorter prefix matched earlier. The byte that stops the matcher
    /// is excluded from the result. An empty match returns `Ok(Some(Vec::new()))`.
    /// The logical position never advances.
    ///
    /// # Errors
    ///
    /// Returns `Error::OutputTooSmall` if the byte at offset `max_len` can
    /// continue a match still in progress. This avoids returning a truncated
    /// match when completing the pattern requires looking beyond the limit.
    /// Also propagates reader errors and lookahead offset overflow.
    ///
    /// # Examples
    ///
    /// ```
    /// use bufinput::{BufInput, pattern::{Pattern, Quantifier, Rule}};
    ///
    /// let pattern = Pattern::compile(&Rule::Sequence(vec![
    ///     Rule::Repeat(Box::new(Rule::Byte(b'A')), Quantifier::Optional),
    ///     Rule::Repeat(Box::new(Rule::Byte(b' ')), Quantifier::OneOrMore),
    /// ]));
    /// let mut input = BufInput::with_capacity(&b"A  !"[..], 2).unwrap();
    /// assert_eq!(input.peek_pattern(&pattern, 3).unwrap().unwrap(), b"A  ");
    /// assert_eq!(input.current().unwrap(), Some(&b'A'));
    /// ```
    pub fn peek_pattern(
        &mut self,
        pattern: &Pattern,
        max_len: usize,
    ) -> Result<Option<Vec<u8>>, Error> {
        match pattern.match_len(|offset| Ok(self.peek(offset)?.copied()), max_len)? {
            Some(0) => Ok(Some(Vec::new())),
            Some(count) => self.peek_exact(count).map(Some),
            None => Ok(None),
        }
    }

    /// Copies the next `count` bytes into a new vector without consuming them.
    ///
    /// # Errors
    ///
    /// Returns `Error::InvalidSliceSize` if `count` is zero,
    /// `Error::UnexpectedEof` if fewer than `count` bytes remain,
    /// or `Error::IO` if the underlying reader fails.
    pub fn peek_exact(&mut self, count: usize) -> Result<Vec<u8>, Error> {
        let (carry, read) = self.peek_exact_parts(count)?;
        let mut bytes = Vec::with_capacity(count);
        bytes.extend_from_slice(carry);
        bytes.extend_from_slice(read);
        Ok(bytes)
    }

    /// Copies the next `out.len()` bytes into `out` without consuming them.
    ///
    /// # Errors
    ///
    /// Returns `Error::InvalidSliceSize` if `out` is empty,
    /// `Error::UnexpectedEof` if fewer than `out.len()` bytes remain,
    /// or `Error::IO` if the underlying reader fails.
    /// On any error, `out` is left unchanged.
    pub fn peek_exact_into(&mut self, out: &mut [u8]) -> Result<(), Error> {
        let (carry, read) = self.peek_exact_parts(out.len())?;
        let (out_carry, out_read) = out.split_at_mut(carry.len());
        out_carry.copy_from_slice(carry);
        out_read.copy_from_slice(read);
        Ok(())
    }

    /// Returns the bytes before the first occurrence of `pattern` in a new vector.
    ///
    /// `max_len` limits the number of bytes returned, excluding the pattern.
    /// A match starting at offset `max_len` is allowed. A match at the current
    /// position returns an empty vector, even if `max_len` is zero.
    /// The vector is allocated only after a match is found.
    ///
    /// Returns `Ok(None)` if EOF leaves too few bytes to check the next offset.
    /// The logical input position never advances.
    ///
    /// # Errors
    ///
    /// Returns `Error::EmptyPattern` if `pattern` is empty,
    /// `Error::OutputTooSmall` if all offsets through `max_len` can be checked
    /// and none match, `Error::InvalidBytesCount` if a candidate's end offset
    /// overflows, or `Error::IO` if the underlying reader fails.
    ///
    /// # Examples
    ///
    /// ```
    /// use bufinput::BufInput;
    ///
    /// let mut input = BufInput::with_capacity(&b"key::value"[..], 2).unwrap();
    /// let bytes = input.peek_until(b"::", 3).unwrap().unwrap();
    /// assert_eq!(bytes, b"key");
    /// assert_eq!(input.current().unwrap(), Some(&b'k'));
    /// ```
    pub fn peek_until(&mut self, pattern: &[u8], max_len: usize) -> Result<Option<Vec<u8>>, Error> {
        match self.find_pattern(pattern, max_len)? {
            Some(0) => Ok(Some(Vec::new())),
            Some(count) => self.peek_exact(count).map(Some),
            None => Ok(None),
        }
    }

    /// Copies the bytes before the first occurrence of `pattern` into `out`.
    ///
    /// Returns `Ok(Some(n))` with the bytes in `out[..n]`, excluding the pattern.
    /// The rest of `out` is unchanged. A match at the current position returns
    /// `Ok(Some(0))`, even if `out` is empty.
    ///
    /// Only match offsets up to and including `out.len()` are checked.
    /// Returns `Ok(None)` if EOF leaves too few bytes to check the next offset.
    /// The logical input position never advances, and `out` is unchanged on
    /// `Ok(None)` or any error.
    ///
    /// # Errors
    ///
    /// Returns `Error::EmptyPattern` if `pattern` is empty,
    /// `Error::OutputTooSmall` if all offsets through `out.len()` can be checked
    /// and none match, or `Error::IO` if the underlying reader fails.
    ///
    /// # Examples
    ///
    /// ```
    /// use bufinput::BufInput;
    ///
    /// let mut input = BufInput::with_capacity(&b"key::value"[..], 2).unwrap();
    /// let mut out = [0; 8];
    /// let n = input.peek_until_into(&mut out, b"::").unwrap().unwrap();
    /// assert_eq!(&out[..n], b"key");
    /// assert_eq!(input.current().unwrap(), Some(&b'k'));
    /// ```
    pub fn peek_until_into(
        &mut self,
        out: &mut [u8],
        pattern: &[u8],
    ) -> Result<Option<usize>, Error> {
        let Some(count) = self.find_pattern(pattern, out.len())? else {
            return Ok(None);
        };
        if count != 0 {
            self.peek_exact_into(&mut out[..count])?;
        }
        Ok(Some(count))
    }

    fn find_pattern(&mut self, pattern: &[u8], max_offset: usize) -> Result<Option<usize>, Error> {
        if pattern.is_empty() {
            return Err(Error::EmptyPattern);
        }

        for offset in 0..=max_offset {
            let end = offset
                .checked_add(pattern.len())
                .ok_or(Error::InvalidBytesCount)?;
            if !self.fill_to(end)? {
                return Ok(None);
            }

            let start = self.position + offset;
            let matches = pattern
                .iter()
                .enumerate()
                .all(|(index, byte)| self.buffered_byte(start + index) == byte);
            if matches {
                return Ok(Some(offset));
            }
        }

        Err(Error::OutputTooSmall)
    }

    fn advance(&mut self, count: usize) {
        self.position += count;
        if self.position >= self.carry_buffer.len() {
            self.position -= self.carry_buffer.len();
            self.carry_buffer.clear();
        }
    }

    fn peek_exact_parts(&mut self, count: usize) -> Result<(&[u8], &[u8]), Error> {
        if count == 0 {
            return Err(Error::InvalidSliceSize);
        }

        if !self.fill_to(count)? {
            return Err(Error::UnexpectedEof);
        }

        let carry_len = self.carry_buffer.len();
        let carry_start = self.position.min(carry_len);
        let carry_count = count.min(carry_len - carry_start);
        let read_start = self.position - carry_start;
        let read_count = count - carry_count;

        Ok((
            &self.carry_buffer[carry_start..carry_start + carry_count],
            &self.read_buffer[read_start..read_start + read_count],
        ))
    }

    fn buffered_byte(&self, index: usize) -> &u8 {
        if index < self.carry_buffer.len() {
            &self.carry_buffer[index]
        } else {
            &self.read_buffer[index - self.carry_buffer.len()]
        }
    }

    fn available(&self) -> usize {
        self.carry_buffer.len() + self.bytes_count - self.position
    }

    fn fill_to(&mut self, count: usize) -> Result<bool, Error> {
        while self.available() < count && !self.eof {
            // Save only unread bytes before overwriting the read buffer.
            let read_start = self.position.saturating_sub(self.carry_buffer.len());
            self.position -= read_start;
            // Compact only when at least half the carry has been consumed.
            if self.position != 0 && self.position >= self.carry_buffer.len() - self.position {
                self.carry_buffer.drain(..self.position);
                self.position = 0;
            }
            self.carry_buffer
                .extend_from_slice(&self.read_buffer[read_start..self.bytes_count]);
            self.bytes_count = 0;

            match self.reader.read(&mut self.read_buffer) {
                Ok(0) => self.eof = true,
                Ok(bytes_read) => self.bytes_count = bytes_read,
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error.into()),
            }
        }
        Ok(self.available() >= count)
    }
}

#[cfg(test)]
mod tests {
    use super::{BufInput, Error};
    use crate::pattern::{Pattern, Quantifier, Rule, Transition};
    use std::io::{self, Cursor, Read};

    fn input(bytes: &[u8], capacity: usize) -> BufInput<Cursor<Vec<u8>>> {
        BufInput::with_capacity(Cursor::new(bytes.to_vec()), capacity).unwrap()
    }

    #[test]
    fn peeks_current_and_offsets_without_consuming() {
        let mut input = input(b"abc", 2);

        assert_eq!(input.current().unwrap(), Some(&b'a'));
        assert_eq!(input.peek(0).unwrap(), Some(&b'a'));
        assert_eq!(input.peek(2).unwrap(), Some(&b'c'));
        assert_eq!(input.current().unwrap(), Some(&b'a'));
    }

    #[test]
    fn peek_returns_none_past_eof() {
        let mut input = input(b"ab", 2);

        assert_eq!(input.peek(2).unwrap(), None);
        assert_eq!(input.peek(1).unwrap(), Some(&b'b'));
    }

    #[test]
    fn peek_exact_returns_requested_bytes_without_consuming() {
        let mut input = input(b"abcd", 2);

        assert_eq!(input.peek_exact(3).unwrap(), b"abc");
        assert_eq!(input.current().unwrap(), Some(&b'a'));
    }

    #[test]
    fn peek_exact_reports_empty_size_and_unexpected_eof() {
        let mut input = input(b"ab", 2);

        assert!(matches!(input.peek_exact(0), Err(Error::InvalidSliceSize)));
        assert!(matches!(input.peek_exact(3), Err(Error::UnexpectedEof)));
        assert_eq!(input.current().unwrap(), Some(&b'a'));
    }

    #[test]
    fn consume_advances_count_and_returns_first_byte() {
        let mut input = input(b"abcd", 2);

        assert_eq!(input.consume(2).unwrap(), Some(b'a'));
        assert_eq!(input.current().unwrap(), Some(&b'c'));
        assert_eq!(input.consume(1).unwrap(), Some(b'c'));
        assert_eq!(input.current().unwrap(), Some(&b'd'));
    }

    #[test]
    fn consume_crosses_buffer_boundaries_without_losing_bytes() {
        let mut input = input(b"abcdef", 2);

        assert_eq!(input.consume(1).unwrap(), Some(b'a'));
        assert_eq!(input.consume(2).unwrap(), Some(b'b'));
        assert_eq!(input.current().unwrap(), Some(&b'd'));
        assert_eq!(input.peek_exact(3).unwrap(), b"def");
    }

    #[test]
    fn sequential_reads_refill_without_populating_carry() {
        let mut input = input(b"abcde", 2);

        assert_eq!(input.peek_exact(2).unwrap(), b"ab");
        assert!(input.carry_buffer.is_empty());

        for &byte in b"abcde" {
            assert_eq!(input.current().unwrap(), Some(&byte));
            assert_eq!(input.consume(1).unwrap(), Some(byte));
            assert!(input.carry_buffer.is_empty());
        }

        assert_eq!(input.current().unwrap(), None);
        assert!(input.carry_buffer.is_empty());
    }

    #[test]
    fn lookahead_preserves_unread_tail_and_clears_carry_when_consumed() {
        let mut input = input(b"abcdef", 3);

        assert_eq!(input.consume(1).unwrap(), Some(b'a'));
        assert_eq!(input.peek(1).unwrap(), Some(&b'c'));
        assert!(input.carry_buffer.is_empty());

        assert_eq!(input.peek(2).unwrap(), Some(&b'd'));
        assert_eq!(input.carry_buffer, b"bc");
        assert_eq!(input.consume(1).unwrap(), Some(b'b'));
        assert_eq!(input.current().unwrap(), Some(&b'c'));
        assert_eq!(input.consume(1).unwrap(), Some(b'c'));
        assert!(input.carry_buffer.is_empty());
        assert_eq!(input.peek_exact(3).unwrap(), b"def");
    }

    #[test]
    fn repeated_refills_preserve_order_with_partially_consumed_carry() {
        let mut input = input(b"abcdefghij", 3);

        assert_eq!(input.peek_exact(5).unwrap(), b"abcde");
        assert_eq!(input.consume(2).unwrap(), Some(b'a'));
        assert_eq!(input.peek_exact(8).unwrap(), b"cdefghij");
        assert_eq!(input.consume(7).unwrap(), Some(b'c'));
        assert!(input.carry_buffer.is_empty());
        assert_eq!(input.current().unwrap(), Some(&b'j'));
        assert_eq!(input.peek(1).unwrap(), None);
        assert_eq!(input.consume(1).unwrap(), Some(b'j'));
        assert_eq!(input.current().unwrap(), None);
    }

    #[test]
    fn fixed_lookahead_keeps_carry_bounded() {
        let bytes: Vec<u8> = (0..4096).map(|index| (index % 251) as u8).collect();
        let mut input = input(&bytes, 2);

        for window in bytes.windows(4) {
            assert_eq!(input.peek(3).unwrap(), Some(&window[3]));
            assert_eq!(input.consume(1).unwrap(), Some(window[0]));
            assert!(input.carry_buffer.len() <= 4);
        }

        assert_eq!(input.peek_exact(3).unwrap(), &bytes[bytes.len() - 3..]);
    }

    #[test]
    fn consume_rejects_zero_and_does_not_advance() {
        let mut input = input(b"abc", 2);

        assert!(matches!(input.consume(0), Err(Error::InvalidBytesCount)));
        assert_eq!(input.peek(0).unwrap(), Some(&b'a'));
    }

    #[test]
    fn consume_beyond_eof_does_not_advance_or_return_stale_data() {
        let mut input = input(b"ab", 4);

        assert_eq!(input.consume(3).unwrap(), None);
        assert_eq!(input.current().unwrap(), Some(&b'a'));
        assert_eq!(input.consume(2).unwrap(), Some(b'a'));
        assert_eq!(input.current().unwrap(), None);
        assert_eq!(input.peek(0).unwrap(), None);
    }

    #[test]
    fn consume_exactly_to_eof_then_reports_eof() {
        let mut input = input(b"ab", 2);

        assert_eq!(input.consume(2).unwrap(), Some(b'a'));
        assert_eq!(input.current().unwrap(), None);
        assert_eq!(input.peek(0).unwrap(), None);
    }

    #[test]
    fn expect_checks_across_reads_and_consumes_only_a_full_match() {
        let mut input = input(b"xabc!", 2);

        assert_eq!(input.consume(1).unwrap(), Some(b'x'));
        assert!(matches!(input.expect(b"ab?"), Err(Error::PatternMismatch)));
        assert_eq!(input.current().unwrap(), Some(&b'a'));

        input.expect(b"abc").unwrap();
        assert_eq!(input.current().unwrap(), Some(&b'!'));
        input.expect(b"!").unwrap();
        assert_eq!(input.current().unwrap(), None);
    }

    #[test]
    fn expect_does_not_consume_on_empty_pattern_or_short_input() {
        let mut input = input(b"ab", 1);

        assert!(matches!(input.expect(b""), Err(Error::EmptyPattern)));
        assert!(matches!(input.expect(b"abc"), Err(Error::UnexpectedEof)));
        input.expect(b"ab").unwrap();
        assert_eq!(input.current().unwrap(), None);
    }

    struct ShortReader {
        bytes: Cursor<Vec<u8>>,
        max_chunk: usize,
    }

    impl Read for ShortReader {
        fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
            let limit = out.len().min(self.max_chunk);
            self.bytes.read(&mut out[..limit])
        }
    }

    #[test]
    fn handles_short_reads_until_requested_bytes_are_buffered() {
        let reader = ShortReader {
            bytes: Cursor::new(b"abcdef".to_vec()),
            max_chunk: 1,
        };
        let mut input = BufInput::with_capacity(reader, 4).unwrap();

        assert_eq!(input.peek_exact(5).unwrap(), b"abcde");
        assert_eq!(input.current().unwrap(), Some(&b'a'));
        assert_eq!(input.consume(4).unwrap(), Some(b'a'));
        assert_eq!(input.current().unwrap(), Some(&b'e'));
    }

    #[test]
    fn empty_input_is_eof_and_stays_eof() {
        let mut input = input(b"", 2);

        assert_eq!(input.current().unwrap(), None);
        assert_eq!(input.peek(10).unwrap(), None);
        assert_eq!(input.current().unwrap(), None);
    }

    #[test]
    fn failed_consume_does_not_discard_buffered_bytes() {
        let mut input = input(b"abc", 2);

        assert_eq!(input.consume(4).unwrap(), None);
        assert_eq!(input.peek_exact(3).unwrap(), b"abc");
        assert_eq!(input.current().unwrap(), Some(&b'a'));
    }

    #[test]
    fn peek_exact_into_reuses_output_without_consuming() {
        let mut input = input(b"abcdef", 3);
        let mut out = [0; 2];

        assert_eq!(input.consume(1).unwrap(), Some(b'a'));
        input.peek_exact_into(&mut out).unwrap();
        assert_eq!(&out, b"bc");
        assert!(input.carry_buffer.is_empty());

        assert_eq!(input.consume(1).unwrap(), Some(b'b'));
        input.peek_exact_into(&mut out).unwrap();
        assert_eq!(&out, b"cd");
        assert_eq!(input.current().unwrap(), Some(&b'c'));
    }

    #[test]
    fn peek_exact_into_leaves_output_and_position_unchanged_on_eof() {
        let mut input = input(b"ab", 2);
        let mut out = [b'x'; 3];

        assert!(matches!(
            input.peek_exact_into(&mut out),
            Err(Error::UnexpectedEof)
        ));
        assert_eq!(&out, b"xxx");
        input.peek_exact_into(&mut out[..2]).unwrap();
        assert_eq!(&out, b"abx");
        assert_eq!(input.current().unwrap(), Some(&b'a'));
    }

    #[test]
    fn peek_exact_into_rejects_empty_output() {
        let mut input = input(b"a", 1);

        assert!(matches!(
            input.peek_exact_into(&mut []),
            Err(Error::InvalidSliceSize)
        ));
        assert_eq!(input.current().unwrap(), Some(&b'a'));
    }

    #[test]
    fn peek_while_checks_bytes_in_order_across_reads_without_consuming() {
        let mut input = input(b"x123:rest", 2);
        let mut inspected = Vec::new();

        assert_eq!(input.consume(1).unwrap(), Some(b'x'));
        let digits = input
            .peek_while(
                |byte| {
                    inspected.push(byte);
                    byte.is_ascii_digit()
                },
                3,
            )
            .unwrap();

        assert_eq!(digits, b"123");
        assert_eq!(inspected, b"123:");
        input.expect(b"123").unwrap();
        assert_eq!(input.current().unwrap(), Some(&b':'));
    }

    #[test]
    #[allow(clippy::manual_is_ascii_check)]
    fn peek_while_rejects_a_prefix_over_the_limit_but_accepts_exact_eof() {
        let mut input = input(b"123", 1);
        let digits = |byte| matches!(byte, b'0'..=b'9');

        assert!(matches!(
            input.peek_while(digits, 2),
            Err(Error::OutputTooSmall)
        ));
        assert_eq!(input.current().unwrap(), Some(&b'1'));
        assert_eq!(input.peek_while(digits, 3).unwrap(), b"123");
        assert_eq!(input.peek_while(digits, usize::MAX).unwrap(), b"123");
    }

    #[test]
    fn peek_while_handles_an_empty_prefix_and_a_zero_limit() {
        let mut input = input(b":", 1);

        assert!(input.peek_while(|_| false, 0).unwrap().is_empty());
        assert!(matches!(
            input.peek_while(|_| true, 0),
            Err(Error::OutputTooSmall)
        ));
        input.expect(b":").unwrap();
        assert!(input.peek_while(|_| true, 0).unwrap().is_empty());
    }

    #[test]
    fn peek_pattern_matches_static_and_runtime_tables_the_same_way() {
        fn digit(byte: u8) -> bool {
            byte.is_ascii_digit()
        }

        static STATIC: Pattern = Pattern::from_static(
            &[
                &[Transition::Byte { byte: b'A', to: 1 }],
                &[Transition::Class {
                    accepts: digit,
                    to: 2,
                }],
                &[Transition::Epsilon { to: 1 }, Transition::Epsilon { to: 3 }],
                &[],
            ],
            0,
            3,
        );
        let compiled = Pattern::compile(&Rule::Sequence(vec![
            Rule::Byte(b'A'),
            Rule::Repeat(Box::new(Rule::Class(digit)), Quantifier::OneOrMore),
        ]));

        for pattern in [&STATIC, &compiled] {
            let mut matching = input(b"A123,", 1);
            assert_eq!(matching.peek_pattern(pattern, 4).unwrap().unwrap(), b"A123");
            assert_eq!(matching.current().unwrap(), Some(&b'A'));

            let mut incomplete = input(b"A,", 1);
            assert_eq!(incomplete.peek_pattern(pattern, 4).unwrap(), None);
        }
    }

    #[test]
    #[allow(clippy::manual_is_ascii_check)]
    fn peek_pattern_leaves_room_for_the_rule_after_a_repetition() {
        let digits = || Rule::Class(|byte| matches!(byte, b'0'..=b'9'));
        let pattern = Pattern::compile(&Rule::Sequence(vec![
            Rule::Repeat(Box::new(digits()), Quantifier::OneOrMore),
            digits(),
        ]));
        let mut input = input(b"x12,", 1);
        input.expect(b"x").unwrap();

        assert_eq!(input.peek_pattern(&pattern, 2).unwrap().unwrap(), b"12");
        assert_eq!(input.current().unwrap(), Some(&b'1'));
        input.expect(b"12").unwrap();
        assert_eq!(input.current().unwrap(), Some(&b','));
        assert_eq!(input.peek_pattern(&pattern, 2).unwrap(), None);
    }

    #[test]
    fn peek_pattern_does_not_fall_back_to_an_earlier_alternative() {
        let pattern = Pattern::compile(&Rule::Either(vec![
            Rule::Byte(b'a'),
            Rule::Sequence(vec![Rule::Byte(b'a'), Rule::Byte(b'b'), Rule::Byte(b'c')]),
        ]));
        for (bytes, expected) in [(b"abc,".as_slice(), b"abc".as_slice()), (b"a,", b"a")] {
            let mut input = input(bytes, 1);
            assert_eq!(input.peek_pattern(&pattern, 3).unwrap().unwrap(), expected);
        }
        let mut input = input(b"ab", 1);
        assert_eq!(input.peek_pattern(&pattern, 3).unwrap(), None);
        assert_eq!(input.current().unwrap(), Some(&b'a'));
    }

    #[test]
    fn peek_pattern_dead_alternative_does_not_hide_a_match() {
        let just_a = Pattern::compile(&Rule::Byte(b'a'));
        let a_or_dead_end = Pattern::compile(&Rule::Either(vec![
            Rule::Byte(b'a'),
            Rule::Sequence(vec![
                Rule::Byte(b'a'),
                Rule::Byte(b'b'),
                Rule::Either(vec![]), // This rule can never match.
            ]),
        ]));
        let mut input = input(b"ab,", 1);

        // An alternative that can never match should not change the result.
        for max_len in [1, 3] {
            assert_eq!(
                input.peek_pattern(&just_a, max_len).unwrap(),
                Some(vec![b'a'])
            );
            assert_eq!(
                input.peek_pattern(&a_or_dead_end, max_len).unwrap(),
                Some(vec![b'a'])
            );
        }
    }

    #[test]
    #[allow(clippy::manual_is_ascii_check)]
    fn peek_pattern_rejects_an_incomplete_fraction() {
        let digits = || {
            Rule::Repeat(
                Box::new(Rule::Class(|byte| matches!(byte, b'0'..=b'9'))),
                Quantifier::OneOrMore,
            )
        };
        let pattern = Pattern::compile(&Rule::Sequence(vec![
            digits(),
            Rule::Repeat(
                Box::new(Rule::Sequence(vec![Rule::Byte(b'.'), digits()])),
                Quantifier::Optional,
            ),
        ]));

        for bytes in [b"12.".as_slice(), b"12.,"] {
            let mut input = input(bytes, 1);
            assert_eq!(input.peek_pattern(&pattern, 8).unwrap(), None);
            assert_eq!(input.current().unwrap(), Some(&b'1'));
        }
        for (bytes, expected) in [(b"12,".as_slice(), b"12".as_slice()), (b"12.5,", b"12.5")] {
            let mut input = input(bytes, 1);
            assert_eq!(input.peek_pattern(&pattern, 8).unwrap().unwrap(), expected);
        }
    }

    #[test]
    fn peek_pattern_handles_empty_matches_and_epsilon_cycles() {
        let pattern = Pattern::compile(&Rule::Repeat(
            Box::new(Rule::Repeat(
                Box::new(Rule::Byte(b'a')),
                Quantifier::Optional,
            )),
            Quantifier::ZeroOrMore,
        ));
        let mut input = input(b"aa!", 1);

        assert_eq!(input.peek_pattern(&pattern, 2).unwrap().unwrap(), b"aa");
        input.expect(b"aa").unwrap();
        assert_eq!(input.peek_pattern(&pattern, 0).unwrap(), Some(Vec::new()));
        assert_eq!(
            input
                .peek_pattern(&Pattern::compile(&Rule::Either(vec![])), 0)
                .unwrap(),
            None
        );
    }

    #[test]
    fn peek_pattern_distinguishes_an_exact_limit_from_a_possible_longer_match() {
        let pattern = Pattern::compile(&Rule::Either(vec![
            Rule::Byte(b'a'),
            Rule::Sequence(vec![Rule::Byte(b'a'), Rule::Byte(b'b'), Rule::Byte(b'c')]),
        ]));
        let mut input = input(b"abc!", 1);

        assert!(matches!(
            input.peek_pattern(&pattern, 1),
            Err(Error::OutputTooSmall)
        ));
        assert_eq!(input.available(), 2);
        assert_eq!(input.current().unwrap(), Some(&b'a'));
        assert_eq!(input.peek_pattern(&pattern, 3).unwrap().unwrap(), b"abc");
        // A terminal match doesn't need to read beyond its last byte.
        assert_eq!(input.available(), 3);
    }

    #[test]
    fn peek_until_respects_limit_and_returns_an_owned_prefix() {
        let mut input = input(b"key::value", 1);

        assert!(matches!(
            input.peek_until(b"::", 2),
            Err(Error::OutputTooSmall)
        ));
        assert_eq!(input.available(), 4);

        let bytes = input.peek_until(b"::", 3).unwrap().unwrap();
        input.expect(b"key").unwrap();
        assert_eq!(bytes, b"key");
        assert_eq!(input.current().unwrap(), Some(&b':'));
        assert_eq!(input.peek_until(b"::", 0).unwrap(), Some(Vec::new()));
    }

    #[test]
    fn peek_until_does_not_allocate_for_the_limit() {
        let mut input = input(b"a::b", 1);

        assert_eq!(input.peek_until(b"::", usize::MAX).unwrap().unwrap(), b"a");
        assert_eq!(input.peek_until(b"!", usize::MAX).unwrap(), None);
        assert_eq!(input.current().unwrap(), Some(&b'a'));
    }

    #[test]
    fn peek_until_into_finds_first_match_across_reads_without_consuming() {
        let mut input = input(b"xkey::value::", 5);
        let mut out = [b'?'; 8];

        assert_eq!(input.consume(1).unwrap(), Some(b'x'));
        assert_eq!(input.peek_until_into(&mut out, b"::").unwrap(), Some(3));
        assert_eq!(&out, b"key?????");
        assert_eq!(input.current().unwrap(), Some(&b'k'));
        assert_eq!(input.consume(3).unwrap(), Some(b'k'));
        assert_eq!(input.peek_exact(2).unwrap(), b"::");
    }

    #[test]
    fn peek_until_into_accepts_matches_at_both_output_boundaries() {
        let mut input = input(b"aaaaab", 1);
        let mut out = [b'?'; 2];

        assert_eq!(input.peek_until_into(&mut out, b"aaab").unwrap(), Some(2));
        assert_eq!(&out, b"aa");
        assert_eq!(input.consume(2).unwrap(), Some(b'a'));
        assert_eq!(input.peek_until_into(&mut [], b"aaab").unwrap(), Some(0));
        assert_eq!(input.current().unwrap(), Some(&b'a'));
    }

    #[test]
    fn peek_until_into_reports_eof_with_partial_pattern() {
        let mut input = input(b"key:", 2);
        let mut out = [b'?'; 3];

        assert_eq!(input.peek_until_into(&mut out, b"::").unwrap(), None);
        assert_eq!(&out, b"???");
        assert_eq!(input.peek_exact(4).unwrap(), b"key:");
    }

    #[test]
    fn peek_until_into_stops_when_the_output_limit_is_reached() {
        let mut input = input(b"key::value", 1);
        let mut out = [b'?'; 2];

        assert!(matches!(
            input.peek_until_into(&mut out, b"::"),
            Err(Error::OutputTooSmall)
        ));
        assert_eq!(&out, b"??");
        assert_eq!(input.available(), 4);
        assert_eq!(input.current().unwrap(), Some(&b'k'));

        let mut larger = [0; 3];
        assert_eq!(input.peek_until_into(&mut larger, b"::").unwrap(), Some(3));
        assert_eq!(&larger, b"key");
    }

    #[test]
    fn peek_until_into_rejects_an_empty_pattern() {
        let mut input = input(b"a", 1);
        let mut out = *b"?";

        assert!(matches!(
            input.peek_until_into(&mut out, b""),
            Err(Error::EmptyPattern)
        ));
        assert_eq!(&out, b"?");
        assert_eq!(input.available(), 0);
    }

    struct ErrorOnceReader {
        bytes: Cursor<&'static [u8]>,
        error: Option<io::ErrorKind>,
    }

    impl Read for ErrorOnceReader {
        fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
            if self.bytes.position() != 0
                && let Some(kind) = self.error.take()
            {
                return Err(kind.into());
            }
            self.bytes.read(out)
        }
    }

    #[test]
    #[allow(clippy::manual_is_ascii_check)]
    fn peek_while_can_retry_after_an_io_error_at_the_limit() {
        let reader = ErrorOnceReader {
            bytes: Cursor::new(b"12:"),
            error: Some(io::ErrorKind::WouldBlock),
        };
        let mut input = BufInput::with_capacity(reader, 2).unwrap();
        let digits = |byte| matches!(byte, b'0'..=b'9');

        assert!(matches!(
            input.peek_while(digits, 2),
            Err(Error::IO(error)) if error.kind() == io::ErrorKind::WouldBlock
        ));
        assert_eq!(input.current().unwrap(), Some(&b'1'));
        assert_eq!(input.peek_while(digits, 2).unwrap(), b"12");
    }

    #[test]
    fn peek_until_into_can_retry_after_an_io_error() {
        let reader = ErrorOnceReader {
            bytes: Cursor::new(b"key::value"),
            error: Some(io::ErrorKind::WouldBlock),
        };
        let mut input = BufInput::with_capacity(reader, 2).unwrap();
        let mut out = [b'?'; 3];

        assert!(matches!(
            input.peek_until_into(&mut out, b"::"),
            Err(Error::IO(error)) if error.kind() == io::ErrorKind::WouldBlock
        ));
        assert_eq!(&out, b"???");
        assert_eq!(input.current().unwrap(), Some(&b'k'));
        assert_eq!(input.peek_until_into(&mut out, b"::").unwrap(), Some(3));
        assert_eq!(&out, b"key");
    }

    #[test]
    fn retry_after_io_error_preserves_unread_bytes() {
        let reader = ErrorOnceReader {
            bytes: Cursor::new(b"abcdef"),
            error: Some(io::ErrorKind::WouldBlock),
        };
        let mut input = BufInput::with_capacity(reader, 3).unwrap();
        let mut out = [b'x'; 5];

        assert_eq!(input.consume(1).unwrap(), Some(b'a'));
        assert!(matches!(
            input.peek_exact_into(&mut out),
            Err(Error::IO(error)) if error.kind() == io::ErrorKind::WouldBlock
        ));
        assert_eq!(&out, b"xxxxx");
        assert_eq!(input.current().unwrap(), Some(&b'b'));

        input.peek_exact_into(&mut out).unwrap();
        assert_eq!(&out, b"bcdef");
        assert_eq!(input.consume(5).unwrap(), Some(b'b'));
        assert_eq!(input.current().unwrap(), None);
    }

    #[test]
    fn retries_interrupted_refill_without_losing_or_duplicating_bytes() {
        let reader = ErrorOnceReader {
            bytes: Cursor::new(b"abcdef"),
            error: Some(io::ErrorKind::Interrupted),
        };
        let mut input = BufInput::with_capacity(reader, 3).unwrap();

        assert_eq!(input.consume(1).unwrap(), Some(b'a'));
        assert_eq!(input.peek_exact(5).unwrap(), b"bcdef");
        assert_eq!(input.current().unwrap(), Some(&b'b'));
    }

    #[test]
    fn rejects_zero_capacity() {
        let result = BufInput::with_capacity(Cursor::new(Vec::<u8>::new()), 0);

        assert!(matches!(result, Err(Error::InvalidCapacity)));
    }
}
