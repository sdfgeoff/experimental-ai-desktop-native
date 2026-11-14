use crate::{
    console::Console,
    gpu::{Gpu, Target},
    tools::{EvaluateJs, GetRuntime, InstallRenderer, ReadConsole, ReadEvents, ToolSet},
};
use anyhow::{anyhow, Context as _, Result};
use crossbeam_channel::{Receiver, Sender};
use rquickjs::{
    context::EvalOptions, ArrayBuffer, CatchResultExt, Context, Ctx, Exception, Function, Runtime,
    Value as JsValue,
};
use serde_json::{json, Value};
use std::io::Read;
use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex, OnceLock,
    },
    time::{Duration, Instant},
};

pub const DEFAULT: &str = include_str!("../examples/dots.js");
pub const API: &str = include_str!("../js/api.js");
pub const TEXT_API: &str = include_str!("../js/text.js");
/// Materialize embedded host documentation; the installed app never reads its source checkout.
pub fn prepare_workspace(workspace: impl AsRef<Path>) -> Result<()> {
    let root = workspace.as_ref().join(".local/field");
    for (name, text) in [
        ("api.js", API),
        ("text.js", TEXT_API),
        ("text.wgsl", include_str!("../assets/text/text.wgsl")),
        ("examples/text.js", include_str!("../examples/text.js")),
        ("examples/dots.js", DEFAULT),
        ("examples/sdf.js", include_str!("../examples/sdf.js")),
        (
            "examples/inspect-state.js",
            include_str!("../examples/inspect-state.js"),
        ),
    ] {
        let path = root.join(name);
        if std::fs::read(&path).is_ok_and(|data| data == text.as_bytes()) {
            continue;
        }
        write_file(
            path.to_str().context("Workspace path must be UTF-8")?,
            text.as_bytes(),
        )?;
    }
    Ok(())
}
#[derive(Clone)]
pub enum Notice {
    Target(Arc<Target>),
    Log(String),
    Action(Value),
    Error(String),
}
/// Shared across renderer replacements so failed candidates leave diagnostic history.
#[derive(Clone)]
pub struct Output {
    notice: Sender<Notice>,
    pub(crate) console: Arc<Mutex<Console>>,
}
impl From<Sender<Notice>> for Output {
    fn from(notice: Sender<Notice>) -> Self {
        Self {
            notice,
            console: Arc::new(Mutex::new(Console::default())),
        }
    }
}
impl Output {
    pub(crate) fn send(&self, notice: Notice) {
        if let Notice::Error(message) = &notice {
            self.console.lock().unwrap().record("error", message);
        }
        let _ = self.notice.send(notice);
    }
    pub(crate) fn log(&self, level: &str, message: &str) {
        self.console.lock().unwrap().record(level, message);
        let notice = if level == "error" {
            Notice::Error(message.into())
        } else {
            Notice::Log(format!("[{level}] {message}"))
        };
        let _ = self.notice.send(notice);
    }
    fn read_console(&self, args: &Value) -> Value {
        self.console.lock().unwrap().read(
            args["after_id"].as_u64().unwrap_or(0),
            args["limit"].as_u64().unwrap_or(100).min(256) as usize,
        )
    }
}
#[derive(Clone)]
pub struct Client {
    pub tx: Sender<Request>,
}
pub struct Request {
    pub command: Command,
    pub reply: Sender<Value>,
}
#[derive(serde::Serialize, serde::Deserialize)]
pub enum Command {
    Tool { name: String, args: Value },
    Host(HostCommand),
}
#[derive(serde::Serialize, serde::Deserialize)]
pub enum HostCommand {
    Event(Value),
    /// Render once for an acquired display surface, acknowledging GPU submission.
    Frame,
    Capture(PathBuf),
    Resume,
    Shutdown,
}
impl Client {
    pub fn frame(&self) -> Result<()> {
        let answer = match self
            .host(HostCommand::Frame)
            .recv_timeout(Duration::from_millis(50))
        {
            Ok(answer) => answer,
            Err(crossbeam_channel::RecvTimeoutError::Timeout) => return Ok(()), // Keep the previous canvas; never stall native controls on GPU work.
            Err(error) => return Err(error).context("Renderer supervisor disconnected"),
        };
        if answer["ok"] != true {
            anyhow::bail!("Surface frame: {}", answer["error"]);
        }
        Ok(())
    }
    pub fn request(&self, name: &str, args: Value) -> Receiver<Value> {
        self.send(Command::Tool {
            name: name.into(),
            args,
        })
    }
    pub fn host(&self, command: HostCommand) -> Receiver<Value> {
        self.send(Command::Host(command))
    }
    fn send(&self, command: Command) -> Receiver<Value> {
        let (reply, rx) = crossbeam_channel::bounded(1);
        let _ = self.tx.send(Request { command, reply });
        rx
    }
    pub fn input(&self, event: Value) {
        let _ = self.host(HostCommand::Event(event));
    }
}

// Script deadlines use a monotonic clock; wall-clock adjustments must not pause renderers.
fn now() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

