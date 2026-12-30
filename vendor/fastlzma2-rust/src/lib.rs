//! Safe FastLZMA2-derived encoder used by the vendored 7z writer.
//! Uses a radix matcher, fast/optimal/hybrid parsers and owned streaming workers.
#![forbid(unsafe_code)]

pub mod radix;
pub mod range;
pub mod encoder;
pub mod stream;
mod prices;

