# Vendored crates

| Crate | Source | License | Local changes |
| --- | --- | --- | --- |
| `sevenz-rust2` | [crates.io 0.24.2](https://crates.io/crates/sevenz-rust2/0.24.2) | Apache-2.0 | `Cargo.toml`, `src/encoder.rs` and `src/encoder_options.rs` use the FastLZMA2 port below |
| `fastlzma2-core-rust` | Adapter for the crate below | BSD-3-Clause | Written for this use |
| `fastlzma2-rust` | Safe Rust port derived from [FastLZMA2](https://github.com/conor42/fast-lzma2) | BSD-3-Clause | Written for this use |

To update `sevenz-rust2`, unpack the new release and reapply the changes in the three files listed.
`src/` in this repository depends only on `sevenz-rust2`. Run each FastLZMA2 crate's own tests with
`cargo test --release --locked` from its folder.
