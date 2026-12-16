# bufinput

[Русская версия](README.ru.md)

`bufinput` is a Rust library for buffered byte input with lookahead. It is designed for lexers and parsers that need to inspect upcoming bytes before deciding how many to consume. It provides the input layer; tokenization is left to the caller.

`BufInput` wraps any `std::io::Read` source. Lookahead may read ahead from the source, but it does not advance the logical input position. The library has no external dependencies.

## Example

```rust
use bufinput::BufInput;

let mut input = BufInput::with_capacity(&b"abc"[..], 2).unwrap();
let mut bytes = [0; 3];

input.peek_exact_into(&mut bytes).unwrap();
assert_eq!(&bytes, b"abc"); // Lookahead crosses the read buffer boundary.
assert_eq!(input.consume(2).unwrap(), Some(b'a'));
assert_eq!(input.current().unwrap(), Some(&b'c'));
```

To look ahead to a multi-byte delimiter:

```rust
use bufinput::BufInput;

let mut input = BufInput::with_capacity(&b"key::value"[..], 2).unwrap();
let mut bytes = [0; 8];
let n = input.peek_until_into(&mut bytes, b"::").unwrap().unwrap();
assert_eq!(&bytes[..n], b"key");
assert_eq!(input.current().unwrap(), Some(&b'k'));
```

## API at a glance

| Method | Behavior |
| --- | --- |
| `new(reader)` | Creates an input with an 8 KiB read buffer. |
| `with_capacity(reader, capacity)` | Creates an input with a custom read buffer size. |
| `current()` | Returns the current byte without consuming it. |
| `peek(offset)` | Returns the byte at a zero-based offset without consuming it. |
| `peek_exact(count)` | Copies exactly `count` bytes into a new `Vec<u8>` without consuming them. |
| `peek_exact_into(out)` | Fills a caller-provided slice without consuming bytes or allocating a result vector. |
| `peek_until(pattern, max_len)` | Returns the bytes before the first match as `Ok(Some(Vec<u8>))`, without consuming them. The result is limited to `max_len` bytes, excluding the pattern. |
| `peek_until_into(out, pattern)` | Copies bytes before the first match into `out` without consuming them and returns `Ok(Some(n))` with the number copied. |
| `peek_while(accepts, max_len)` | Returns consecutive bytes accepted by a predicate, without consuming them. |
| `consume(count)` | Advances by `count` bytes and returns the first byte consumed. If too few bytes remain, returns `Ok(None)` and leaves the position unchanged. |
| `expect(pattern)` | Consumes the next bytes if they match `pattern` and returns `Ok(())`. A mismatch returns `Error::PatternMismatch`. Any error leaves the position unchanged. |

`current()` and `peek()` return `Ok(None)` when the requested byte is at or past EOF. The exact lookahead methods return `Error::UnexpectedEof` if there are too few bytes. If `peek_exact_into()` returns an error, the output slice is unchanged.

`peek_until_into()` checks match offsets up to and including `out.len()`. A match at the current position returns `Ok(Some(0))`. If EOF leaves too few bytes to check the next offset, it returns `Ok(None)`; if all allowed offsets are checked without a match, it returns `Error::OutputTooSmall`. An empty pattern returns `Error::EmptyPattern`. On `Ok(None)` or any error, `out` is unchanged.

`peek_until()` uses `max_len` in place of `out.len()` and follows the same search rules. It returns an empty vector for a match at the current position and only allocates the result after finding a match.

`peek_while()` takes a byte predicate (`FnMut(u8) -> bool`) and stops at the first rejected byte or EOF. If the prefix is exactly `max_len` bytes, it checks one more byte: another accepted byte returns `Error::OutputTooSmall` instead of a truncated result. If no bytes are accepted, it returns an empty vector.

The read buffer size does not limit lookahead. When a request crosses the buffer boundary, `BufInput` preserves any unread bytes in a secondary buffer before refilling the primary buffer.

## Optional byte alphabets

`peek_while()` works with custom predicates without any features. To use the built-in HTTP predicates, enable `http-alphabets` in the consuming project's `Cargo.toml`:

```toml
[dependencies]
bufinput = { version = "2", features = ["http-alphabets"] }
```

```rust
use bufinput::{BufInput, alphabet::http::token};

let mut input = BufInput::new(&b"Content-Type: text/plain"[..]);
assert_eq!(input.peek_while(token, 64).unwrap(), b"Content-Type");
```

| Feature | Predicates |
| --- | --- |
| `core-alphabets` | `alphabet::core`: `alpha`, `digit`, `hexdig`, `sp`, `htab`, and `vchar`. |
| `http-alphabets` | `alphabet::http`: `token`, `whitespace`, `obs_text`, `qdtext`, and `quoted_pair_byte`. Also enables `core-alphabets`. |
| `json-alphabets` | `alphabet::json`: `whitespace`, `unescaped_string_byte`, `simple_escape`, and `nonzero_digit`. Also enables `core-alphabets`. |
| `full` | Enables all alphabet features. |

JSON predicates classify bytes; UTF-8 and the structure of escapes and numbers must still be validated by the parser.

## Tests

```sh
cargo test
cargo test --features full
```
