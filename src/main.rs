mod agent;
mod app;
mod console;
mod gpu;
mod runtime;
mod tools;
use anyhow::{Context, Result};
fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    if let Some(i) = args.iter().position(|s| s == "--workspace") {
        std::env::set_current_dir(args.get(i + 1).context("--workspace needs a directory")?)?;
    }
    std::fs::create_dir_all(".local")?;
    if args.iter().any(|s| s == "--help") {
        println!("Field native\n  cargo run -- [--workspace DIR] [--renderer FILE]\n  --render FILE --output PNG [--frames N]   GPU render without a window\nPrompt commands: /new /reset /inspect /sdf /resume /capture /load PATH /help");
        return Ok(());
    }
    if args.iter().any(|s| s == "--agent-smoke") {
        return agent_smoke();
    }
    if let Some(i) = args.iter().position(|s| s == "--render") {
        let script = runtime::Script::read(args.get(i + 1).context("--render needs a JS file")?)?;
        let output = args
            .iter()
            .position(|s| s == "--output")
            .and_then(|i| args.get(i + 1))
            .context("--output needs a PNG path")?;
        let frames = args
            .iter()
            .position(|s| s == "--frames")
            .and_then(|i| args.get(i + 1))
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(1);
        let (tx, _) = crossbeam_channel::unbounded();
        let engine = runtime::Engine::from_script(gpu::Gpu::headless(960, 640)?, &script, tx)?;
        for i in 0..frames {
            engine.frame(i as f64 / 60.)?;
        }
        std::fs::write(output, engine.snapshot()?)?;
        println!("Rendered {frames} frames to {output}");
        return Ok(());
    }
    let source = args
        .iter()
        .position(|s| s == "--renderer")
        .and_then(|i| args.get(i + 1))
        .map(runtime::Script::read)
        .transpose()?
        .map(|script| script.path);
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("Field")
            .with_inner_size([1100., 760.]),
        ..Default::default()
    };
    eframe::run_native(
        "Field",
        options,
        Box::new(move |cc| Ok(Box::new(app::App::new(cc, source)))),
    )
    .map_err(|e| anyhow::anyhow!("{e}"))
}

fn agent_smoke() -> Result<()> {
    use std::time::{Duration, Instant};
    let gpu = gpu::Gpu::headless(320, 240)?;
    let (tx, notices) = crossbeam_channel::unbounded();
    let runtime = runtime::spawn(gpu.device, gpu.queue, tx);
    let (tx, events) = crossbeam_channel::unbounded();
    let agent = agent::spawn(runtime.clone(), tx);
    agent.tx.send(agent::CommandIn::Submit("This is an integration smoke test. Use install_renderer with path examples/dots.js to load the renderer from disk. Also use evaluate_js with path examples/inspect-state.js and include FILE_OK in your final reply. Then use evaluate_js to return {answer:6*7,fontBytes:api.font.pixels.length,docs:api.help('gpu.submit').includes('Batched encoder')}. Then use evaluate_js to console.warn('NATIVE_CONSOLE_SMOKE') and read_console to verify that warning is recorded. Finally reply NATIVE_SMOKE_OK CONSOLE_OK plus the returned values. Do not change source files.".into()))?;
    let start = Instant::now();
    let mut busy = false;
    let mut steered = false;
    let mut text = String::new();
    let result = (|| -> Result<()> {
        while start.elapsed() < Duration::from_secs(120) {
            if let Ok(event) = events.recv_timeout(Duration::from_millis(50)) {
                match event {
                    agent::Event::Text(delta) => {
                        print!("{delta}");
                        text.push_str(&delta);
                    }
                    agent::Event::Error(error) => anyhow::bail!("{error}"),
                    agent::Event::Status { busy: active, .. } => {
                        if active {
                            busy = true;
                        }
                        if busy && !active {
                            anyhow::ensure!(
                                text.contains("NATIVE_SMOKE_OK")
                                    && text.contains("STEER_OK")
                                    && text.contains("CONSOLE_OK")
                                    && text.contains("FILE_OK"),
                                "Agent did not return smoke marker: {text}"
                            );
                            println!();
                            return Ok(());
                        }
                    }
                    _ => {}
                }
            }
            // A followup submitted before initialization finishes exercises startup steering.
            if !steered && start.elapsed() > Duration::from_millis(10) {
                agent.tx.send(agent::CommandIn::Submit(
                    "For this smoke test, include STEER_OK in your final reply as well.".into(),
                ))?;
                steered = true;
            }
            while let Ok(notice) = notices.try_recv() {
                if let runtime::Notice::Error(error) = notice {
                    anyhow::bail!("{error}");
                }
            }
        }
        anyhow::bail!("Agent smoke test timed out")
    })();
    let _ = agent.tx.send(agent::CommandIn::Shutdown);
    let _ = runtime
        .host(runtime::HostCommand::Shutdown)
        .recv_timeout(Duration::from_secs(3));
    result
}
