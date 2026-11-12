# Vendored phonon-rs 0.1.3

Source: https://crates.io/crates/phonon-rs/0.1.3 (https://github.com/apiplant/phonon-rs).
Upstream commit: `4991c42f56454f22617483db8ec0d27c08cd1c26`. Apache-2.0; see LICENSE and UPSTREAM.md. This is an independent Rust/Candle implementation of Fermion Research's Phonon-2, not Fermion's Python runtime.

Field disables all default features and enables only microphone capture. Local changes: replace native libzstd with the pure Rust ruzstd decoder, expose in-memory archive loading on native platforms, pin Candle to 0.11.0 for compatibility with Field’s Rust 1.94.1 toolchain, surface capture errors to the host, and build only an rlib. Inference, feature extraction, resampling and model decompression are Rust; microphone capture uses the operating system audio API through cpal. No Python, ONNX Runtime, libtorch, CUDA, or separate server is used.