// A GPU validation callback can wait for device polling, especially while the
// window is occluded. That wait is native work, not JavaScript execution time.
struct NativeGpuWait<'a> {
    deadline: &'a AtomicU64,
    saved: u64,
    started: u64,
}
impl<'a> NativeGpuWait<'a> {
    fn new(deadline: &'a AtomicU64) -> Self {
        Self {
            deadline,
            saved: deadline.swap(0, Ordering::Relaxed),
            started: now(),
        }
    }
}
impl Drop for NativeGpuWait<'_> {
    fn drop(&mut self) {
        let restored = if self.saved == 0 {
            0
        } else {
            self.saved
                .saturating_add(now().saturating_sub(self.started))
        };
        self.deadline.store(restored, Ordering::Relaxed);
    }
}
fn envelope(result: Result<Value>) -> String {
    match result {
        Ok(v) => json!({"value":v}),
        Err(e) => json!({"error":e.to_string()}),
    }
    .to_string()
}
fn read_file<'js>(ctx: Ctx<'js>, path: String) -> rquickjs::Result<ArrayBuffer<'js>> {
    let data = match path.as_str() {
        "@font/atlas" => Ok(include_bytes!("../assets/font.bin").to_vec()),
        "@font/curves" => Ok(include_bytes!("../assets/text/curves.f16").to_vec()),
        "@font/bands" => Ok(include_bytes!("../assets/text/bands.bin").to_vec()),
        _ => std::fs::read(&path),
    };
    ArrayBuffer::new(
        ctx.clone(),
        data.map_err(|e| Exception::throw_message(&ctx, &format!("{path}: {e}")))?,
    )
}
fn fetch<'js>(ctx: Ctx<'js>, url: String) -> rquickjs::Result<ArrayBuffer<'js>> {
    let get = || -> Result<Vec<u8>> {
        let response = ureq::AgentBuilder::new()
            .timeout(Duration::from_secs(20))
            .build()
            .get(&url)
            .call()?;
        let mut data = Vec::new();
        std::io::Read::read_to_end(
            &mut response.into_reader().take(128 * 1024 * 1024 + 1),
            &mut data,
        )?;
        anyhow::ensure!(
            data.len() <= 128 * 1024 * 1024,
            "HTTP response exceeds 128 MiB"
        );
        Ok(data)
    };
    ArrayBuffer::new(
        ctx.clone(),
        get().map_err(|e| Exception::throw_message(&ctx, &e.to_string()))?,
    )
}
/// Write host-managed files, creating parent directories when necessary.
pub fn write_file(path: &str, data: &[u8]) -> Result<()> {
    if let Some(parent) = std::path::Path::new(path).parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    std::fs::write(path, data)?;
    Ok(())
}

/// Source bytes and their original filename are captured at explicit load time.
pub struct Script {
    pub path: String,
    pub code: String,
}
impl Script {
    pub fn read(path: impl AsRef<Path>) -> Result<Self> {
        let requested = path.as_ref();
        let path = std::fs::canonicalize(requested)
            .with_context(|| format!("Cannot load script {}", requested.display()))?;
        let code = std::fs::read_to_string(&path)
            .with_context(|| format!("Cannot read script {}", path.display()))?;
        Ok(Self {
            path: path.to_str().context("Script path must be UTF-8")?.into(),
            code,
        })
    }
    pub(crate) fn save(&self, session: &Path) -> Result<()> {
        let pending = session.with_extension("json.next");
        write_file(
            pending.to_str().context("Session path must be UTF-8")?,
            json!({"path":self.path,"code":self.code})
                .to_string()
                .as_bytes(),
        )?;
        std::fs::rename(pending, session)?;
        Ok(())
    }
    fn restore(session: &Path) -> Result<Self> {
        if session.exists() {
            let saved: Value = serde_json::from_slice(&std::fs::read(session)?)?;
            return Ok(Self {
                path: saved["path"]
                    .as_str()
                    .context("Saved renderer has no path")?
                    .into(),
                code: saved["code"]
                    .as_str()
                    .context("Saved renderer has no code")?
                    .into(),
            });
        }
        let legacy = session.with_extension("js");
        if legacy.exists() {
            return Self::read(legacy);
        }
        Self::read(builtin_path("dots")?)
    }
}
pub fn builtin_path(name: &str) -> Result<String> {
    let code = match name {
        "dots" => DEFAULT,
        "sdf" => include_str!("../examples/sdf.js"),
        "text" => include_str!("../examples/text.js"),
        _ => anyhow::bail!("Unknown built-in renderer: {name}"),
    };
    let path = format!(".local/builtin/{name}.js");
    write_file(&path, code.as_bytes())?;
    Ok(path)
}

