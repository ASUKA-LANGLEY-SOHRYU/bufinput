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

## API at a glance

| Method | Behavior |
| --- | --- |
| `new(reader)` | Creates an input with an 8 KiB read buffer. |
| `with_capacity(reader, capacity)` | Creates an input with a custom read buffer size. |
| `current()` | Returns the current byte without consuming it. |
| `peek(offset)` | Returns the byte at a zero-based offset without consuming it. |
| `peek_exact(count)` | Copies exactly `count` bytes into a new `Vec<u8>` without consuming them. |
| `peek_exact_into(out)` | Fills a caller-provided slice without consuming bytes or allocating a result vector. |
| `consume(count)` | Advances by `count` bytes and returns the first byte consumed. If too few bytes remain, returns `Ok(None)` and leaves the position unchanged. |

`current()` and `peek()` return `Ok(None)` when the requested byte is at or past EOF. The exact lookahead methods return `Error::UnexpectedEof` if there are too few bytes. If `peek_exact_into()` returns an error, the output slice is unchanged.

The read buffer size does not limit lookahead. When a request crosses the buffer boundary, `BufInput` preserves any unread bytes in a secondary buffer before refilling the primary buffer.

## Tests

```sh
cargo test
```
