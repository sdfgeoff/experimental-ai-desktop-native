mod agent;
mod app;
mod config;
use anyhow::{Context, Result};

fn main() -> Result<()> {
    let workspace = config::workspace_from_args(std::env::args_os().skip(1))?;
    std::env::set_current_dir(&workspace)
        .with_context(|| format!("Cannot enter workspace {}", workspace.display()))?;
    field_native::runtime::prepare_workspace(&workspace)?;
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
        Box::new(|cc| Ok(Box::new(app::App::new(cc)))),
    )
    .map_err(|e| anyhow::anyhow!("{e}"))
}

#[cfg(test)]
mod smoke {
    use super::agent;
    use anyhow::Result;
    use field_native::{gpu, runtime};
    fn agent_smoke() -> Result<()> {
        use std::time::{Duration, Instant};
        runtime::prepare_workspace(std::env::current_dir()?)?;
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

    #[test]
    #[ignore = "uses the installed Codex account; run explicitly with --ignored --test-threads=1"]
    fn codex_smoke() -> Result<()> {
        let previous = std::env::current_dir()?;
        let workspace = std::env::var_os("FIELD_SMOKE_WORKSPACE")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| previous.join(".local/tests/codex-smoke"));
        std::fs::create_dir_all(workspace.join("examples"))?;
        std::fs::write(
            workspace.join("examples/dots.js"),
            include_str!("../examples/dots.js"),
        )?;
        std::fs::write(
            workspace.join("examples/inspect-state.js"),
            include_str!("../examples/inspect-state.js"),
        )?;
        struct Restore(std::path::PathBuf);
        impl Drop for Restore {
            fn drop(&mut self) {
                let _ = std::env::set_current_dir(&self.0);
            }
        }
        let _restore = Restore(previous);
        std::env::set_current_dir(workspace)?;
        agent_smoke()
    }
}
