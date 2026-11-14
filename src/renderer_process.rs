//! Agent-authored code and GPU work live in a separate process. The native UI
//! owns only the last delivered RGBA image, so a driver fault cannot unwind it.
use crate::{
    gpu::{Gpu, Target},
    runtime::{self, Client, Command, HostCommand, Notice, Output, Request},
    tools::ConsoleParameters,
};
use anyhow::{bail, Context, Result};
use crossbeam_channel::{Receiver, Sender};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::VecDeque,
    io::{BufRead, BufReader, Read, Write},
    path::PathBuf,
    process::{Child, ChildStdin, Command as Process, Stdio},
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const WORKER_ENV: &str = "FIELD_RENDERER_WORKER";
const TIMEOUT: Duration = Duration::from_secs(60);
pub fn is_worker() -> bool {
    static MODE: OnceLock<bool> = OnceLock::new();
    *MODE.get_or_init(|| std::env::var(WORKER_ENV).is_ok_and(|v| v == "1"))
}
pub(crate) fn skip_saved_renderer() -> bool {
    is_worker() && std::env::var_os("FIELD_RENDERER_SKIP_SAVED").is_some()
}
#[derive(Serialize, Deserialize)]
enum Message {
    Ready {
        runtime: Value,
        width: u32,
        height: u32,
    },
    Reply {
        answer: Value,
        runtime: Option<Value>,
        width: u32,
        height: u32,
    },
    Log(String),
    Error(String),
    Action(Value),
    Diagnostic {
        operation: String,
        details: Value,
    },
}
fn write_packet(mut writer: impl Write, message: &Message, pixels: &[u8]) -> Result<()> {
    let meta = serde_json::to_vec(message)?;
    writer.write_all(&(meta.len() as u32).to_le_bytes())?;
    writer.write_all(&(pixels.len() as u32).to_le_bytes())?;
    writer.write_all(&meta)?;
    writer.write_all(pixels)?;
    writer.flush()?;
    Ok(())
}
fn read_packet(mut reader: impl Read) -> Result<(Message, Vec<u8>)> {
    let mut header = [0; 8];
    reader.read_exact(&mut header)?;
    let meta = u32::from_le_bytes(header[..4].try_into().unwrap()) as usize;
    let length = u32::from_le_bytes(header[4..].try_into().unwrap()) as usize;
    anyhow::ensure!(
        meta <= 16 * 1024 * 1024 && length <= 512 * 1024 * 1024,
        "Invalid renderer packet lengths"
    );
    let mut json = vec![0; meta];
    reader.read_exact(&mut json)?;
    let message = serde_json::from_slice(&json)?;
    let mut pixels = vec![0; length];
    reader.read_exact(&mut pixels)?;
    Ok((message, pixels))
}
fn emit(message: &Message, pixels: &[u8]) -> Result<()> {
    write_packet(std::io::stdout().lock(), message, pixels)
}
/// Flush diagnostic context before entering native driver code, even if that call never returns.
pub(crate) fn trace_gpu(operation: &str, details: &Value) {
    if is_worker() {
        let _ = emit(
            &Message::Diagnostic {
                operation: operation.into(),
                details: details.clone(),
            },
            &[],
        );
    }
}
fn forward_notice(notice: Notice, target: &mut Option<Arc<Target>>) -> Result<()> {
    match notice {
        Notice::Target(value) => *target = Some(value),
        Notice::Log(s) => emit(&Message::Log(s), &[])?,
        Notice::Error(s) => emit(&Message::Error(s), &[])?,
        Notice::Action(v) => emit(&Message::Action(v), &[])?,
    }
    Ok(())
}
fn command_reply(client: &Client, command: Command) -> Receiver<Value> {
    match command {
        Command::Tool { name, args } => client.request(&name, args),
        Command::Host(host) => client.host(host),
    }
}
/// Internal entry point of the same executable: no helper binary or source checkout is required.
pub fn run_worker() -> Result<()> {
    let gpu = Gpu::headless(1, 1)?;
    let mut readback = Gpu::new(gpu.device.clone(), gpu.queue.clone(), 1, 1);
    let (notice_tx, notices) = crossbeam_channel::unbounded();
    let client = runtime::spawn_with_clock(
        gpu.device,
        gpu.queue,
        notice_tx,
        PathBuf::from(".local/renderer.json"),
        true,
    );
    let (input_tx, input) = crossbeam_channel::bounded(32);
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let result = line
                .map_err(anyhow::Error::from)
                .and_then(|line| serde_json::from_str::<Command>(&line).map_err(Into::into));
            if input_tx.send(result).is_err() {
                break;
            }
        }
    });
    let mut target = None;
    let ready = client.request("get_runtime", json!({}));
    loop {
        crossbeam_channel::select! {
            recv(notices)->notice=>forward_notice(notice?,&mut target)?,
            recv(ready)->info=>{
                for notice in notices.try_iter(){forward_notice(notice,&mut target)?;}
                let target=target.as_ref().context("Renderer produced no initial canvas")?;
                readback.target=target.clone();
                emit(&Message::Ready{runtime:info?["result"].clone(),width:target.width,height:target.height},&readback.read_pixels()?)?;
                break;
            },
            recv(input)->command=>{if command.is_err(){return Ok(());}bail!("Command before renderer readiness");},
        }
    }
    loop {
        let command = loop {
            crossbeam_channel::select! {
                recv(notices)->notice=>forward_notice(notice?,&mut target)?,
                recv(input)->command=>match command {Ok(command)=>break command?,Err(_)=>return Ok(())},
            }
        };
        let shutdown = matches!(&command, Command::Host(HostCommand::Shutdown));
        let image = matches!(&command, Command::Host(HostCommand::Frame))
            || matches!(&command,Command::Tool{name,..} if name=="install_renderer");
        let inspect = matches!(&command,Command::Tool{name,..} if name=="install_renderer"||name=="evaluate_js");
        let reply = command_reply(&client, command);
        let answer = loop {
            crossbeam_channel::select! {
                recv(notices)->notice=>forward_notice(notice?,&mut target)?,
                recv(reply)->answer=>break answer?,
                recv(input)->command=>match command {
                    Err(_)=>return Ok(()),
                    Ok(_)=>bail!("Concurrent renderer commands are not supported"),
                },
            }
        };
        if shutdown {
            emit(
                &Message::Reply {
                    answer,
                    runtime: None,
                    width: 0,
                    height: 0,
                },
                &[],
            )?;
            return Ok(());
        }
        let info = if inspect {
            Some(client.request("get_runtime", json!({})).recv()?["result"].clone())
        } else {
            None
        };
        for notice in notices.try_iter() {
            forward_notice(notice, &mut target)?;
        }
        let target = target.as_ref().context("No canvas")?;
        let pixels = if image && answer["ok"] == true {
            readback.target = target.clone();
            readback.read_pixels()?
        } else {
            Vec::new()
        };
        emit(
            &Message::Reply {
                answer,
                runtime: info,
                width: target.width,
                height: target.height,
            },
            &pixels,
        )?;
    }
}

