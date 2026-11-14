use field_native::{
    gpu::Gpu,
    renderer_process,
    runtime::{self, HostCommand, Notice},
};
use serde_json::{json, Value};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

fn worker_executable() -> PathBuf {
    std::env::var_os("FIELD_RENDERER_TEST_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_BIN_EXE_field-native")))
}

#[test]
fn renderer_process_death_preserves_host_console_and_can_be_repaired() {
    let workspace = std::env::current_dir()
        .unwrap()
        .join(".local/tests/process-boundary");
    let _ = std::fs::remove_dir_all(&workspace);
    std::fs::create_dir_all(&workspace).unwrap();
    runtime::prepare_workspace(&workspace).unwrap();
    let script = workspace.join("desktop.js");
    std::fs::write(&script,"api.state.marker=42; api.onFrame(()=>api.gpu.submit([{op:'render',attachment:{view:0,clearValue:[0.1,0.2,0.3,1]},commands:[]}]))").unwrap();
    let gpu = Gpu::headless(32, 32).unwrap();
    let (tx, notices) = crossbeam_channel::unbounded();
    let client = renderer_process::spawn(
        gpu.device,
        gpu.queue,
        tx,
        worker_executable(),
        workspace.clone(),
    );
    fn call(client: &runtime::Client, name: &str, args: Value) -> Value {
        client
            .request(name, args)
            .recv_timeout(Duration::from_secs(30))
            .unwrap()
    }
    let installed = call(&client, "install_renderer", json!({"path":script}));
    assert_eq!(installed["ok"], true, "{installed}");
    client.frame().unwrap();
    let info = call(&client, "get_runtime", json!({}));
    assert_eq!(info["result"]["state"]["marker"], 42);
    let pid = info["result"]["workerPid"].as_u64().unwrap();
    assert_ne!(pid, std::process::id() as u64);
    let timing = Instant::now();
    for _ in 0..20 {
        let result = client
            .host(HostCommand::Frame)
            .recv_timeout(Duration::from_secs(5))
            .unwrap();
        assert_eq!(result["ok"], true);
    }
    println!(
        "RGBA frame transfer including GPU readback/upload: {:.2} ms/frame",
        timing.elapsed().as_secs_f64() * 1000. / 20.
    );
    let in_flight = client.request(
        "evaluate_js",
        json!({"code":"console.log('busy-before-crash'); while(true){}"}),
    );
    let waiting = Instant::now();
    loop {
        let console = call(&client, "read_console", json!({}));
        if console["result"]["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["message"] == "busy-before-crash")
        {
            break;
        }
        assert!(waiting.elapsed() < Duration::from_secs(3));
        std::thread::sleep(Duration::from_millis(5));
    }
    let frame_started = Instant::now();
    client.frame().unwrap();
    assert!(
        frame_started.elapsed() < Duration::from_millis(100),
        "Native UI must not wait for a busy renderer"
    );
    // Killing a helper exercises the same EOF/exit-status path as a native segfault, without dumping a huge core in routine tests.
    assert!(std::process::Command::new("kill")
        .args(["-KILL", &pid.to_string()])
        .status()
        .unwrap()
        .success());
    let start = Instant::now();
    let mut last_canvas = None;
    loop {
        match notices.recv_timeout(Duration::from_secs(10)).unwrap() {
            Notice::Target(target) => last_canvas = Some(target),
            Notice::Error(message) if message.contains("SIGKILL") => break,
            _ => {}
        }
    }
    assert!(last_canvas.is_some());
    assert!(start.elapsed() < Duration::from_secs(5));
    let failed = in_flight.recv_timeout(Duration::from_secs(3)).unwrap();
    assert_eq!(failed["ok"], false);
    assert!(
        failed["error"].as_str().unwrap().contains("SIGKILL"),
        "{failed}"
    );
    // Host frames still acknowledge and inspection/console remain available while stopped.
    client.frame().unwrap();
    assert_eq!(
        call(&client, "get_runtime", json!({}))["result"]["running"],
        false
    );
    let console = call(&client, "read_console", json!({}));
    assert!(console["result"]["entries"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["message"].as_str().unwrap().contains("SIGKILL")));
    let reports = std::fs::read_dir(workspace.join(".local/crashes"))
        .unwrap()
        .count();
    assert!(reports > 0);
    let capture = workspace.join("frozen-canvas.png");
    let captured = client
        .host(HostCommand::Capture(capture.clone()))
        .recv_timeout(Duration::from_secs(3))
        .unwrap();
    assert_eq!(captured["ok"], true, "{captured}");
    assert!(capture.exists());
    let resume = client
        .host(HostCommand::Resume)
        .recv_timeout(Duration::from_secs(3))
        .unwrap();
    assert_eq!(
        resume["ok"], false,
        "A dead process needs a replacement renderer, not a silently ignored resume"
    );
    let repaired = call(&client, "install_renderer", json!({"path":script}));
    assert_eq!(repaired["ok"], true, "{repaired}");
    let info = call(&client, "get_runtime", json!({}));
    assert_eq!(info["result"]["state"]["marker"], 42);
    assert_ne!(info["result"]["workerPid"], json!(pid));
    // Console history is owned by the supervisor, not lost with the child.
    assert!(
        call(&client, "read_console", json!({}))["result"]["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["message"].as_str().unwrap().contains("SIGKILL"))
    );
    client
        .host(HostCommand::Shutdown)
        .recv_timeout(Duration::from_secs(3))
        .unwrap();
}

/// Manual regression for a shader that faults the installed driver. Keep this
/// ignored: normal CI must not require a buggy GPU or produce system core dumps.
#[test]
#[ignore = "set FIELD_CRASH_REPRO to a minimal renderer and disable core dumps in the test shell"]
fn native_shader_segfault_is_contained() {
    let script =
        PathBuf::from(std::env::var_os("FIELD_CRASH_REPRO").expect("Set FIELD_CRASH_REPRO"));
    let workspace = std::env::current_dir()
        .unwrap()
        .join(".local/tests/native-driver-crash");
    let _ = std::fs::remove_dir_all(&workspace);
    std::fs::create_dir_all(&workspace).unwrap();
    runtime::prepare_workspace(&workspace).unwrap();
    let gpu = Gpu::headless(32, 32).unwrap();
    let (tx, notices) = crossbeam_channel::unbounded();
    let client = renderer_process::spawn(
        gpu.device,
        gpu.queue,
        tx,
        worker_executable(),
        workspace.clone(),
    );
    let failure = client
        .request("install_renderer", json!({"path":script}))
        .recv_timeout(Duration::from_secs(30))
        .unwrap();
    assert_eq!(
        failure["ok"], false,
        "Expected a crash-triggering fixture: {failure}"
    );
    assert!(
        failure["error"].as_str().unwrap().contains("SIGSEGV"),
        "{failure}"
    );
    client.frame().unwrap();
    let info = client
        .request("get_runtime", json!({}))
        .recv_timeout(Duration::from_secs(2))
        .unwrap();
    let report: Value = serde_json::from_slice(
        &std::fs::read(info["result"]["lastCrash"].as_str().unwrap()).unwrap(),
    )
    .unwrap();
    assert_eq!(report["lastGpuOperation"]["operation"], "renderPipeline");
    assert!(!report["lastGpuOperation"]["details"]["vertexSource"]
        .as_str()
        .unwrap()
        .is_empty());
    let console = client
        .request("read_console", json!({}))
        .recv_timeout(Duration::from_secs(2))
        .unwrap();
    assert!(console["result"]["entries"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["message"].as_str().unwrap().contains("SIGSEGV")));
    assert!(
        notices
            .try_iter()
            .any(|n| matches!(n,Notice::Error(s) if s.contains("SIGSEGV"))),
        "The host must be notified so its agent can wake"
    );
    let repaired = client
        .request(
            "install_renderer",
            json!({"path":workspace.join(".local/field/examples/dots.js")}),
        )
        .recv_timeout(Duration::from_secs(30))
        .unwrap();
    assert_eq!(repaired["ok"], true, "{repaired}");
    client
        .host(HostCommand::Shutdown)
        .recv_timeout(Duration::from_secs(3))
        .unwrap();
    println!("Native SIGSEGV was contained, reported with WGSL, and followed by a successful replacement renderer.");
}
