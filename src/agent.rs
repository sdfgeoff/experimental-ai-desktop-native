use crossbeam_channel::{Receiver, Sender};
use field_native::{runtime, tools::ToolSet};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, VecDeque},
    io::{BufRead, BufReader, Write},
    process::{Child, ChildStdin, Command, Stdio},
    time::{Duration, Instant},
};

pub enum CommandIn {
    Submit(String),
    Semantic(Value),
    ConsoleError,
    SetFastMode(bool),
    New,
    Stop,
    Shutdown,
}
#[derive(Clone, Debug)]
pub enum Event {
    Status { connected: bool, busy: bool },
    Text(String),
    Error(String),
    Log(String),
    Fresh,
}
#[derive(Clone)]
pub struct Client {
    pub tx: Sender<CommandIn>,
}
struct Pending {
    kind: &'static str,
    generation: u64,
    sent: Instant,
    text: Option<String>,
}
struct Tool {
    id: Value,
    rx: Receiver<Value>,
    generation: u64,
}
struct Server {
    child: Child,
    input: ChildStdin,
}
impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Server {
    fn start(tx: Sender<Value>, ui: Sender<Event>, connection: u64) -> anyhow::Result<Self> {
        let bin = std::env::var("CODEX_BIN").unwrap_or_else(|_| "codex".into());
        let mut child = Command::new(bin)
            .arg("app-server")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let input = child.stdin.take().unwrap();
        let output = child.stdout.take().unwrap();
        let errors = child.stderr.take().unwrap();
        std::thread::spawn(move || {
            for line in BufReader::new(output).lines() {
                match line {
                    Ok(line) => {
                        if let Ok(mut v) = serde_json::from_str::<Value>(&line) {
                            v["__connection"] = json!(connection);
                            let _ = tx.send(v);
                        }
                    }
                    Err(_) => break,
                }
            }
            let _ = tx.send(json!({"method":"__disconnected","__connection":connection}));
        });
        std::thread::spawn(move || {
            for line in BufReader::new(errors).lines().map_while(Result::ok) {
                let _ = ui.send(Event::Log(line));
            }
        });
        Ok(Self { child, input })
    }
    fn send(&mut self, v: Value) -> std::io::Result<()> {
        writeln!(self.input, "{v}")?;
        self.input.flush()
    }
}
fn instructions() -> String {
    String::from("You control Field, an experimental native GPU desktop. You have full computer/network access through your normal tools. Keep authored JavaScript in normal project files such as renderers/desktop.js. Edit these files on disk with your normal tools, then explicitly run install_renderer({path}). For scripts that update the current runtime, use evaluate_js({path}); keep evaluate_js({code}) for small inspections. Files are not watched. get_runtime includes the installed sourcePath and source snapshot. Before your first renderer, read .local/field/api.js and the bundled examples in .local/field/examples/ (text.js demonstrates the default banded event-flux text renderer). These files come from the installed application; no source checkout is needed. The API is a small native WebGPU-style subset, not browser WebGPU: no DOM, Canvas2D, WebGL, or browser globals. api.help(path) and function.toString() expose source documentation. Keep meaningful interaction local via api.onEvent; explicit api.emit(type,payload) requests your attention. After installing or changing a renderer, check read_console for script/GPU errors and fix new errors before finishing. The virtual console also holds console.log/warn/error output; use after_id to read incrementally. An error prompts you to check the console when idle; errors during a turn are recorded without queuing another prompt. No screenshots are supplied automatically. Use terminal/Python to prepare files, then api.files to upload bytes/images to GPU. Use api.text.createRenderer() for text by default; it integrates original glyph coverage with conservative bands. api.font is a legacy SDF interface retained for compatibility. Read .local/field/text.js for its implementation. The host owns the bottom prompt bar, also rendered with event-flux text. Preserve the user’s workspace and renderer state when appropriate. Answer concisely and make interfaces directly on the canvas.")
}
struct Actor {
    server: Option<Server>,
    incoming: Sender<Value>,
    ui: Sender<Event>,
    runtime: runtime::Client,
    serial: u64,
    pending: HashMap<u64, Pending>,
    tools: Vec<Tool>,
    generation: u64,
    connection: u64,
    stop_requested: bool,
    semantic: Vec<Value>,
    initialized: bool,
    fast_mode: bool,
    thread: Option<String>,
    turn: Option<String>,
    starting: bool,
    starting_id: Option<u64>,
    queue: VecDeque<String>,
}
impl Actor {
    fn status(&self) {
        let _ = self.ui.send(Event::Status {
            connected: self.initialized,
            busy: self.starting || self.turn.is_some() || !self.queue.is_empty(),
        });
    }
    fn call(&mut self, kind: &'static str, method: &str, params: Value, text: Option<String>) {
        self.serial += 1;
        let id = self.serial;
        if let Some(server) = self.server.as_mut() {
            match server.send(json!({"id":id,"method":method,"params":params})) {
                Ok(()) => {
                    self.pending.insert(
                        id,
                        Pending {
                            kind,
                            generation: self.generation,
                            sent: Instant::now(),
                            text,
                        },
                    );
                }
                Err(e) => self.fail(format!("Codex write failed: {e}")),
            }
        }
    }
    fn fail(&mut self, error: String) {
        self.server = None;
        self.pending.clear();
        self.tools.clear();
        self.initialized = false;
        self.thread = None;
        self.turn = None;
        self.starting = false;
        self.starting_id = None;
        self.stop_requested = false;
        self.queue.clear();
        self.semantic.clear();
        let _ = self.ui.send(Event::Error(error));
        self.status();
    }
    fn ensure(&mut self) {
        if self.server.is_none() {
            self.connection += 1;
            match Server::start(self.incoming.clone(), self.ui.clone(), self.connection) {
                Ok(server) => {
                    self.server = Some(server);
                    self.call("init","initialize",json!({"clientInfo":{"name":"field_native","version":"0.1.0"},"capabilities":{"experimentalApi":true}}),None);
                }
                Err(e) => self.fail(format!("Could not launch codex app-server: {e}")),
            }
        }
        self.pump();
    }
    fn pump(&mut self) {
        if self.turn.is_none()
            && !self.starting
            && self.queue.is_empty()
            && !self.semantic.is_empty()
        {
            self.queue.push_back(format!(
                "Native interface actions: {}",
                json!(std::mem::take(&mut self.semantic))
            ));
        }
        if self.stop_requested {
            if self.turn.is_some() {
                self.call(
                    "interrupt",
                    "turn/interrupt",
                    json!({"threadId":self.thread,"turnId":self.turn}),
                    None,
                );
                self.stop_requested = false;
            }
            self.status();
            return;
        }
        if !self.initialized || self.queue.is_empty() {
            self.status();
            return;
        }
        if self.thread.is_none() {
            if !self
                .pending
                .values()
                .any(|p| p.kind == "thread" && p.generation == self.generation)
            {
                self.call("thread","thread/start",json!({"cwd":std::env::current_dir().unwrap_or_default(),"sandbox":"danger-full-access","approvalPolicy":"never","developerInstructions":instructions(),"dynamicTools":ToolSet::definitions()}),None);
            }
        } else if self.turn.is_some() {
            // Steering requires the server's actual active turn id. Keep followups queued during startup.
            if !self
                .pending
                .values()
                .any(|p| p.kind == "steer" && p.generation == self.generation)
            {
                if let Some(text) = self.queue.pop_front() {
                    self.call("steer","turn/steer",json!({"threadId":self.thread,"expectedTurnId":self.turn,"input":[{"type":"text","text":text}]}),Some(text));
                }
            }
        } else if !self.starting {
            if let Some(text) = self.queue.pop_front() {
                self.starting = true;
                self.call(
                    "start",
                    "turn/start",
                    json!({"threadId":self.thread,"input":[{"type":"text","text":text}],"serviceTier":if self.fast_mode { "fast" } else { "default" }}),
                    Some(text),
                );
                if self.pending.contains_key(&self.serial) {
                    self.starting_id = Some(self.serial);
                }
            }
        }
        self.status();
    }
    fn submit(&mut self, text: String) {
        self.queue.push_back(text);
        self.ensure();
    }
    fn console_error(&mut self) {
        // Decide here, rather than using the UI's potentially stale busy status.
        if self.turn.is_none()
            && !self.starting
            && self.queue.is_empty()
            && self.semantic.is_empty()
            && !self.stop_requested
        {
            self.submit("An error was recorded in the virtual console. Check read_console (follow next_id with after_id until latest_id), fix the underlying issue, and check the console again.".into());
        }
    }
    fn message(&mut self, v: Value) {
        if v["__connection"]
            .as_u64()
            .is_some_and(|c| c != self.connection)
        {
            return;
        }
        if let Some(method) = v["method"].as_str() {
            let p = &v["params"];
            match method {
                "__disconnected" => {
                    self.fail("Codex disconnected. Submit to reconnect.".into());
                    return;
                }
                "item/tool/call" => {
                    let valid = p["threadId"].as_str() == self.thread.as_deref();
                    let name = p["tool"].as_str().unwrap_or("");
                    if valid && ToolSet::contains(name) {
                        self.tools.push(Tool {
                            id: v["id"].clone(),
                            rx: self.runtime.request(name, p["arguments"].clone()),
                            generation: self.generation,
                        });
                    } else {
                        self.reply_tool(
                            v["id"].clone(),
                            json!({"ok":false,"error":"Unknown tool or stale session"}),
                        );
                    }
                    return;
                }
                _ => {}
            }
            if !v["id"].is_null() {
                if let Some(server) = self.server.as_mut() {
                    let _=server.send(json!({"id":v["id"],"error":{"code":-32601,"message":"Unsupported native client request"}}));
                }
                return;
            }
            if p["threadId"].as_str() != self.thread.as_deref() {
                return;
            }
            match method {
                "turn/started" => {
                    self.turn = p["turn"]["id"].as_str().map(String::from);
                    self.starting = false;
                    self.starting_id = None;
                    self.pump();
                }
                "turn/completed" => {
                    if p["turn"]["id"].as_str() == self.turn.as_deref() {
                        self.turn = None;
                        self.starting = false;
                        self.starting_id = None;
                        self.stop_requested = false;
                        if let Some(error) = p["turn"]["error"]["message"].as_str() {
                            let _ = self.ui.send(Event::Error(error.into()));
                        }
                        self.pump();
                    }
                }
                "item/agentMessage/delta" => {
                    if let Some(delta) = p["delta"].as_str() {
                        let _ = self.ui.send(Event::Text(delta.into()));
                    }
                }
                "error" => {
                    let _ = self.ui.send(Event::Error(p.to_string()));
                }
                _ => {}
            }
            self.status();
            return;
        }
        let Some(id) = v["id"].as_u64() else {
            return;
        };
        let Some(pending) = self.pending.remove(&id) else {
            return;
        };
        if pending.generation != self.generation && pending.kind != "init" {
            return;
        }
        if !v["error"].is_null() {
            let error = v["error"]["message"]
                .as_str()
                .unwrap_or("Codex request failed")
                .to_string();
            if pending.kind == "steer" {
                if let Some(text) = pending.text {
                    self.queue.push_front(text);
                }
                self.turn = None;
                self.starting = false;
                self.pump();
            } else if pending.kind == "init" {
                self.fail(error);
                return;
            } else {
                self.starting = false;
                self.starting_id = None;
                self.stop_requested = false;
                self.queue.clear();
                self.semantic.clear();
                let _ = self.ui.send(Event::Error(error));
            }
            self.status();
            return;
        }
        let r = &v["result"];
        match pending.kind {
            "init" => {
                self.initialized = true;
                if let Some(s) = self.server.as_mut() {
                    let _ = s.send(json!({"method":"initialized"}));
                }
                self.pump();
            }
            "thread" => {
                self.thread = r["thread"]["id"].as_str().map(String::from);
                self.pump();
            }
            "start" => {
                if self.starting_id == Some(id) {
                    self.starting_id = None;
                    self.starting = false;
                    self.turn = r["turn"]["id"].as_str().map(String::from);
                }
                self.pump();
            }
            "steer" => self.pump(),
            _ => {}
        }
        self.status();
    }
    fn reply_tool(&mut self, id: Value, answer: Value) {
        if let Some(s) = self.server.as_mut() {
            let _=s.send(json!({"id":id,"result":{"success":answer["ok"]==true,"contentItems":[{"type":"inputText","text":answer.to_string()}]}}));
        }
    }
    fn tick(&mut self) {
        let mut ready = Vec::new();
        self.tools.retain(|t| match t.rx.try_recv() {
            Ok(v) => {
                ready.push((
                    t.id.clone(),
                    if t.generation == self.generation {
                        v
                    } else {
                        json!({"ok":false,"error":"Session reset"})
                    },
                ));
                false
            }
            Err(crossbeam_channel::TryRecvError::Disconnected) => {
                ready.push((t.id.clone(), json!({"ok":false,"error":"Runtime stopped"})));
                false
            }
            Err(_) => true,
        });
        for (id, answer) in ready {
            self.reply_tool(id, answer);
        }
        if self
            .pending
            .values()
            .any(|p| p.sent.elapsed() > Duration::from_secs(60))
        {
            self.fail("Codex request timed out. Submit to reconnect.".into());
        }
    }
}
pub fn spawn(runtime: runtime::Client, ui: Sender<Event>) -> Client {
    let (tx, rx) = crossbeam_channel::unbounded();
    let (incoming, messages) = crossbeam_channel::unbounded();
    std::thread::spawn(move || {
        let mut a = Actor {
            server: None,
            incoming,
            ui,
            runtime,
            serial: 0,
            pending: HashMap::new(),
            tools: Vec::new(),
            generation: 0,
            connection: 0,
            stop_requested: false,
            semantic: Vec::new(),
            initialized: false,
            fast_mode: false,
            thread: None,
            turn: None,
            starting: false,
            starting_id: None,
            queue: VecDeque::new(),
        };
        loop {
            crossbeam_channel::select! {
                recv(rx)->command=>match command{
                    Ok(CommandIn::Submit(text))=>a.submit(text),
                    Ok(CommandIn::Semantic(event))=>{a.semantic.push(event);a.ensure();},
                    Ok(CommandIn::ConsoleError)=>a.console_error(),
                    Ok(CommandIn::SetFastMode(enabled))=>a.fast_mode=enabled,
                    Ok(CommandIn::New)=>{if a.turn.is_some(){a.call("interrupt","turn/interrupt",json!({"threadId":a.thread,"turnId":a.turn}),None);}a.generation+=1;a.pending.retain(|_,p|p.kind=="init");a.semantic.clear();a.stop_requested=false;a.thread=None;a.turn=None;a.starting=false;a.starting_id=None;a.queue.clear();let _=a.ui.send(Event::Fresh);a.status();},
                    Ok(CommandIn::Stop)=>{a.queue.clear();a.semantic.clear();a.stop_requested=a.turn.is_some()||a.starting;a.pump();},
                    _=>break,
                },
                recv(messages)->message=>if let Ok(v)=message{a.message(v);},
                default(Duration::from_millis(20))=>{},
            }
            a.tick();
        }
    });
    Client { tx }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn actor() -> Actor {
        let mut child = Command::new("cat")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let input = child.stdin.take().unwrap();
        let (incoming, _) = crossbeam_channel::unbounded();
        let (ui, _) = crossbeam_channel::unbounded();
        let (tx, _) = crossbeam_channel::unbounded();
        Actor {
            server: Some(Server { child, input }),
            incoming,
            ui,
            runtime: runtime::Client { tx },
            serial: 0,
            pending: HashMap::new(),
            tools: Vec::new(),
            generation: 0,
            connection: 1,
            stop_requested: false,
            semantic: Vec::new(),
            initialized: true,
            fast_mode: false,
            thread: Some("thread".into()),
            turn: None,
            starting: false,
            starting_id: None,
            queue: VecDeque::new(),
        }
    }
    #[test]
    fn fast_mode_changes_new_turn_requests_without_changing_steering() {
        let mut a = actor();
        let mut child = Command::new("cat")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut output = BufReader::new(child.stdout.take().unwrap());
        a.server = Some(Server {
            input: child.stdin.take().unwrap(),
            child,
        });
        fn request(output: &mut impl BufRead) -> Value {
            let mut line = String::new();
            output.read_line(&mut line).unwrap();
            serde_json::from_str(&line).unwrap()
        }
        a.submit("standard".into());
        let wire = request(&mut output);
        assert_eq!(wire["method"], "turn/start");
        assert_eq!(wire["params"]["serviceTier"], "default");
        a.message(
            json!({"method":"turn/started","params":{"threadId":"thread","turn":{"id":"one"}}}),
        );
        a.fast_mode = true;
        a.submit("steer".into());
        let wire = request(&mut output);
        assert_eq!(wire["method"], "turn/steer");
        assert!(wire["params"].get("serviceTier").is_none());
        a.message(
            json!({"method":"turn/completed","params":{"threadId":"thread","turn":{"id":"one"}}}),
        );
        a.semantic.push(json!({"type":"button"}));
        a.pump();
        let wire = request(&mut output);
        assert_eq!(wire["method"], "turn/start");
        assert_eq!(wire["params"]["serviceTier"], "fast");
        a.message(
            json!({"method":"turn/started","params":{"threadId":"thread","turn":{"id":"two"}}}),
        );
        a.fast_mode = false;
        a.message(
            json!({"method":"turn/completed","params":{"threadId":"thread","turn":{"id":"two"}}}),
        );
        a.submit("standard again".into());
        assert_eq!(request(&mut output)["params"]["serviceTier"], "default");
    }
    #[test]
    fn followup_waits_for_turn_id_and_semantic_events_wait_for_completion() {
        let mut a = actor();
        a.submit("first".into());
        let first = a.serial;
        a.submit("steer me".into());
        a.semantic.push(json!({"type":"button"}));
        a.pump();
        assert_eq!(a.pending.len(), 1);
        assert_eq!(a.queue.len(), 1);
        a.message(
            json!({"method":"turn/started","params":{"threadId":"thread","turn":{"id":"turn1"}}}),
        );
        assert_eq!(a.pending.get(&a.serial).unwrap().kind, "steer");
        assert_eq!(a.semantic.len(), 1);
        a.message(json!({"id":first,"result":{"turn":{"id":"turn1"}}}));
        a.message(
            json!({"method":"turn/completed","params":{"threadId":"thread","turn":{"id":"turn1"}}}),
        );
        assert!(a.semantic.is_empty());
        assert!(a.starting);
        assert_eq!(a.pending.get(&a.serial).unwrap().kind, "start");
    }
    #[test]
    fn late_start_ack_and_old_connection_cannot_resurrect_completed_turn() {
        let mut a = actor();
        a.submit("first".into());
        let first = a.serial;
        a.message(
            json!({"method":"turn/started","params":{"threadId":"thread","turn":{"id":"turn1"}}}),
        );
        a.semantic.push(json!({"type":"button"}));
        a.message(
            json!({"method":"turn/completed","params":{"threadId":"thread","turn":{"id":"turn1"}}}),
        );
        let second = a.serial;
        a.message(json!({"id":first,"result":{"turn":{"id":"turn1"}}}));
        assert!(a.turn.is_none());
        assert_eq!(a.starting_id, Some(second));
        a.message(json!({"method":"__disconnected","__connection":0}));
        assert!(a.initialized);
    }
    #[test]
    fn stop_while_turn_is_starting_interrupts_as_soon_as_id_arrives() {
        let mut a = actor();
        a.submit("first".into());
        a.stop_requested = true;
        a.pump();
        a.message(
            json!({"method":"turn/started","params":{"threadId":"thread","turn":{"id":"turn1"}}}),
        );
        assert_eq!(a.pending.get(&a.serial).unwrap().kind, "interrupt");
        assert!(!a.stop_requested);
    }
    #[test]
    fn console_error_wakes_idle_agent_once_then_can_wake_a_later_idle_turn() {
        let mut a = actor();
        a.console_error();
        let first = a.serial;
        assert!(a.starting);
        assert!(a.pending[&first]
            .text
            .as_ref()
            .unwrap()
            .contains("read_console"));
        a.console_error();
        assert_eq!(a.serial, first);
        assert!(a.queue.is_empty());
        a.message(
            json!({"method":"turn/started","params":{"threadId":"thread","turn":{"id":"turn1"}}}),
        );
        a.console_error();
        a.message(
            json!({"method":"turn/completed","params":{"threadId":"thread","turn":{"id":"turn1"}}}),
        );
        assert!(!a.starting);
        assert!(a.queue.is_empty());
        a.console_error();
        assert!(a.starting);
        assert!(a.serial > first);
    }
    #[test]
    fn console_errors_do_not_steer_or_queue_prompts_for_existing_work() {
        for state in 0..4 {
            let mut a = actor();
            match state {
                0 => a.turn = Some("active".into()),
                1 => a.starting = true,
                2 => a.queue.push_back("user prompt".into()),
                _ => a.semantic.push(json!({"type":"button"})),
            }
            let queued = a.queue.clone();
            a.console_error();
            assert_eq!(a.serial, 0);
            assert_eq!(a.queue, queued);
        }
    }
}
