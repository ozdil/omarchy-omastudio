# Fuzzing OmaStudio Engine Parsers

This directory holds standalone [`cargo-fuzz`](https://rust-fuzz.github.io/book/cargo-fuzz.html) (`libfuzzer-sys`) targets covering OmaStudio's untrusted-input parsers:

| Target | Covered Parsers |
| --- | --- |
| `xmp_parse` | Adobe/Darktable XMP sidecar XML parsing (`xmp::parse`) and round-trip serialization (`xmp::write`) |
| `fuji_parsers` | Fujifilm binary JPEG/MakerNote parsing (`fuji::makernote`), `.FP1` XML profiles (`fuji::fp1`), and text recipes (`fuji::text`) |
| `medium_format_parsers` | Hasselblad binary HBLM v2 wire framing (`medium_format::hblm::decode_v2`) and Lensfun XML database parsing (`medium_format::lens::parse_lensfun`) |
| `recipe_json` | Untrusted JSON `Recipe` deserialization, tone-curve LUT construction (`pipeline::curves::Curves::from_recipe`), and XMP export |

## Running locally

`cargo-fuzz` requires a nightly Rust toolchain and `cargo-fuzz` installed:

```bash
rustup toolchain install nightly
cargo install cargo-fuzz

# Run a single target (Ctrl+C to stop, or pass -max_total_time=60)
cargo +nightly fuzz run xmp_parse -- -max_total_time=60
cargo +nightly fuzz run fuji_parsers -- -max_total_time=60
cargo +nightly fuzz run medium_format_parsers -- -max_total_time=60
cargo +nightly fuzz run recipe_json -- -max_total_time=60
```

This package is intentionally excluded from the root Cargo workspace (`exclude = ["fuzz"]`) so standard builds, tests, and `cargo audit` on stable Rust do not pull `libfuzzer-sys`.
