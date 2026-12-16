//! Ready-made byte predicates for [`BufInput::peek_while`](crate::BufInput::peek_while).
//!
//! Enable `core-alphabets` for basic ASCII predicates, `http-alphabets`
//! for HTTP field syntax, or `json-alphabets` for JSON lexical syntax.
//! Both protocol features include `core-alphabets`; `full` enables all three.
//! These predicates operate on individual bytes.
//!
//! ```
//! use bufinput::{BufInput, alphabet::core::digit};
//!
//! let mut input = BufInput::new(&b"2019-08-03"[..]);
//! assert_eq!(input.peek_while(digit, 4).unwrap(), b"2019");
//! ```

#[cfg(feature = "core-alphabets")]
pub mod core;

#[cfg(feature = "http-alphabets")]
pub mod http;

#[cfg(feature = "json-alphabets")]
pub mod json;
