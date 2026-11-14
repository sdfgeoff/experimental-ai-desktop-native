use crate::{
    agent::{self, CommandIn},
    editor::Editor,
    speech,
};
use anyhow::Result;
use crossbeam_channel::{Receiver, TryRecvError};
use field_native::{
    gpu::{Gpu, Target},
    runtime::{self, Engine, HostCommand, Notice, Script},
};
use serde_json::{json, Value};
use std::{collections::VecDeque, sync::Arc};
use winit::{
    event::{ElementState, Ime, KeyEvent, Modifiers},
    keyboard::{Key, NamedKey},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    Canvas,
    Prompt,
    Reply,
    Source,
    Path,
}
impl Focus {
    fn name(self) -> &'static str {
        match self {
            Self::Canvas => "canvas",
            Self::Prompt => "prompt",
            Self::Reply => "reply",
            Self::Source => "source",
            Self::Path => "path",
        }
    }
}
pub struct App {
    runtime: runtime::Client,
    agent: agent::Client,
    notices: Receiver<Notice>,
    agent_events: Receiver<agent::Event>,
    pub target: Option<Arc<Target>>,
    host: Engine,
    host_notices: Receiver<Notice>,
    prompt: Editor,
    response: Editor,
    source: Editor,
    source_path: Editor,
    error: String,
    connected: bool,
    busy: bool,
    fast_mode: bool,
    submitted: bool,
    speech: speech::Client,
    speech_session: u64,
    speech_status: String,
    speech_partial: String,
    push_to_talk: bool,
    voice_space_held: bool,
    pub inspector: bool,
    logs: VecDeque<String>,
    pending: Vec<Receiver<Value>>,
    size: [u32; 2],
    pub canvas_height: u32,
    pub focus: Focus,
    pub buttons: u32,
    pub pointer: [f64; 2],
    pub modifiers: Modifiers,
    clipboard: Option<arboard::Clipboard>,
    ime_active: bool,
    state_key: String,
    host_dirty: bool,
}
impl App {
    pub fn new(device: wgpu::Device, queue: wgpu::Queue, width: u32, height: u32) -> Result<Self> {
        let (tx, notices) = crossbeam_channel::unbounded();
        #[cfg(not(test))]
        let runtime = runtime::spawn_for_surface(device.clone(), queue.clone(), tx);
        // Host-only unit tests run inside Rust's test harness, not the worker-capable
        // application executable. The process boundary is covered by integration tests.
        #[cfg(test)]
        let runtime = runtime::spawn(device.clone(), queue.clone(), tx);
        let (tx, agent_events) = crossbeam_channel::unbounded();
        let agent = agent::spawn(runtime.clone(), tx);
        let (tx, host_notices) = crossbeam_channel::unbounded();
        let host = Engine::from_script(
            Gpu::new(device, queue, width, height),
            &Script {
                path: "field:host.js".into(),
                code: include_str!("../js/host.js").into(),
            },
            tx,
        )?;
        let mut source_path = Editor::default();
        source_path.set(".local/inspector.js".into());
        Ok(Self {
            runtime,
            agent,
            notices,
            agent_events,
            target: None,
            host,
            host_notices,
            prompt: Editor::default(),
            response: Editor::default(),
            source: Editor::default(),
            source_path,
            error: String::new(),
            connected: false,
            busy: false,
            fast_mode: false,
            submitted: false,
            speech: speech::Client::new(),
            speech_session: 0,
            speech_status: String::new(),
            speech_partial: String::new(),
            push_to_talk: false,
            voice_space_held: false,
            inspector: false,
            logs: VecDeque::new(),
            pending: vec![],
            size: [0, 0],
            canvas_height: height,
            focus: Focus::Prompt,
            buttons: 0,
            pointer: [0., 0.],
            modifiers: Modifiers::default(),
            clipboard: None,
            ime_active: false,
            state_key: String::new(),
            host_dirty: true,
        })
    }
    fn request(&mut self, op: &str, args: Value) {
        self.pending.push(self.runtime.request(op, args));
    }
    fn request_host(&mut self, command: HostCommand) {
        self.pending.push(self.runtime.host(command));
    }
    fn install_builtin(&mut self, name: &str) {
        match runtime::builtin_path(name) {
            Ok(path) => self.request("install_renderer", json!({"path":path})),
            Err(error) => self.error = error.to_string(),
        }
    }
    fn save_and_reload(&mut self) {
        match runtime::write_file(&self.source_path.text, self.source.text.as_bytes()) {
            Ok(()) => self.request("install_renderer", json!({"path":self.source_path.text})),
            Err(error) => self.error = error.to_string(),
        }
    }
    fn log(&mut self, s: String) {
        self.logs.push_back(s);
        while self.logs.len() > 100 {
            self.logs.pop_front();
        }
    }
    fn start_voice(&mut self) {
        if !self.speech_status.is_empty() {
            return;
        }
        self.speech_session += 1;
        self.speech_status = "starting".into();
        self.speech_partial.clear();
        self.focus = Focus::Prompt;
        self.speech.start(self.speech_session);
        self.host_dirty = true;
    }
    pub fn focus_lost(&mut self) {
        self.stop_voice();
        self.voice_space_held = false;
    }
    pub fn stop_voice(&mut self) {
        self.push_to_talk = false;
        if matches!(self.speech_status.as_str(), "starting" | "listening") {
            self.speech.stop();
            self.speech_status = "finishing".into();
            self.host_dirty = true;
        }
    }
    fn submit(&mut self) {
        if !self.speech_status.is_empty() {
            self.stop_voice();
            return;
        }
        let text = self.prompt.text.trim().to_string();
        if text.is_empty() {
            return;
        }
        self.prompt.set(String::new());
        match text.as_str(){
            "/speech-info"=>self.response.set(speech::info()),
            "/new"=>{let _=self.agent.tx.send(CommandIn::New);self.response.set(String::new());self.error.clear();},
            "/reset"=>{let _=self.agent.tx.send(CommandIn::New);self.install_builtin("dots");self.response.set(String::new());self.error.clear();},
            "/inspect"=>{self.inspector = !self.inspector;self.request("get_runtime",json!({}));},
            "/text"=>self.install_builtin("text"),
            "/sdf"=>self.install_builtin("sdf"),
            "/resume"=>self.request_host(HostCommand::Resume),
            "/capture"=>self.request_host(HostCommand::Capture(".local/canvas.png".into())),
            "/help"=>self.response.set("/new  /reset  /inspect  /text  /sdf  /resume  /capture  /load PATH\nEnter: submit/steer; Shift+Enter: newline. Hold Ctrl+Space: push-to-talk; Record: toggle dictation. Speech stays in the draft until submitted. F1: inspector. Ctrl+A/C/X/V: select/copy/cut/paste.".into()),
            _ if text.starts_with("/load ")=>self.request("install_renderer",json!({"path":text[6..].trim()})),
            _=>{if !self.busy{self.response.set(String::new());}self.error.clear();self.submitted=true;let _=self.agent.tx.send(CommandIn::Submit(text));},
        }
    }
    fn speech_event(&mut self, event: speech::Event) {
        match event {
            speech::Event::Listening(id) if id == self.speech_session => {
                if self.speech_status == "starting" {
                    self.speech_status = "listening".into();
                }
            }
            speech::Event::Text {
                session,
                text,
                final_segment,
            } if session == self.speech_session => {
                if final_segment {
                    self.prompt.dictate(&text);
                    self.speech_partial.clear();
                } else {
                    self.speech_partial = text;
                }
            }
            speech::Event::Finishing(id) if id == self.speech_session => {
                self.speech_status = "finishing".into();
                self.push_to_talk = false;
            }
            speech::Event::Done(id) if id == self.speech_session => {
                self.speech_status.clear();
                self.speech_partial.clear();
                self.push_to_talk = false;
            }
            speech::Event::Error(id, error) if id == self.speech_session => {
                self.speech.stop();
                self.speech_session += 1; // Ignore queued results from the failed recording.
                self.speech_status.clear();
                self.speech_partial.clear();
                self.push_to_talk = false;
                self.error = error;
            }
            _ => {}
        }
    }
    fn poll(&mut self) {
        while let Ok(event) = self.speech.events.try_recv() {
            self.speech_event(event);
        }
        while let Ok(n) = self.notices.try_recv() {
            match n {
                Notice::Target(target) => {
                    self.target = Some(target);
                }
                Notice::Log(s) => self.log(s),
                Notice::Error(s) => {
                    self.log(format!("[error] {s}"));
                    self.error = s;
                    let _ = self.agent.tx.send(CommandIn::ConsoleError);
                }
                Notice::Action(v) => {
                    self.log(format!("emit: {v}"));
                    let _ = self.agent.tx.send(CommandIn::Semantic(v));
                }
            }
        }
        while let Ok(e) = self.agent_events.try_recv() {
            match e {
                agent::Event::Status { connected, busy } => {
                    self.connected = connected;
                    self.busy = busy;
                }
                agent::Event::Text(s) => {
                    self.response.text.push_str(&s);
                    if self.response.text.len() > 32000 {
                        let start = self.response.text.len() - 24000;
                        let start = (start..)
                            .find(|&i| self.response.text.is_char_boundary(i))
                            .unwrap();
                        self.response.set(self.response.text[start..].into());
                    }
                }
                agent::Event::Error(s) => self.error = s,
                agent::Event::Log(s) => self.log(s),
                agent::Event::Fresh => {
                    self.response.set(String::new());
                    self.error.clear();
                }
            }
        }
        let mut answers = Vec::new();
        self.pending.retain(|rx| match rx.try_recv() {
            Ok(v) => {
                answers.push(v);
                false
            }
            Err(TryRecvError::Disconnected) => false,
            Err(_) => true,
        });
        for v in answers {
            if v["ok"] == false {
                self.error = v["error"].as_str().unwrap_or("Runtime error").into();
            } else if let Some(source) = v["result"]["source"].as_str() {
                self.source.set(source.into());
                if let Some(path) = v["result"]["sourcePath"].as_str() {
                    self.source_path.set(path.into());
                }
            } else if v["result"]["installed"] == true {
                if let Some(path) = v["result"]["path"].as_str() {
                    self.source_path.set(path.into());
                }
                if self.inspector {
                    self.request("get_runtime", json!({}));
                }
            } else if let Some(path) = v["result"]["path"].as_str() {
                self.response.set(format!("Saved {path}"));
            }
        }
    }
    fn editor(&mut self) -> Option<&mut Editor> {
        match self.focus {
            Focus::Canvas => None,
            Focus::Prompt => Some(&mut self.prompt),
            Focus::Reply => Some(&mut self.response),
            Focus::Source => Some(&mut self.source),
            Focus::Path => Some(&mut self.source_path),
        }
    }
    fn writable(&self) -> bool {
        self.focus != Focus::Canvas && self.focus != Focus::Reply
    }
    fn action(&mut self, v: Value) {
        match v["action"].as_str().unwrap_or("") {
            "focus" => {
                self.focus = match v["field"].as_str().unwrap_or("") {
                    "source" => Focus::Source,
                    "path" => Focus::Path,
                    "reply" => Focus::Reply,
                    _ => Focus::Prompt,
                };
                if let Some(e) = self.editor() {
                    e.position(
                        v["cursor"].as_u64().unwrap_or(0) as usize,
                        v["extend"].as_bool().unwrap_or(false),
                    );
                }
            }
            "submit" => {
                self.submit();
                self.focus = Focus::Prompt;
            }
            "toggle-voice" => {
                if self.speech_status.is_empty() {
                    self.start_voice();
                } else {
                    self.stop_voice();
                }
            }
            "toggle-fast" => {
                self.fast_mode = !self.fast_mode;
                let _ = self.agent.tx.send(CommandIn::SetFastMode(self.fast_mode));
            }
            "stop" => {
                let _ = self.agent.tx.send(CommandIn::Stop);
            }
            "reload" => self.save_and_reload(),
            "close-inspector" => {
                self.inspector = false;
                self.focus = Focus::Prompt;
            }
            "clear-error" => self.error.clear(),
            _ => {}
        }
        self.host_dirty = true;
    }
    pub fn input(&mut self, event: Value, host: bool) {
        if host {
            if let Err(e) = self.host.event(event) {
                self.error = format!("Host input: {e}");
            }
            self.host_dirty = true;
        } else {
            self.runtime.input(event);
        }
    }
    fn key_name(key: &Key) -> String {
        match key {
            Key::Character(s) => s.to_string(),
            Key::Named(NamedKey::Space) => " ".into(),
            Key::Named(n) => format!("{n:?}"),
            Key::Dead(_) => "Dead".into(),
            Key::Unidentified(_) => "Unidentified".into(),
        }
    }
    fn voice_key(&mut self, key: &Key, pressed: bool, repeat: bool, control: bool) -> bool {
        // Consume the whole Space press even if Control is released first.
        if self.voice_space_held && *key == Key::Named(NamedKey::Space) {
            if !pressed {
                self.voice_space_held = false;
                if self.push_to_talk {
                    self.stop_voice();
                }
            }
            return true;
        }
        // Release is handled before focus routing, including when modifiers change first.
        if self.push_to_talk
            && !pressed
            && matches!(*key, Key::Named(NamedKey::Space | NamedKey::Control))
        {
            self.stop_voice();
            return true;
        }
        if self.focus == Focus::Prompt && *key == Key::Named(NamedKey::Space) && control {
            if pressed {
                self.voice_space_held = true;
            }
            if pressed && !repeat && self.speech_status.is_empty() {
                self.start_voice();
                self.push_to_talk = true;
            }
            return true;
        }
        false
    }
    pub fn key(&mut self, event: KeyEvent) {
        let pressed = event.state == ElementState::Pressed;
        let mods = self.modifiers.state();
        if self.voice_key(
            &event.logical_key,
            pressed,
            event.repeat,
            mods.control_key(),
        ) {
            return;
        }
        if pressed && event.logical_key == Key::Named(NamedKey::F1) {
            self.inspector = !self.inspector;
            if self.inspector {
                self.request("get_runtime", json!({}));
            }
            self.focus = Focus::Prompt;
            return;
        }
        if self.focus == Focus::Canvas {
            self.runtime.input(json!({"type":if pressed{"keydown"}else{"keyup"},"key":Self::key_name(&event.logical_key),"code":format!("{:?}",event.physical_key),"repeat":event.repeat,"shiftKey":mods.shift_key(),"ctrlKey":mods.control_key(),"altKey":mods.alt_key(),"metaKey":mods.super_key()}));
            if pressed {
                if let Some(text) = event.text {
                    self.runtime
                        .input(json!({"type":"textinput","text":text.as_str()}));
                }
            }
            return;
        }
        if !pressed {
            return;
        }
        let command = mods.control_key() || mods.super_key();
        if command {
            if let Key::Character(ch) = &event.logical_key {
                match ch.to_lowercase().as_str() {
                    "a" => {
                        if let Some(e) = self.editor() {
                            e.position(0, false);
                            e.position(e.text.len(), true);
                        }
                    }
                    "c" | "x" => {
                        let cut = ch.eq_ignore_ascii_case("x") && self.writable();
                        let selected = self
                            .editor()
                            .map(|e| e.selected().to_owned())
                            .unwrap_or_default();
                        if !selected.is_empty() {
                            if self.clipboard.is_none() {
                                self.clipboard = arboard::Clipboard::new().ok();
                            }
                            if let Some(c) = &mut self.clipboard {
                                let _ = c.set_text(selected);
                            }
                            if cut {
                                self.editor().unwrap().insert("");
                            }
                        }
                    }
                    "v" => {
                        if self.writable() {
                            if self.clipboard.is_none() {
                                self.clipboard = arboard::Clipboard::new().ok();
                            }
                            if let Some(text) =
                                self.clipboard.as_mut().and_then(|c| c.get_text().ok())
                            {
                                self.editor().unwrap().insert(&text);
                            }
                        }
                    }
                    "s" => {
                        if self.inspector {
                            self.save_and_reload();
                        }
                    }
                    _ => {}
                }
                self.host_dirty = true;
                return;
            }
        }
        let shift = mods.shift_key();
        let writable = self.writable();
        match event.logical_key {
            Key::Named(NamedKey::Enter) => {
                if self.focus == Focus::Prompt && !shift {
                    self.submit();
                } else if self.focus == Focus::Path {
                    self.save_and_reload();
                } else if writable {
                    self.editor().unwrap().insert("\n");
                }
            }
            Key::Named(NamedKey::Escape) => {
                self.stop_voice();
                self.inspector = false;
                self.focus = Focus::Prompt;
            }
            Key::Named(NamedKey::Backspace) if writable => self.editor().unwrap().backspace(),
            Key::Named(NamedKey::Delete) if writable => self.editor().unwrap().delete(),
            Key::Named(NamedKey::ArrowLeft) => self.editor().unwrap().horizontal(false, shift),
            Key::Named(NamedKey::ArrowRight) => self.editor().unwrap().horizontal(true, shift),
            Key::Named(NamedKey::ArrowUp) => self.editor().unwrap().vertical(false, shift),
            Key::Named(NamedKey::ArrowDown) => self.editor().unwrap().vertical(true, shift),
            Key::Named(NamedKey::Home) => self.editor().unwrap().line_edge(false, shift),
            Key::Named(NamedKey::End) => self.editor().unwrap().line_edge(true, shift),
            Key::Named(NamedKey::Tab) if writable => self.editor().unwrap().insert("    "),
            _ => {
                if writable && !self.ime_active && !mods.alt_key() {
                    if let Some(text) = event.text {
                        if !text.chars().any(char::is_control) {
                            self.editor().unwrap().insert(&text);
                        }
                    }
                }
            }
        }
        self.host_dirty = true;
    }
    pub fn ime(&mut self, event: Ime) {
        match event {
            Ime::Preedit(s, _) => self.ime_active = !s.is_empty(),
            Ime::Commit(s) => {
                self.ime_active = false;
                if self.focus == Focus::Canvas {
                    self.runtime.input(json!({"type":"textinput","text":s}));
                } else if self.writable() {
                    self.editor().unwrap().insert(&s);
                    self.host_dirty = true;
                }
            }
            Ime::Disabled => self.ime_active = false,
            _ => {}
        }
    }
    pub fn render_canvas(&mut self) -> Result<()> {
        self.runtime.frame()?;
        // Resize and renderer replacement can publish a new target. Consume it
        // only after this frame has been submitted, before composing the surface.
        self.poll();
        Ok(())
    }
    pub fn update(
        &mut self,
        width: u32,
        height: u32,
        scale: f64,
        time: f64,
    ) -> Result<Arc<Target>> {
        self.poll();
        while let Ok(n) = self.host_notices.try_recv() {
            match n {
                Notice::Action(v) => self.action(v["payload"].clone()),
                Notice::Error(e) => self.error = e,
                Notice::Log(s) => self.log(s),
                _ => {}
            }
        }
        let scale = scale as f32;
        let input_lines = (self.prompt.text.lines().count().max(1) as f32).min(5.);
        let reply = if self.response.text.is_empty() {
            0.
        } else {
            135f32.min(height as f32 / scale / 3.)
        };
        let host_height = (input_lines * 23.
            + 40.
            + if self.speech_status.is_empty() {
                0.
            } else {
                26.
            }
            + if self.error.is_empty() { 0. } else { 36. }
            + if reply > 0. { reply + 8. } else { 0. })
            * scale;
        let canvas_height = height.saturating_sub(host_height.ceil() as u32).max(1);
        if self.size != [width, height] {
            self.host.resize(width, height)?;
            self.size = [width, height];
            self.host_dirty = true;
        }
        if self.canvas_height != canvas_height {
            self.canvas_height = canvas_height;
            self.runtime
                .input(json!({"type":"resize","width":width,"height":canvas_height}));
        }
        // Also notify the runtime when only the width changes.
        if self.target.as_ref().is_some_and(|t| t.width != width) {
            self.runtime
                .input(json!({"type":"resize","width":width,"height":canvas_height}));
        }
        fn editor(e: &Editor) -> Value {
            let r = e.selection();
            json!({"text":e.text,"cursor":e.text[..e.cursor].encode_utf16().count(),"selection":[e.text[..r.start].encode_utf16().count(),e.text[..r.end].encode_utf16().count()]})
        }
        let state = json!({"scale":scale,"canvasHeight":canvas_height,"replyHeight":reply*scale,"prompt":editor(&self.prompt),"response":editor(&self.response),"source":editor(&self.source),"path":editor(&self.source_path),"focus":self.focus.name(),"inspector":self.inspector,"busy":self.busy,"fastMode":self.fast_mode,"speechStatus":self.speech_status,"speechPartial":self.speech_partial,"connected":self.connected,"error":self.error,"logs":self.logs,"caret":((time*2.) as u64).is_multiple_of(2)});
        let key = state.to_string();
        let host_changed = key != self.state_key || self.host_dirty;
        if host_changed {
            self.host.eval(&format!("host.update({key})"), 1000)?;
            self.state_key = key;
            self.host_dirty = false;
        }
        // Keep the activity spinner moving even when no new response text arrives.
        if host_changed || self.busy {
            self.host.frame(time)?;
        }
        Ok(self.host.target())
    }
}
impl Drop for App {
    fn drop(&mut self) {
        let _ = self.agent.tx.send(CommandIn::Shutdown);
        let _ = self
            .runtime
            .host(HostCommand::Shutdown)
            .recv_timeout(std::time::Duration::from_secs(3));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_host_renders_composer_reply_and_inspector_without_egui() {
        let gpu = Gpu::headless(960, 640).unwrap();
        let mut app = App::new(gpu.device, gpu.queue, 960, 640).unwrap();
        let host = app.update(960, 640, 1., 0.).unwrap();
        assert_eq!(host.width, 960);
        // Exercise the actual host hit regions in idle and busy layouts at HiDPI.
        for (busy, enabled) in [(false, true), (true, false)] {
            app.busy = busy;
            app.update(960, 640, 1.25, 0.).unwrap();
            let actions = if busy { 364. } else { 262. };
            app.input(
                json!({"type":"pointerdown","button":0,
                "x":960. - (actions - 12.) * 1.25,
                "y":app.canvas_height as f64 + 25. * 1.25}),
                true,
            );
            app.update(960, 640, 1.25, 0.).unwrap();
            assert_eq!(app.fast_mode, enabled);
            assert!(app.state_key.contains(&format!("\"fastMode\":{enabled}")));
            if enabled {
                if let Some(path) = std::env::var_os("FIELD_CONTROLS_PREVIEW") {
                    std::fs::write(path, app.host.snapshot().unwrap()).unwrap();
                }
            }
        }
        // Same caret phase and state: only the busy spinner should animate.
        app.busy = true;
        app.update(960, 640, 1.25, 0.1).unwrap();
        let first = app.host.snapshot().unwrap();
        if let Some(path) = std::env::var_os("FIELD_BUSY_PREVIEW") {
            std::fs::write(path, &first).unwrap();
        }
        app.update(960, 640, 1.25, 0.2).unwrap();
        assert_ne!(first, app.host.snapshot().unwrap());
        app.busy = false;
        app.update(960, 640, 1.25, 0.1).unwrap();
        let first = app.host.snapshot().unwrap();
        app.update(960, 640, 1.25, 0.2).unwrap();
        assert_eq!(first, app.host.snapshot().unwrap());
        assert!(app.error.is_empty(), "{}", app.error);
        // Live hypotheses never duplicate or submit draft text; stale sessions are ignored.
        app.speech_session = 7;
        app.speech_status = "listening".into();
        app.prompt.set("Typed draft".into());
        app.speech_event(speech::Event::Text {
            session: 6,
            text: "stale".into(),
            final_segment: true,
        });
        app.speech_event(speech::Event::Text {
            session: 7,
            text: "Live phrase".into(),
            final_segment: false,
        });
        assert_eq!(app.prompt.text, "Typed draft");
        assert_eq!(app.speech_partial, "Live phrase");
        app.update(960, 640, 1.25, 0.).unwrap();
        if let Some(path) = std::env::var_os("FIELD_HOST_PREVIEW") {
            std::fs::write(path, app.host.snapshot().unwrap()).unwrap();
        }
        // Clicking the actual End control stops capture without submitting.
        app.input(
            json!({"type":"pointerdown","button":0,
            "x":960. - (262. - 100.) * 1.25,
            "y":app.canvas_height as f64 + 55. * 1.25}),
            true,
        );
        app.update(960, 640, 1.25, 0.).unwrap();
        assert_eq!(app.speech_status, "finishing");
        app.submit();
        assert_eq!(app.prompt.text, "Typed draft");
        app.speech_event(speech::Event::Text {
            session: 7,
            text: "Final phrase.".into(),
            final_segment: true,
        });
        app.speech_event(speech::Event::Done(7));
        assert_eq!(app.prompt.text, "Typed draft Final phrase.");
        assert!(app.speech_status.is_empty());
        assert!(app.speech_partial.is_empty());
        // Releasing Control still stops PTT after focus/modifier changes.
        app.speech_status = "listening".into();
        app.push_to_talk = true;
        app.voice_space_held = true;
        app.focus = Focus::Canvas;
        assert!(app.voice_key(&Key::Named(NamedKey::Control), false, false, false));
        assert_eq!(app.speech_status, "finishing");
        assert!(app.voice_key(&Key::Named(NamedKey::Space), true, true, false));
        assert!(app.voice_key(&Key::Named(NamedKey::Space), false, false, false));
        assert!(!app.voice_space_held);
        app.speech_event(speech::Event::Done(7));
        app.focus = Focus::Prompt;
        assert!(!app.voice_key(&Key::Named(NamedKey::Enter), true, false, false));
        app.prompt.set("/help".into());
        app.submit();
        assert!(app.response.text.contains("Shift+Enter"));
        assert!(app.prompt.text.is_empty());
        app.update(960, 640, 1., 0.6).unwrap();
        let image = image::load_from_memory(&app.host.snapshot().unwrap())
            .unwrap()
            .into_rgba8();
        assert!(
            image.pixels().filter(|p| p[0] > 150 && p[1] > 150).count() > 500,
            "Host controls should contain visible analytic glyphs"
        );
        assert_eq!(
            image.get_pixel(0, 639).0,
            [15, 21, 18, 255],
            "Host background retains its sRGB bytes"
        );
        app.inspector = true;
        app.source
            .set("const café = 'λ';\n// editor selection".into());
        app.focus = Focus::Source;
        app.source.position(6, false);
        app.source.horizontal(true, true);
        app.update(800, 600, 1.25, 1.).unwrap();
        assert_eq!(app.host.target().width, 800);
        assert_eq!(
            app.host.eval("api.text.method", 1000).unwrap(),
            "banded-event-flux"
        );
        let console = app.host.eval("api.readConsole({})", 1000).unwrap();
        assert!(
            console["entries"]
                .as_array()
                .unwrap()
                .iter()
                .all(|entry| entry["level"] != "error"),
            "{console}"
        );
    }
}
