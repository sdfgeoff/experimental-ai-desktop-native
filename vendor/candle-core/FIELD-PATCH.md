# Field dependency patch

Candle core 0.11.0 from crates.io, https://github.com/huggingface/candle (MIT OR Apache-2.0).

Only change: switch the tokenizers dependency feature from `onig` (C Oniguruma) to `fancy-regex` (Rust), matching Candle 0.11.1. Keep 0.11.0 because 0.11.1 calls `__cpuid_count` without an unsafe block, which does not compile with Field’s Rust 1.94.1. This keeps the speech implementation in Rust without changing the machine’s compiler.
