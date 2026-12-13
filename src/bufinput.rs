use std::{fmt, io::Read};

/// Buffered byte input with lookahead over a reader.
///
/// Lookahead can read ahead from the underlying reader while leaving the
/// logical position unchanged. Only [`consume`](Self::consume) advances that
/// position. If a reader returns zero bytes, this input treats it as EOF.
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
    /// The consume count was zero or the peek offset was `usize::MAX`.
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
        self.position += count;
        if self.position >= self.carry_buffer.len() {
            self.position -= self.carry_buffer.len();
            self.carry_buffer.clear();
        }

        Ok(Some(first))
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
