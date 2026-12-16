#[cfg(any(
    feature = "http-alphabets",
    feature = "json-alphabets",
    feature = "core-alphabets"
))]
pub mod alphabet;
mod bufinput;

pub use bufinput::BufInput;
pub use bufinput::Error;