pub struct Engine {
    ctx: Context,
    _rt: Runtime,
    pub gpu: Rc<RefCell<Gpu>>,
    deadline: Arc<AtomicU64>,
    pub source: String,
    pub source_path: String,
    pub running: bool,
    pub(crate) events_running: bool,
}
impl Engine {
    #[cfg(test)]
    pub fn new(gpu: Gpu, source: &str, notice: impl Into<Output>) -> Result<Self> {
        Self::from_script(
            gpu,
            &Script {
                path: "<renderer>".into(),
                code: source.into(),
            },
            notice,
        )
    }
    pub fn from_script(gpu: Gpu, script: &Script, notice: impl Into<Output>) -> Result<Self> {
        let source = &script.code;
        let notice = notice.into();
        let rt = Runtime::new().map_err(|e| anyhow!("{e}"))?;
        rt.set_memory_limit(256 * 1024 * 1024);
        rt.set_max_stack_size(1024 * 1024);
        let deadline = Arc::new(AtomicU64::new(0));
        let check = deadline.clone();
        rt.set_interrupt_handler(Some(Box::new(move || {
            let d = check.load(Ordering::Relaxed);
            d != 0 && now() > d
        })));
        let ctx = Context::full(&rt).map_err(|e| anyhow!("{e}"))?;
        let gpu = Rc::new(RefCell::new(gpu));
        ctx.with(|ctx|->rquickjs::Result<()> {
            let globals=ctx.globals();
            let gpu_deadline=deadline.clone();let g=gpu.clone();globals.set("__gpu",Function::new(ctx.clone(),move|op:String,d:String|{let _wait=NativeGpuWait::new(&gpu_deadline);envelope((||g.borrow_mut().call(&op,serde_json::from_str(&d)?))())})?)?;
            let gpu_deadline=deadline.clone();let g=gpu.clone();globals.set("__upload",Function::new(ctx.clone(),move|op:String,id:u32,data:ArrayBuffer<'_>,options:String|{let _wait=NativeGpuWait::new(&gpu_deadline);envelope((||{g.borrow().write(&op,id,/* SAFETY: synchronous read; QuickJS cannot reenter or mutate this owned ArrayBuffer. */ unsafe { data.as_bytes() }.context("Detached buffer")?,&serde_json::from_str(&options)?)?;Ok(Value::Null)})())})?)?;
            let gpu_deadline=deadline.clone();let g=gpu.clone();globals.set("__readBuffer",Function::new(ctx.clone(),move|ctx:Ctx<'_>,id:u32|->rquickjs::Result<()> {let _wait=NativeGpuWait::new(&gpu_deadline);let data=g.borrow().read_buffer(id).map_err(|e|Exception::throw_message(&ctx,&e.to_string()))?;ctx.globals().set("__binary",ArrayBuffer::new(ctx.clone(),data)?)})?)?;
            globals.set("__readFile",Function::new(ctx.clone(),read_file)?)?;
            globals.set("__fetch",Function::new(ctx.clone(),fetch)?)?;
            globals.set("__writeFile",Function::new(ctx.clone(),|path:String,data:ArrayBuffer<'_>|envelope((||{write_file(&path,/* SAFETY: synchronous read; QuickJS cannot reenter or mutate this owned ArrayBuffer. */ unsafe { data.as_bytes() }.context("Detached buffer")?)?;Ok(Value::Null)})()))?)?;
            globals.set("__io",Function::new(ctx.clone(),|ctx:Ctx<'_>,op:String,d:String|envelope((||{
                let d:Value=serde_json::from_str(&d)?;let path=d["path"].as_str().context("Missing path")?;
                match op.as_str(){
                    "text"=>Ok(json!(std::fs::read_to_string(path)?)),
                    "writeText"=>{write_file(path,d["text"].as_str().unwrap_or("").as_bytes())?;Ok(Value::Null)},
                    "list"=>Ok(Value::Array(std::fs::read_dir(path)?.map(|e|{let e=e?;Ok(json!({"name":e.file_name().to_string_lossy(),"directory":e.file_type()?.is_dir()}))}).collect::<Result<_>>()?)),
                    "image"=>{let img=image::open(path)?.into_rgba8();let (w,h)=img.dimensions();let data=ArrayBuffer::new(ctx.clone(),img.into_raw()).map_err(|e|anyhow!("{e}"))?;ctx.globals().set("__binary",data).map_err(|e|anyhow!("{e}"))?;Ok(json!({"width":w,"height":h}))},
                    _=>Err(anyhow!("Unknown file operation")),
                }
            })()))?)?;
            let n=notice.clone();globals.set("__emit",Function::new(ctx.clone(),move|s:String|{if let Ok(v)=serde_json::from_str(&s){n.send(Notice::Action(v));}})?)?;
            let n=notice.clone();globals.set("__readConsole",Function::new(ctx.clone(),move|args:String|{envelope(serde_json::from_str(&args).map(|args|n.read_console(&args)).map_err(Into::into))})?)?;
            globals.set("__log",Function::new(ctx.clone(),move|level:String,s:String|{notice.log(&level,&s);})?)?;
            globals.set("__width",gpu.borrow().target.width)?;globals.set("__height",gpu.borrow().target.height)?;
            globals.set("__initialState",std::fs::read_to_string(".local/state.json").ok().filter(|s|serde_json::from_str::<Value>(s).is_ok()).unwrap_or("{}".into()))?;
            ctx.eval::<(),_>(format!("globalThis.__font_meta={};",include_str!("../assets/font.json")))?;
            ctx.eval::<(),_>(format!("globalThis.__outline_meta={};",include_str!("../assets/text/glyphs.json")))?;
            globals.set("__text_shader", include_str!("../assets/text/text.wgsl"))?;
            Ok(())
        }).map_err(|e|anyhow!("Native bindings: {e}"))?;
        let engine = Self {
            ctx,
            _rt: rt,
            gpu,
            deadline,
            source: source.into(),
            source_path: script.path.clone(),
            running: true,
            events_running: true,
        };
        engine.eval_named(API, "field:api.js", 3000)?;
        engine.eval_named(TEXT_API, "field:text.js", 3000)?;
        engine.run_script(script, 5000)?;
        engine.frame(0.)?;
        let errors = engine.gpu.borrow().poll_validation_errors();
        if !errors.is_empty() {
            return Err(anyhow!(errors.join("\n")));
        }
        Ok(engine)
    }
    pub fn eval(&self, code: &str, budget: u64) -> Result<Value> {
        self.eval_named(code, "<evaluate_js>", budget)
    }
    pub(crate) fn run_script(&self, script: &Script, budget: u64) -> Result<Value> {
        // No leading newline: source line numbers remain the same inside the async wrapper.
        self.eval_named(
            &format!("(async()=>{{{}\n}})()", script.code),
            &script.path,
            budget,
        )
    }
    fn eval_named(&self, code: &str, filename: &str, budget: u64) -> Result<Value> {
        self.deadline.store(now() + budget, Ordering::Relaxed);
        let result = self.ctx.with(|ctx| -> Result<Value> {
            let mut options = EvalOptions::default();
            options.filename = Some(filename.into());
            let value = ctx
                .eval_with_options::<JsValue, _>(code, options)
                .catch(&ctx)
                .map_err(|e| anyhow!("{filename}: {e}"))?;
            let value = if let Some(promise) = value.as_promise() {
                promise
                    .finish::<JsValue>()
                    .catch(&ctx)
                    .map_err(|e| anyhow!("{filename}: {e}"))?
            } else {
                value
            };
            if value.is_undefined() {
                return Ok(Value::Null);
            }
            let text = ctx
                .json_stringify(value)
                .catch(&ctx)
                .map_err(|e| anyhow!("{filename}: {e}"))?
                .map(|s| s.to_string())
                .transpose()
                .map_err(|e| anyhow!("{filename}: {e}"))?;
            Ok(text
                .and_then(|s| serde_json::from_str(&s).ok())
                .unwrap_or(Value::Null))
        });
        self.deadline.store(0, Ordering::Relaxed);
        result
    }
    pub fn frame(&self, time: f64) -> Result<()> {
        self.eval_named(&format!("__frame({time})"), "field:frame", 200)?;
        Ok(())
    }
    pub fn event(&self, event: Value) -> Result<()> {
        self.eval_named(
            &format!("__event({})", json!(event.to_string())),
            "field:event",
            500,
        )?;
        Ok(())
    }
    pub fn target(&self) -> Arc<Target> {
        self.gpu.borrow().target.clone()
    }
    pub fn resize(&self, width: u32, height: u32) -> Result<()> {
        self.gpu.borrow_mut().resize(width, height);
        self.event(json!({"type":"resize","width":width,"height":height}))
    }
    pub fn snapshot(&self) -> Result<Vec<u8>> {
        self.gpu.borrow().snapshot()
    }
    fn poll_gpu_validation(&mut self, output: &Output) {
        let errors = self.gpu.borrow().poll_validation_errors();
        if !errors.is_empty() {
            // A genuinely invalid renderer pauses through the usual recovery
            // path. Pending successful validations never stop animation/input.
            self.running = false;
            for error in errors {
                output.send(Notice::Error(format!(
                    "Renderer paused: {error} [{}]",
                    self.source_path
                )));
            }
        }
    }
}

pub fn spawn(device: wgpu::Device, queue: wgpu::Queue, notice: Sender<Notice>) -> Client {
    spawn_with_session(device, queue, notice, PathBuf::from(".local/renderer.json"))
}
/// The surface owner requests each frame after acquiring a vsynced surface image.
/// There is no independent animation timer in this mode.
pub fn spawn_for_surface(
    device: wgpu::Device,
    queue: wgpu::Queue,
    notice: Sender<Notice>,
) -> Client {
    crate::renderer_process::spawn(
        device,
        queue,
        notice,
        std::env::current_exe().expect("Current executable"),
        std::env::current_dir().expect("Workspace directory"),
    )
}
fn spawn_with_session(
    device: wgpu::Device,
    queue: wgpu::Queue,
    notice: Sender<Notice>,
    session: PathBuf,
) -> Client {
    spawn_with_clock(device, queue, notice, session, false)
}
pub(crate) fn spawn_with_clock(
    device: wgpu::Device,
    queue: wgpu::Queue,
    notice: Sender<Notice>,
    session: PathBuf,
    surface_driven: bool,
) -> Client {
    let notice = Output::from(notice);
    let (tx, rx) = crossbeam_channel::unbounded::<Request>();
    std::thread::spawn(move || {
        let create = |script: &Script| {
            Engine::from_script(
                Gpu::new(device.clone(), queue.clone(), 960, 640),
                script,
                notice.clone(),
            )
        };
        let saved = if crate::renderer_process::skip_saved_renderer() {
            builtin_path("dots").and_then(Script::read)
        } else {
            Script::restore(&session)
        };
        let engine = match saved.and_then(|script| create(&script)) {
            Ok(engine) => engine,
            Err(error) => {
                notice.send(Notice::Error(format!("Saved renderer: {error}")));
                match builtin_path("dots")
                    .and_then(Script::read)
                    .and_then(|script| create(&script))
                {
                    Ok(engine) => engine,
                    Err(error) => {
                        notice.send(Notice::Error(error.to_string()));
                        return;
                    }
                }
            }
        };
        notice.send(Notice::Target(engine.gpu.borrow().target.clone()));
        let engine = Rc::new(RefCell::new(engine));
        let events = Rc::new(RefCell::new(Vec::<Value>::new()));
        let mut registry = ToolSet {
            install: InstallRenderer {
                engine: engine.clone(),
                device: device.clone(),
                queue: queue.clone(),
                session,
                output: notice.clone(),
            },
            evaluate: EvaluateJs {
                engine: engine.clone(),
            },
            inspect: GetRuntime {
                engine: engine.clone(),
                events: events.clone(),
            },
            console: ReadConsole {
                console: notice.console.clone(),
            },
            events: ReadEvents {
                events: events.clone(),
            },
        }
        .into_registry();
        let start = Instant::now();
        loop {
            let tick = Instant::now();
            // Surface-driven workers sleep until input, a tool, or a presentation
            // request arrives. Tools and input still work while no surface draws.
            let mut first = if surface_driven {
                match rx.recv() {
                    Ok(request) => Some(request),
                    Err(_) => return,
                }
            } else {
                None
            };
            for _ in 0..128 {
                let request = match first.take().map(Ok).unwrap_or_else(|| rx.try_recv()) {
                    Ok(r) => r,
                    Err(crossbeam_channel::TryRecvError::Empty) => break,
                    Err(crossbeam_channel::TryRecvError::Disconnected) => return,
                };
                if matches!(&request.command, Command::Host(HostCommand::Shutdown)) {
                    drop(registry);
                    drop(engine);
                    drop(device);
                    drop(queue);
                    let _ = request.reply.send(json!({"ok":true,"result":null}));
                    return;
                }
                let tool_name = match &request.command {
                    Command::Tool { name, .. } => Some(name.clone()),
                    _ => None,
                };
                let result = (|| -> Result<Value> {
                    match request.command {
                        Command::Tool { name, args } => registry.execute(&name, args),
                        Command::Host(HostCommand::Frame) => {
                            if engine.borrow().running {
                                let frame = engine.borrow().frame(start.elapsed().as_secs_f64());
                                if let Err(error) = frame {
                                    engine.borrow_mut().running = false;
                                    notice.send(Notice::Error(format!("Renderer paused: {error}")));
                                }
                            }
                            engine.borrow_mut().poll_gpu_validation(&notice);
                            Ok(Value::Null)
                        }
                        Command::Host(HostCommand::Capture(path)) => {
                            write_file(
                                path.to_str().context("Capture path must be UTF-8")?,
                                &engine.borrow().snapshot()?,
                            )?;
                            Ok(json!({"path":path}))
                        }
                        Command::Host(HostCommand::Event(event)) => {
                            let mut engine = engine.borrow_mut();
                            if event["type"] == "resize" {
                                let w = event["width"].as_u64().unwrap_or(1) as u32;
                                let h = event["height"].as_u64().unwrap_or(1) as u32;
                                engine.gpu.borrow_mut().resize(w, h);
                                notice.send(Notice::Target(engine.gpu.borrow().target.clone()));
                            }
                            {
                                let mut events = events.borrow_mut();
                                events.push(event.clone());
                                if events.len() > 128 {
                                    events.remove(0);
                                }
                            }
                            // Keep host dimensions current even when a broken input callback is paused.
                            if engine.events_running {
                                if let Err(error) = engine.event(event) {
                                    engine.events_running = false;
                                    notice.send(Notice::Error(format!(
                                        "Input handler paused: {error}"
                                    )));
                                }
                            } else if event["type"] == "resize" {
                                engine.eval(
                                    &format!(
                                        "api.width={};api.height={};",
                                        engine.gpu.borrow().target.width,
                                        engine.gpu.borrow().target.height
                                    ),
                                    500,
                                )?;
                            }
                            Ok(Value::Null)
                        }
                        Command::Host(HostCommand::Resume) => {
                            let mut engine = engine.borrow_mut();
                            engine.running = true;
                            engine.events_running = true;
                            Ok(Value::Null)
                        }
                        Command::Host(HostCommand::Shutdown) => {
                            unreachable!("Shutdown is handled before dispatch")
                        }
                    }
                })();
                let answer = match result {
                    Ok(v) => json!({"ok":true,"result":v}),
                    Err(e) => {
                        if let Some(name) = tool_name {
                            notice.send(Notice::Error(format!("{name} failed: {e:#}")));
                        }
                        json!({"ok":false,"error":format!("{e:#}")})
                    }
                };
                let _ = request.reply.send(answer);
            }
            if !surface_driven && engine.borrow().running {
                let frame = engine.borrow().frame(start.elapsed().as_secs_f64());
                if let Err(e) = frame {
                    engine.borrow_mut().running = false;
                    notice.send(Notice::Error(format!("Renderer paused: {e}")));
                }
            }
            engine.borrow_mut().poll_gpu_validation(&notice);
            // Headless clients have no display surface to provide a clock.
            if !surface_driven {
                std::thread::sleep(Duration::from_millis(16).saturating_sub(tick.elapsed()));
            }
        }
    });
    Client { tx }
}

#[cfg(test)]
mod tests {
    use super::*;
    static GPU_TEST: std::sync::Mutex<()> = std::sync::Mutex::new(());
    fn engine(source: &str) -> Engine {
        let (tx, _) = crossbeam_channel::unbounded();
        Engine::new(Gpu::headless(320, 240).unwrap(), source, tx).unwrap()
    }
    #[test]
    fn embedded_documentation_is_available_without_source_files() {
        let root = std::env::current_dir()
            .unwrap()
            .join(".local/tests/embedded-docs");
        prepare_workspace(&root).unwrap();
        assert_eq!(
            std::fs::read_to_string(root.join(".local/field/api.js")).unwrap(),
            API
        );
        assert_eq!(
            std::fs::read_to_string(root.join(".local/field/examples/dots.js")).unwrap(),
            DEFAULT
        );
        assert_eq!(
            std::fs::read_to_string(root.join(".local/field/text.js")).unwrap(),
            TEXT_API
        );
        assert_eq!(
            std::fs::read_to_string(root.join(".local/field/examples/text.js")).unwrap(),
            include_str!("../examples/text.js")
        );
        prepare_workspace(&root).unwrap();
    }
    #[test]
    fn console_error_records_once_and_notifies_host() {
        let (tx, rx) = crossbeam_channel::unbounded();
        let output = Output::from(tx);
        output.log("error", "script problem");
        assert!(matches!(rx.recv().unwrap(),Notice::Error(message) if message=="script problem"));
        assert_eq!(
            output.read_console(&json!({}))["entries"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        assert!(rx.try_recv().is_err());
        output.log("warn", "warning");
        assert!(matches!(rx.recv().unwrap(), Notice::Log(_)));
    }
    #[test]
    fn delayed_validation_keeps_callbacks_running_and_reports_errors_once() {
        use std::{future::poll_fn, sync::atomic::AtomicBool, task::Poll};
        let _lock = GPU_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let (tx, rx) = crossbeam_channel::unbounded();
        let output = Output::from(tx);
        let mut e = Engine::new(
            Gpu::headless(64, 64).unwrap(),
            "api.state.frames=0;api.state.inputs=0;api.onFrame(()=>api.state.frames++);api.onEvent(()=>api.state.inputs++);",
            output.clone(),
        ).unwrap();
        let ready = Arc::new(AtomicBool::new(false));
        let gate = ready.clone();
        e.gpu.borrow().defer_validation_for_test(
            "buffer upload, handle 123",
            poll_fn(move |_| {
                if !gate.load(Ordering::Relaxed) {
                    return Poll::Pending;
                }
                Poll::Ready(Some(wgpu::Error::Validation {
                    source: Box::new(std::io::Error::other("late validation failure")),
                    description: "late validation failure".into(),
                }))
            }),
        );
        for i in 0..10 {
            e.frame(i as f64).unwrap();
            e.event(json!({"type":"pointermove","x":i,"y":0})).unwrap();
            e.poll_gpu_validation(&output);
        }
        assert!(e.running, "Pending validation must not pause animation");
        assert_eq!(
            e.eval("[api.state.frames,api.state.inputs]", 100).unwrap(),
            json!([11, 10])
        );
        assert!(rx.try_recv().is_err());
        ready.store(true, Ordering::Relaxed);
        e.poll_gpu_validation(&output);
        assert!(
            !e.running,
            "A confirmed invalid renderer uses normal recovery"
        );
        let Notice::Error(message) = rx.try_recv().unwrap() else {
            panic!("Expected error notice")
        };
        assert!(message.contains("GPU validation (buffer upload, handle 123)"));
        assert!(message.contains("late validation failure"));
        assert!(message.contains(&e.source_path));
        // Polling continues while paused, without repeating already reported errors.
        e.poll_gpu_validation(&output);
        assert!(rx.try_recv().is_err());
        let console = output.read_console(&json!({}));
        assert_eq!(console["entries"].as_array().unwrap().len(), 1);
        assert_eq!(console["entries"][0]["message"], message);
        assert_eq!(
            e.eval("6*7", 100).unwrap(),
            42,
            "Tools remain usable after a GPU error"
        );
    }
    #[test]
    fn gpu_compute_binary_files_and_error_recovery() {
        let _lock = GPU_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let e = engine(DEFAULT);
        let value=e.eval(r#"(()=>{
            const g=api.gpu;
            const b=g.createBuffer({size:16,usage:GPUBufferUsage.STORAGE|GPUBufferUsage.COPY_DST|GPUBufferUsage.COPY_SRC});
            g.writeBuffer(b,new Uint32Array([1,2,3,4]));
            const m=g.createShaderModule({code:'@group(0) @binding(0) var<storage,read_write> values:array<u32>; @compute @workgroup_size(1) fn main(@builtin(global_invocation_id) id:vec3u){values[id.x]*=3u;}'});
            const p=g.createComputePipeline({compute:{module:m}});
            const group=g.createBindGroup({layout:g.getBindGroupLayout(p,0,'compute'),entries:[{binding:0,resource:{kind:'buffer',id:b}}]});
            g.submit([{op:'compute',commands:[{op:'pipeline',id:p},{op:'group',index:0,id:group},{op:'dispatch',x:4}]}]);
            api.files.write('.local/test-bytes.bin',new Uint32Array([11,22,33,44]));
            const disk=new Uint32Array(api.files.read('.local/test-bytes.bin'));
            const atlas=g.createTexture({size:[api.font.width,api.font.height],format:'r8unorm',usage:GPUTextureUsage.COPY_DST|GPUTextureUsage.TEXTURE_BINDING});
            g.writeTexture(atlas,api.files.read('@font/atlas'));
            return {gpu:Array.from(new Uint32Array(g.readBuffer(b))),disk:Array.from(disk),docs:api.help('gpu.submit').includes('Batched encoder'),font:api.font.pixels.length};
        })()"#,5000).unwrap();
        assert_eq!(value["gpu"], json!([3, 6, 9, 12]));
        assert_eq!(value["disk"], json!([11, 22, 33, 44]));
        assert_eq!(value["docs"], true);
        assert_eq!(value["font"], 1024 * 1024);
        assert!(e
            .eval(
                "api.gpu.createShaderModule({code:'definitely invalid'})",
                1000
            )
            .is_err());
        let before = Instant::now();
        assert!(e.eval("while(true){}", 40).is_err());
        assert!(before.elapsed() < Duration::from_secs(2));
        assert_eq!(e.eval("6*7", 1000).unwrap(), 42);
        e.frame(1.).unwrap();
        let image = image::load_from_memory(&e.snapshot().unwrap())
            .unwrap()
            .into_rgba8();
        assert!(image.pixels().any(|p| p[1] > 100));
        std::fs::remove_file(".local/test-bytes.bin").unwrap();
    }
    #[test]
    fn gpu_waits_preserve_script_budget_and_busy_scripts_still_interrupt() {
        let _lock = GPU_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let e = engine("");
        let deadline = e.deadline.clone();
        e.ctx.with(|ctx| {
            ctx.globals()
                .set(
                    "__testGpuWait",
                    Function::new(ctx.clone(), move || {
                        let _wait = NativeGpuWait::new(&deadline);
                        std::thread::sleep(Duration::from_millis(250));
                    })
                    .unwrap(),
                )
                .unwrap();
        });
        // Enough bytecode after the native wait to force the interrupt handler to run.
        assert_eq!(
            e.eval(
                "(()=>{__testGpuWait();let n=0;for(let i=0;i<20000;i++)n++;return n})()",
                100
            )
            .unwrap(),
            20000
        );
        assert!(e.eval("__testGpuWait();while(true){}", 40).is_err());
        assert_eq!(e.deadline.load(Ordering::Relaxed), 0);
        assert_eq!(e.eval("6*7", 100).unwrap(), 42);
    }

    #[test]
    fn sdf_text_draws_pixels_and_only_explicit_actions_emit() {
        let _lock = GPU_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let (tx, rx) = crossbeam_channel::unbounded();
        let e = Engine::new(
            Gpu::headless(960, 640).unwrap(),
            include_str!("../examples/sdf.js"),
            tx,
        )
        .unwrap();
        let image = image::load_from_memory(&e.snapshot().unwrap())
            .unwrap()
            .into_rgba8();
        assert!(
            image.pixels().filter(|p| p[0] > 150 && p[1] > 150).count() > 1500,
            "SDF text should draw visible glyphs"
        );
        e.event(json!({"type":"pointerdown","x":0,"y":0})).unwrap();
        assert!(rx.try_recv().is_err());
        // Install a tiny local event handler without touching persistent demo state.
        e.eval(
            "api.onEvent(e=>{if(e.x===123)api.emit('test',{id:'button'})})",
            1000,
        )
        .unwrap();
        e.event(json!({"type":"pointerdown","x":123,"y":1}))
            .unwrap();
        assert!(
            matches!(rx.recv_timeout(Duration::from_secs(1)).unwrap(),Notice::Action(v) if v["type"]=="test")
        );
    }
    #[test]
    fn default_text_is_embedded_banded_flux_and_preserves_legacy_font() {
        let _lock = GPU_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let e = engine(include_str!("../examples/text.js"));
        let info = e.eval("({method:api.text.method, docs:api.help('text.createRenderer').includes('banded event-flux'), curves:api.files.read('@font/curves').byteLength, bands:api.files.read('@font/bands').byteLength, legacy:api.font.pixels.length})", 1000).unwrap();
        assert_eq!(info["method"], "banded-event-flux");
        assert_eq!(info["docs"], true);
        assert!(info["curves"].as_u64().unwrap() > 0);
        assert!(info["bands"].as_u64().unwrap() > 0);
        assert_eq!(info["legacy"], 1024 * 1024);
        let image = image::load_from_memory(&e.snapshot().unwrap())
            .unwrap()
            .into_rgba8();
        assert!(image.pixels().filter(|p| p[0] > 150 && p[1] > 150).count() > 1000);
    }
    #[test]
    fn surface_clock_renders_only_requested_frames_and_handles_idle_input() {
        let _lock = GPU_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let g = Gpu::headless(64, 64).unwrap();
        let (tx, _) = crossbeam_channel::unbounded();
        let session = PathBuf::from(".local/tests/surface-clock/renderer.json");
        let _ = std::fs::remove_file(&session);
        let client = spawn_with_clock(g.device, g.queue, tx, session, true);
        let eval = |code: &str| {
            let answer = client
                .request("evaluate_js", json!({"code":code}))
                .recv_timeout(Duration::from_secs(10))
                .unwrap();
            assert_eq!(answer["ok"], true, "{answer}");
            answer["result"].clone()
        };
        eval("globalThis.frames=0;globalThis.inputs=0;globalThis.times=[];api.onFrame(({time})=>{frames++;times.push(time)});api.onEvent(()=>inputs++);");
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(eval("return frames"), 0, "No autonomous animation timer");
        let answer = client
            .host(HostCommand::Event(
                json!({"type":"resize","width":128,"height":96}),
            ))
            .recv_timeout(Duration::from_secs(2))
            .unwrap();
        assert_eq!(answer["ok"], true);
        assert_eq!(eval("return inputs"), 1, "Input works without presentation");
        for _ in 0..5 {
            let answer = client
                .host(HostCommand::Frame)
                .recv_timeout(Duration::from_secs(2))
                .unwrap();
            assert_eq!(answer["ok"], true);
        }
        assert_eq!(eval("return {frames,width:api.width,height:api.height,monotonic:times.every((t,i)=>!i||t>=times[i-1])}"), json!({"frames":5,"width":128,"height":96,"monotonic":true}));
        eval("api.onFrame(()=>{throw Error('surface-clock-failure')})");
        client.frame().unwrap();
        assert_eq!(eval("return 6*7"), 42, "Tools survive a failed frame");
        eval("api.onFrame(()=>frames++)");
        client.frame().unwrap();
        assert_eq!(eval("return frames"), 5, "Failed animation stays paused");
        client
            .host(HostCommand::Resume)
            .recv_timeout(Duration::from_secs(2))
            .unwrap();
        client.frame().unwrap();
        assert_eq!(eval("return frames"), 6);
        client
            .host(HostCommand::Shutdown)
            .recv_timeout(Duration::from_secs(2))
            .unwrap();
    }
    #[test]
    fn failed_install_preserves_canvas_and_worker_recovers() {
        let _lock = GPU_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let g = Gpu::headless(64, 64).unwrap();
        let (tx, rx) = crossbeam_channel::unbounded();
        let session = PathBuf::from(".local/tests/recovery/renderer.json");
        let _ = std::fs::remove_file(&session);
        write_file(".local/tests/recovery/infinite.js", b"while(true){}").unwrap();
        let client = spawn_with_session(g.device, g.queue, tx, session);
        rx.recv_timeout(Duration::from_secs(10)).unwrap();
        let reply = client
            .request(
                "install_renderer",
                json!({"path":".local/tests/recovery/infinite.js"}),
            )
            .recv_timeout(Duration::from_secs(10))
            .unwrap();
        assert_eq!(reply["ok"], false);
        let reply = client
            .request("get_runtime", json!({}))
            .recv_timeout(Duration::from_secs(2))
            .unwrap();
        assert_eq!(reply["ok"], true);
        assert_ne!(reply["result"]["source"], "while(true){}");
        client
            .request(
                "evaluate_js",
                json!({"code":"api.onEvent(()=>{while(true){}})"}),
            )
            .recv_timeout(Duration::from_secs(2))
            .unwrap();
        client.input(json!({"type":"pointerdown","x":1,"y":1}));
        for x in 0..20 {
            client.input(json!({"type":"pointermove","x":x,"y":0}));
        }
        let reply = client
            .request("get_runtime", json!({}))
            .recv_timeout(Duration::from_secs(2))
            .unwrap();
        assert_eq!(reply["result"]["eventsRunning"], false);
        client.request("evaluate_js",json!({"code":"console.log('console-test-log');console.warn('console-test-warn');console.error('console-test-error');console.error(Error('console-error-object'));throw Error('console-test-throw')"})).recv_timeout(Duration::from_secs(2)).unwrap();
        let console = client
            .request("read_console", json!({}))
            .recv_timeout(Duration::from_secs(2))
            .unwrap()["result"]
            .clone();
        let entries = console["entries"].as_array().unwrap();
        assert!(entries
            .iter()
            .any(|e| e["level"] == "log" && e["message"] == "console-test-log"));
        assert!(entries
            .iter()
            .any(|e| e["level"] == "warn" && e["message"] == "console-test-warn"));
        for message in [
            "install_renderer failed",
            "Input handler paused",
            "console-test-error",
            "console-test-throw",
            "console-error-object",
        ] {
            assert!(
                entries
                    .iter()
                    .any(|e| e["level"] == "error"
                        && e["message"].as_str().unwrap().contains(message)),
                "Missing console error: {message}"
            );
        }
        assert_eq!(
            client
                .request("read_console", json!({}))
                .recv_timeout(Duration::from_secs(2))
                .unwrap()["result"],
            console
        );
        let cursor = console["next_id"].as_u64().unwrap();
        client
            .request(
                "evaluate_js",
                json!({"code":"api.onFrame(()=>{throw Error('console-test-frame')})"}),
            )
            .recv_timeout(Duration::from_secs(2))
            .unwrap();
        loop {
            match rx.recv_timeout(Duration::from_secs(2)).unwrap() {
                Notice::Error(message) if message.contains("Renderer paused") => break,
                Notice::Action(_) => panic!("Errors must not wake the agent"),
                _ => {}
            }
        }
        let console = client
            .request("read_console", json!({"after_id":cursor}))
            .recv_timeout(Duration::from_secs(2))
            .unwrap();
        assert!(console["result"]["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["message"]
                .as_str()
                .unwrap()
                .contains("console-test-frame")));
        let from_js = client
            .request(
                "evaluate_js",
                json!({"code":"return api.readConsole({after_id:0,limit:1})"}),
            )
            .recv_timeout(Duration::from_secs(2))
            .unwrap();
        assert_eq!(from_js["result"]["entries"][0], entries[0]);
        client
            .host(HostCommand::Shutdown)
            .recv_timeout(Duration::from_secs(2))
            .unwrap();
    }
    #[test]
    fn file_install_evaluation_explicit_reload_and_source_locations() {
        let _lock = GPU_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let root = ".local/tests/script files";
        let path = format!("{root}/desktop.js");
        let eval_path = format!("{root}/update.js");
        let session = PathBuf::from(format!("{root}/renderer.json"));
        let _ = std::fs::remove_file(&session);
        write_file(&path, b"api.state.fileCounter=1;\napi.onFrame(()=>{});").unwrap();
        let g = Gpu::headless(64, 64).unwrap();
        let (tx, _) = crossbeam_channel::unbounded();
        let client = spawn_with_session(g.device, g.queue, tx, session.clone());
        let call = |op: &str, args: Value| {
            client
                .request(op, args)
                .recv_timeout(Duration::from_secs(10))
                .unwrap()
        };
        let installed = call("install_renderer", json!({"path":path}));
        assert_eq!(installed["ok"], true, "{installed}");
        let absolute = std::fs::canonicalize(&path)
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned();
        assert_eq!(installed["result"]["path"], absolute);
        write_file(&path, b"api.state.fileCounter=10;\napi.onFrame(()=>{});").unwrap();
        assert_eq!(
            call(
                "evaluate_js",
                json!({"code":"return api.state.fileCounter"})
            )["result"],
            1,
            "Edits must not execute automatically"
        );
        write_file(
            &eval_path,
            b"api.state.fileCounter += await Promise.resolve(2);\nreturn api.state.fileCounter;",
        )
        .unwrap();
        assert_eq!(call("evaluate_js", json!({"path":eval_path}))["result"], 3);
        assert_eq!(call("install_renderer", json!({"path":path}))["ok"], true);
        assert_eq!(
            call(
                "evaluate_js",
                json!({"code":"return api.state.fileCounter"})
            )["result"],
            10
        );
        // A bad edit remains on disk, but neither the live renderer nor its saved snapshot changes.
        write_file(&path, b"// first line\nconst broken = ;\n").unwrap();
        let failure = call("install_renderer", json!({"path":path}));
        assert_eq!(failure["ok"], false);
        assert!(
            failure["error"]
                .as_str()
                .unwrap()
                .contains(&format!("{absolute}:2")),
            "{failure}"
        );
        let status = call("get_runtime", json!({}));
        assert_eq!(status["result"]["sourcePath"], absolute);
        assert!(status["result"]["source"]
            .as_str()
            .unwrap()
            .contains("fileCounter=10"));
        assert_eq!(status["result"]["state"]["fileCounter"], 10);
        let saved = Script::restore(&session).unwrap();
        assert_eq!(saved.path, absolute);
        assert!(saved.code.contains("fileCounter=10"));
        write_file(
            &eval_path,
            b"// first line\n// second line\nthrow Error('file-eval-location');",
        )
        .unwrap();
        let eval_absolute = std::fs::canonicalize(&eval_path)
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned();
        let failure = call("evaluate_js", json!({"path":eval_path}));
        assert!(
            failure["error"]
                .as_str()
                .unwrap()
                .contains(&format!("{eval_absolute}:3")),
            "{failure}"
        );
        write_file(
            &eval_path,
            b"// first line\napi.onEvent(()=>{throw Error('file-event-location')});",
        )
        .unwrap();
        assert_eq!(call("evaluate_js", json!({"path":eval_path}))["ok"], true);
        client
            .host(HostCommand::Event(
                json!({"type":"pointerdown","x":1,"y":1}),
            ))
            .recv_timeout(Duration::from_secs(2))
            .unwrap();
        let console = call("read_console", json!({}));
        assert!(
            console["result"]["entries"]
                .as_array()
                .unwrap()
                .iter()
                .any(|e| e["message"]
                    .as_str()
                    .unwrap()
                    .contains(&format!("{eval_absolute}:2"))),
            "{console}"
        );
        for args in [
            json!({}),
            json!({"path":eval_path,"code":"return 1"}),
            json!({"path":format!("{root}/missing.js")}),
        ] {
            assert_eq!(call("evaluate_js", args)["ok"], false);
        }
        assert_eq!(
            call("install_renderer", json!({"code":"api.state.changed=true"}))["ok"],
            false
        );
        assert_eq!(
            call(
                "install_renderer",
                json!({"path":format!("{root}/missing.js")})
            )["ok"],
            false
        );
        client
            .host(HostCommand::Shutdown)
            .recv_timeout(Duration::from_secs(2))
            .unwrap();
        // Reopening the saved session uses the last successful bytes, even with a broken file on disk.
        let g = Gpu::headless(64, 64).unwrap();
        let (tx, _) = crossbeam_channel::unbounded();
        let client = spawn_with_session(g.device, g.queue, tx, session);
        let status = client
            .request("get_runtime", json!({}))
            .recv_timeout(Duration::from_secs(10))
            .unwrap();
        assert_eq!(status["result"]["state"]["fileCounter"], 10);
        assert_eq!(status["result"]["sourcePath"], absolute);
        client
            .host(HostCommand::Shutdown)
            .recv_timeout(Duration::from_secs(2))
            .unwrap();
    }
}
