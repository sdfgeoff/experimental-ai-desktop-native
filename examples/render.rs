//! Developer utility. The Field application's only argument is its config path.
use anyhow::{Context, Result};
use field_native::{
    gpu::Gpu,
    runtime::{Engine, Script},
};
fn main() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    anyhow::ensure!(
        (2..=3).contains(&args.len()),
        "Usage: cargo run --example render -- SCRIPT.js OUTPUT.png [FRAMES]"
    );
    let script = Script::read(&args[0])?;
    let frames = args
        .get(2)
        .map(|s| {
            s.to_str()
                .context("Frame count must be UTF-8")?
                .parse::<u32>()
                .context("Invalid frame count")
        })
        .transpose()?
        .unwrap_or(1);
    let (tx, _) = crossbeam_channel::unbounded();
    let engine = Engine::from_script(Gpu::headless(960, 640)?, &script, tx)?;
    for i in 0..frames {
        engine.frame(i as f64 / 60.)?;
    }
    std::fs::write(&args[1], engine.snapshot()?)?;
    println!(
        "Rendered {frames} frames to {}",
        std::path::Path::new(&args[1]).display()
    );
    Ok(())
}
