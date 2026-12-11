//! Safe Rust FastLZMA2-derived encoder with bounded streaming workers.
#![forbid(unsafe_code)]
mod stream;
pub use stream::{Options,Writer};
