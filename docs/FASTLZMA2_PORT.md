# FastLZMA2 safe Rust implementation

ArchComp now uses `vendor/fastlzma2-rust` through the API-compatible
`vendor/fastlzma2-core-rust` adapter. Both crates enforce `#![forbid(unsafe_code)]`.
The previous pointer-based translation has been removed from the source. No
FastLZMA2 C library is built or linked. This statement covers these two encoder
crates, not every dependency or Android integration in the application.

## Implementation and provenance

The safe implementation derives from FastLZMA2 revision
`967306d39daacf9a14ad923c86fa7f9c4552b59b`:
https://github.com/conor42/fast-lzma2
Original BSD and public-domain attribution is retained.

All ten presets use safe range coding, probability prices, radix matching and
fast (1–2), optimal (3–5), or hybrid (6–10) parsing. The hybrid strategy adds a
bounded short-match hash chain. Workers own their buffers; results are written
in input order. Dictionary overlap retains history between blocks, including
unaligned flushes. Cancellation joins workers and output errors poison the writer.

This is a safe reimplementation, not a byte-identical translation. Its bounded
optimal graph, price refresh, reference-style radix matcher and block scheduling
differ from upstream. It creates a worker per block rather than retaining the
original thread pool. Work is parallel across blocks, not within one radix table.
The C implementation remains a development compatibility oracle only.

## Memory and integration

FastLZMA2 is the fresh-install default; existing compression selections are
preserved. Store is uncompressed. App levels map to presets 1/3/5/7/10. Automatic
parallelism uses up to two available workers. Requested workers are reduced to
fit the memory budget. The app budget is 512 MiB, or 1 GiB with Force Allow All
Compression Levels. The dictionary advertised in 7z is a decoder upper bound;
large presets may use smaller blocks to fit this budget. These are conservative
owned-buffer estimates, not a hard process-wide memory cap.

## Verification (2026-11-08)

- 22 Rust tests passed across the two crates: matcher correctness, all levels,
  worker counts, short writes, flush/continue, cancellation, failed output,
  invalid options, dictionary boundaries and the 2 MiB LZMA2 chunk limit.
- 240 streams decoded correctly with both upstream's decoder and Python liblzma.
  92 outputs differed byte-for-byte from upstream, as expected for this rewrite.
- 24 7z archives passed the Rust reader and official 7-Zip: levels 1/5/10,
  solid/non-solid, AES, encrypted/plain headers, Unicode and empty files.
- Android ARM64 release build and signature verification passed. A level-10,
  four-worker encoder run on Thor decoded independently to the original
  2,539,520-byte input. Version code 27 was installed and launched successfully.
- In the synthetic differential corpus, Rust probes took 28.29 seconds versus
  13.32 seconds for C; total output was 10,444,882 versus 13,837,387 bytes.
  These include process startup, repeated corpora and a 1 MiB dictionary override.
  They are not representative phone benchmarks. Performance tuning remains;
  safe Rust itself does not require this speed difference.

The safe conversion is complete for ArchComp's encoding API. The Experimental
label tied to unsafe code is removed. This is bounded correctness testing, not
an independent security audit or proof against every possible input.

## Reproducing checks

Run `cargo test --release --manifest-path vendor/fastlzma2-rust/Cargo.toml` and
`cargo test --release --manifest-path vendor/fastlzma2-core-rust/Cargo.toml`.
The core crate's `tests/differential_streams.py` compares the stream probe with
upstream; `--require-identical` is available when investigating bitstream changes
and is not expected to pass for this implementation. The
`examples/fastlzma2_7z_check.rs` example produces the 24 archive combinations.