struct Worker {
    child: Child,
    input: ChildStdin,
    packets: Receiver<Result<(Message, Vec<u8>)>>,
    stderr: Arc<Mutex<VecDeque<String>>>,
    ready: bool,
    diagnostic: Value,
}
impl Worker {
    fn start(exe: &PathBuf, workspace: &PathBuf, skip_saved: bool) -> Result<Self> {
        let mut command = Process::new(exe);
        command
            .current_dir(workspace)
            .env(WORKER_ENV, "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if skip_saved {
            command.env("FIELD_RENDERER_SKIP_SAVED", "1");
        } else {
            command.env_remove("FIELD_RENDERER_SKIP_SAVED");
        }
        let mut child = command.spawn().context("Cannot launch isolated renderer")?;
        let input = child.stdin.take().unwrap();
        let output = child.stdout.take().unwrap();
        let errors = child.stderr.take().unwrap();
        let (tx, packets) = crossbeam_channel::bounded(8);
        std::thread::spawn(move || {
            let mut output = BufReader::new(output);
            loop {
                let packet = read_packet(&mut output);
                let failed = packet.is_err();
                if tx.send(packet).is_err() || failed {
                    break;
                }
            }
        });
        let stderr = Arc::new(Mutex::new(VecDeque::new()));
        let sink = stderr.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(errors)
                .lines()
                .map_while(std::result::Result::ok)
            {
                let mut lines = sink.lock().unwrap();
                lines.push_back(line);
                if lines.len() > 64 {
                    lines.pop_front();
                }
            }
        });
        Ok(Self {
            child,
            input,
            packets,
            stderr,
            ready: false,
            diagnostic: Value::Null,
        })
    }
    fn send(&mut self, command: &Command) -> Result<()> {
        serde_json::to_writer(&mut self.input, command)?;
        self.input.write_all(b"\n")?;
        self.input.flush()?;
        Ok(())
    }
    fn status(&mut self) -> String {
        for _ in 0..10 {
            if let Ok(Some(status)) = self.child.try_wait() {
                #[cfg(unix)]
                {
                    use std::os::unix::process::ExitStatusExt;
                    if let Some(signal) = status.signal() {
                        return format!(
                            "{} (signal {signal})",
                            match signal {
                                11 => "SIGSEGV",
                                6 => "SIGABRT",
                                9 => "SIGKILL",
                                _ => "fatal signal",
                            }
                        );
                    }
                }
                return status.to_string();
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        "worker disconnected or timed out".into()
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
struct Pending {
    request: Request,
    started: Instant,
}
struct Supervisor {
    worker: Option<Worker>,
    pending: Option<Pending>,
    backlog: VecDeque<Request>,
    output: Output,
    device: wgpu::Device,
    queue: wgpu::Queue,
    target: Option<Arc<Target>>,
    pixels: Vec<u8>,
    exe: PathBuf,
    workspace: PathBuf,
    info: Value,
    started: Instant,
    crashed: bool,
}
fn ok() -> Value {
    json!({"ok":true,"result":null})
}
impl Supervisor {
    fn launch(&mut self) -> Result<()> {
        self.worker = Some(Worker::start(&self.exe, &self.workspace, self.crashed)?);
        self.started = Instant::now();
        Ok(())
    }
    fn crash(&mut self, reason: String) {
        let mut worker = self.worker.take();
        let (status, pid, diagnostic, stderr) = if let Some(worker) = worker.as_mut() {
            (
                worker.status(),
                worker.child.id(),
                worker.diagnostic.clone(),
                worker
                    .stderr
                    .lock()
                    .unwrap()
                    .iter()
                    .cloned()
                    .collect::<Vec<_>>(),
            )
        } else {
            ("launch failed".into(), 0, Value::Null, vec![])
        };
        let command = self
            .pending
            .as_ref()
            .map(|p| serde_json::to_value(&p.request.command).unwrap_or(Value::Null));
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        let path = self
            .workspace
            .join(format!(".local/crashes/renderer-{stamp}-{pid}.json"));
        let report = json!({"reason":reason,"status":status,"pid":pid,"command":command,"lastGpuOperation":diagnostic,"runtime":self.info,"stderr":stderr});
        let saved = runtime::write_file(
            path.to_string_lossy().as_ref(),
            serde_json::to_string_pretty(&report).unwrap().as_bytes(),
        );
        let artifact = match saved {
            Ok(()) => format!(
                "Crash report with shader/pipeline details: {}.",
                path.display()
            ),
            Err(error) => format!("Could not save crash report: {error}."),
        };
        let message=format!("Renderer process stopped: {status}. {reason} {artifact} The window and last canvas are preserved. Read the console/report, fix the script, and use install_renderer to restart the isolated renderer.");
        self.crashed = true;
        self.info["running"] = json!(false);
        self.info["eventsRunning"] = json!(false);
        self.info["workerPid"] = Value::Null;
        self.info["lastCrash"] = json!(path);
        self.info["snapshotStale"] = json!(true);
        self.output.send(Notice::Error(message.clone()));
        if let Some(pending) = self.pending.take() {
            let answer = if matches!(&pending.request.command, Command::Host(HostCommand::Frame)) {
                ok()
            } else {
                json!({"ok":false,"error":message})
            };
            let _ = pending.request.reply.send(answer);
        }
    }
    fn image(&mut self, width: u32, height: u32, pixels: Vec<u8>) -> Result<()> {
        if pixels.is_empty() {
            return Ok(());
        }
        anyhow::ensure!(
            width > 0
                && height > 0
                && width <= self.device.limits().max_texture_dimension_2d
                && height <= self.device.limits().max_texture_dimension_2d,
            "Invalid renderer image dimensions"
        );
        anyhow::ensure!(
            pixels.len() as u64 == width as u64 * height as u64 * 4,
            "Invalid renderer image length"
        );
        let changed = self
            .target
            .as_ref()
            .is_none_or(|t| t.width != width || t.height != height);
        if changed {
            self.target = Some(Target::new(&self.device, width, height));
        }
        let target = self.target.as_ref().unwrap();
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &target.texture,
                mip_level: 0,
                origin: Default::default(),
                aspect: Default::default(),
            },
            &pixels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width * 4),
                rows_per_image: Some(height),
            },
            target.texture.size(),
        );
        if changed {
            self.output.send(Notice::Target(target.clone()));
        }
        self.pixels = pixels;
        Ok(())
    }
    fn packet(&mut self, packet: Result<(Message, Vec<u8>)>) -> Result<()> {
        let (message, pixels) = packet?;
        match message {
            Message::Ready {
                runtime,
                width,
                height,
            } => {
                self.info = runtime;
                self.worker.as_mut().unwrap().ready = true;
                self.image(width, height, pixels)?;
            }
            Message::Reply {
                mut answer,
                runtime,
                width,
                height,
            } => {
                if let Some(info) = runtime {
                    self.info = info;
                }
                self.image(width, height, pixels)?;
                if let Some(pending) = self.pending.take() {
                    if matches!(&pending.request.command,Command::Tool{name,..} if name=="get_runtime")
                        && answer["ok"] == true
                    {
                        self.info = answer["result"].clone();
                        answer["result"]["workerPid"] =
                            json!(self.worker.as_ref().unwrap().child.id());
                    }
                    let _ = pending.request.reply.send(answer);
                }
            }
            Message::Log(s) => {
                if let Some((level, message)) = ["log", "info", "warn", "debug"]
                    .into_iter()
                    .find_map(|level| {
                        s.strip_prefix(&format!("[{level}] "))
                            .map(|message| (level, message))
                    })
                {
                    self.output.log(level, message);
                } else {
                    self.output.log("log", &s);
                }
            }
            Message::Error(s) => self.output.send(Notice::Error(s)),
            Message::Action(v) => self.output.send(Notice::Action(v)),
            Message::Diagnostic { operation, details } => {
                self.worker.as_mut().unwrap().diagnostic =
                    json!({"operation":operation,"details":details});
            }
        }
        Ok(())
    }
    fn request(&mut self, request: Request) -> bool {
        if matches!(&request.command, Command::Host(HostCommand::Shutdown)) {
            let _ = request.reply.send(ok());
            return false;
        }
        if let Command::Host(HostCommand::Capture(path)) = &request.command {
            let result = (|| -> Result<Value> {
                let target = self
                    .target
                    .as_ref()
                    .context("No canvas has been received yet")?;
                let image =
                    image::RgbaImage::from_raw(target.width, target.height, self.pixels.clone())
                        .context("Invalid cached canvas")?;
                let mut png = std::io::Cursor::new(Vec::new());
                image.write_to(&mut png, image::ImageFormat::Png)?;
                let destination = if path.is_absolute() {
                    path.clone()
                } else {
                    self.workspace.join(path)
                };
                runtime::write_file(
                    destination.to_str().context("Capture path must be UTF-8")?,
                    &png.into_inner(),
                )?;
                Ok(json!({"path":path}))
            })();
            let answer = match result {
                Ok(value) => json!({"ok":true,"result":value}),
                Err(error) => json!({"ok":false,"error":error.to_string()}),
            };
            let _ = request.reply.send(answer);
            return true;
        }
        if let Command::Tool { name, args } = &request.command {
            if name == "read_console" {
                let result = serde_json::from_value::<ConsoleParameters>(args.clone()).map(|p| {
                    self.output
                        .console
                        .lock()
                        .unwrap()
                        .read(p.after_id, p.limit.get())
                });
                let answer = match result {
                    Ok(value) => json!({"ok":true,"result":value}),
                    Err(error) => json!({"ok":false,"error":error.to_string()}),
                };
                let _ = request.reply.send(answer);
                return true;
            }
            if self.worker.is_none() && name == "get_runtime" {
                let answer =
                    match serde_json::from_value::<crate::tools::RuntimeParameters>(args.clone()) {
                        Ok(_) => json!({"ok":true,"result":self.info}),
                        Err(error) => json!({"ok":false,"error":error.to_string()}),
                    };
                let _ = request.reply.send(answer);
                return true;
            }
            if self.worker.is_none() && name == "read_events" {
                let answer = match serde_json::from_value::<crate::tools::EventsParameters>(
                    args.clone(),
                ) {
                    Ok(_) => {
                        json!({"ok":true,"result":std::mem::replace(&mut self.info["events"],json!([]))})
                    }
                    Err(error) => json!({"ok":false,"error":error.to_string()}),
                };
                let _ = request.reply.send(answer);
                return true;
            }
        }
        if let Command::Host(HostCommand::Event(event)) = &request.command {
            if !self.info["events"].is_array() {
                self.info["events"] = json!([]);
            }
            let events = self.info["events"].as_array_mut().unwrap();
            events.push(event.clone());
            if events.len() > 128 {
                events.remove(0);
            }
        }
        let frame = matches!(&request.command, Command::Host(HostCommand::Frame));
        // Never queue surface frames behind a compiler, tool, or prior frame.
        if frame && (self.pending.is_some() || self.worker.as_ref().is_none_or(|w| !w.ready)) {
            let _ = request.reply.send(ok());
            return true;
        }
        if self.worker.is_none() {
            let restart =
                matches!(&request.command,Command::Tool{name,..} if name=="install_renderer");
            if restart {
                if let Err(error) = self.launch() {
                    self.crash(error.to_string());
                    let _ = request
                        .reply
                        .send(json!({"ok":false,"error":error.to_string()}));
                    return true;
                }
            } else {
                let answer = if matches!(&request.command, Command::Host(HostCommand::Event(_))) {
                    ok()
                } else {
                    json!({"ok":false,"error":"Renderer process is stopped. Read read_console, fix the script, then install_renderer to restart."})
                };
                let _ = request.reply.send(answer);
                return true;
            }
        }
        self.backlog.push_back(request);
        true
    }
    fn dispatch(&mut self) {
        if self.pending.is_some() || self.worker.as_ref().is_none_or(|w| !w.ready) {
            return;
        }
        if let Some(request) = self.backlog.pop_front() {
            self.pending = Some(Pending {
                request,
                started: Instant::now(),
            });
            if let Err(error) = self
                .worker
                .as_mut()
                .unwrap()
                .send(&self.pending.as_ref().unwrap().request.command)
            {
                self.crash(error.to_string());
            }
        }
    }
}
/// Explicit executable/workspace arguments also allow process-boundary integration tests.
pub fn spawn(
    device: wgpu::Device,
    queue: wgpu::Queue,
    notice: Sender<Notice>,
    exe: PathBuf,
    workspace: PathBuf,
) -> Client {
    let (tx, rx) = crossbeam_channel::unbounded::<Request>();
    std::thread::spawn(move || {
        let session = std::fs::read(workspace.join(".local/renderer.json"))
            .ok()
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .unwrap_or(Value::Null);
        let mut s = Supervisor {
            worker: None,
            pending: None,
            backlog: VecDeque::new(),
            output: Output::from(notice),
            device,
            queue,
            target: None,
            pixels: Vec::new(),
            exe,
            workspace,
            info: json!({"source":session["code"],"sourcePath":session["path"],"running":false,"eventsRunning":false}),
            started: Instant::now(),
            crashed: false,
        };
        if let Err(error) = s.launch() {
            s.crash(error.to_string());
        }
        loop {
            let packets = s
                .worker
                .as_ref()
                .map(|w| w.packets.clone())
                .unwrap_or_else(crossbeam_channel::never);
            crossbeam_channel::select! {
                recv(rx)->request=>match request{
                    Ok(request)=>{
                        if matches!(&request.command,Command::Host(HostCommand::Shutdown)) {
                            let reply=request.reply;drop(s);let _=reply.send(ok());return;
                        }
                        if !s.request(request){break;}
                    },Err(_)=>break
                },
                recv(packets)->packet=>{let result=packet.map_err(anyhow::Error::from).and_then(|packet|packet).and_then(|packet|s.packet(Ok(packet)));if let Err(error)=result{s.crash(error.to_string());}},
                default(Duration::from_millis(5))=>{},
            }
            if s.worker.is_some()
                && s.pending
                    .as_ref()
                    .map(|p| p.started.elapsed() > TIMEOUT)
                    .unwrap_or_else(|| {
                        !s.worker.as_ref().unwrap().ready && s.started.elapsed() > TIMEOUT
                    })
            {
                s.crash("Renderer operation exceeded 60 seconds".into());
            }
            if s.worker.is_none() {
                let queued = std::mem::take(&mut s.backlog);
                for request in queued {
                    if !s.request(request) {
                        return;
                    }
                }
            }
            s.dispatch();
        }
    });
    Client { tx }
}
