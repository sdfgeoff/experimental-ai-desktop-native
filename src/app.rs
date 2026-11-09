use crate::agent::{self, CommandIn};
use crossbeam_channel::{Receiver, TryRecvError};
use eframe::egui::{self, Color32, Key, RichText, TextEdit};
use field_native::runtime::{self, HostCommand, Notice};
use serde_json::{json, Value};
use std::{collections::VecDeque, time::Duration};

const BACKGROUND: Color32 = Color32::from_rgb(15, 21, 18);

pub struct App {
    runtime: runtime::Client,
    agent: agent::Client,
    notices: Receiver<Notice>,
    agent_events: Receiver<agent::Event>,
    render: eframe::egui_wgpu::RenderState,
    texture: Option<egui::TextureId>,
    prompt: String,
    response: String,
    error: String,
    connected: bool,
    busy: bool,
    submitted: bool,
    inspector: bool,
    source: String,
    source_path: String,
    logs: VecDeque<String>,
    pending: Vec<Receiver<Value>>,
    size: [u32; 2],
    buttons: u32,
    last_pointer: Option<egui::Pos2>,
}
impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let render = cc
            .wgpu_render_state
            .as_ref()
            .expect("wgpu renderer required")
            .clone();
        let (tx, notices) = crossbeam_channel::unbounded();
        let runtime = runtime::spawn(render.device.clone(), render.queue.clone(), tx);
        let (tx, agent_events) = crossbeam_channel::unbounded();
        let agent = agent::spawn(runtime.clone(), tx);
        cc.egui_ctx.set_visuals(egui::Visuals::dark());
        let mut style = (*cc.egui_ctx.style()).clone();
        style.visuals.panel_fill = BACKGROUND;
        style.visuals.window_fill = Color32::from_rgb(20, 27, 23);
        style.spacing.item_spacing = egui::vec2(10., 8.);
        cc.egui_ctx.set_style(style);
        Self {
            runtime,
            agent,
            notices,
            agent_events,
            render,
            texture: None,
            prompt: String::new(),
            response: String::new(),
            error: String::new(),
            connected: false,
            busy: false,
            submitted: false,
            inspector: false,
            source: String::new(),
            source_path: ".local/inspector.js".into(),
            logs: VecDeque::new(),
            pending: Vec::new(),
            size: [0, 0],
            buttons: 0,
            last_pointer: None,
        }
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
        match runtime::write_file(&self.source_path, self.source.as_bytes()) {
            Ok(()) => self.request("install_renderer", json!({"path":self.source_path})),
            Err(error) => self.error = error.to_string(),
        }
    }
    fn log(&mut self, s: String) {
        self.logs.push_back(s);
        while self.logs.len() > 100 {
            self.logs.pop_front();
        }
    }
    fn submit(&mut self) {
        let text = self.prompt.trim().to_string();
        if text.is_empty() {
            return;
        }
        self.prompt.clear();
        match text.as_str(){
            "/new"=>{let _=self.agent.tx.send(CommandIn::New);self.response.clear();self.error.clear();},
            "/reset"=>{let _=self.agent.tx.send(CommandIn::New);self.install_builtin("dots");self.response.clear();self.error.clear();},
            "/inspect"=>{self.inspector = !self.inspector;self.request("get_runtime",json!({}));},
            "/sdf"=>self.install_builtin("sdf"),
            "/resume"=>self.request_host(HostCommand::Resume),
            "/capture"=>self.request_host(HostCommand::Capture(".local/canvas.png".into())),
            "/help"=>self.response="/new  /reset  /inspect  /sdf  /resume  /capture  /load PATH\nEnter to submit or steer; Shift+Enter for a newline.".into(),
            _ if text.starts_with("/load ")=>self.request("install_renderer",json!({"path":text[6..].trim()})),
            _=>{if !self.busy{self.response.clear();}self.error.clear();self.submitted=true;let _=self.agent.tx.send(CommandIn::Submit(text));},
        }
    }
    fn poll(&mut self) {
        while let Ok(n) = self.notices.try_recv() {
            match n {
                Notice::Target(target) => {
                    let mut renderer = self.render.renderer.write();
                    if let Some(id) = self.texture.take() {
                        renderer.free_texture(&id);
                    }
                    self.texture = Some(renderer.register_native_texture(
                        &self.render.device,
                        &target.display_view,
                        wgpu::FilterMode::Linear,
                    ));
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
                    self.response.push_str(&s);
                    if self.response.len() > 32000 {
                        let start = self.response.len() - 24000;
                        let start = (start..)
                            .find(|&i| self.response.is_char_boundary(i))
                            .unwrap();
                        self.response = self.response[start..].into();
                    }
                }
                agent::Event::Error(s) => self.error = s,
                agent::Event::Log(s) => self.log(s),
                agent::Event::Fresh => {
                    self.response.clear();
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
                self.source = source.into();
                if let Some(path) = v["result"]["sourcePath"].as_str() {
                    self.source_path = path.into();
                }
            } else if v["result"]["installed"] == true {
                if let Some(path) = v["result"]["path"].as_str() {
                    self.source_path = path.into();
                }
                if self.inspector {
                    self.request("get_runtime", json!({}));
                }
            } else if let Some(path) = v["result"]["path"].as_str() {
                self.response = format!("Saved {path}");
            }
        }
    }
    fn canvas_input(&mut self, ctx: &egui::Context, rect: egui::Rect, response: &egui::Response) {
        let scale = ctx.pixels_per_point();
        let events = ctx.input(|i| i.events.clone());
        for event in events {
            match event {
                egui::Event::PointerMoved(pos) => {
                    if response.contains_pointer() || self.buttons != 0 {
                        self.last_pointer = Some(pos);
                        self.runtime.input(json!({"type":"pointermove","x":(pos.x-rect.left())*scale,"y":(pos.y-rect.top())*scale,"buttons":self.buttons}));
                    }
                }
                egui::Event::PointerButton {
                    pos,
                    button,
                    pressed,
                    modifiers,
                } => {
                    if response.contains_pointer() || self.buttons != 0 {
                        let button = match button {
                            egui::PointerButton::Primary => 0,
                            egui::PointerButton::Secondary => 2,
                            egui::PointerButton::Middle => 1,
                            _ => 3,
                        };
                        let bit = match button {
                            0 => 1,
                            1 => 4,
                            2 => 2,
                            _ => 8,
                        };
                        if pressed {
                            self.buttons |= bit;
                        } else {
                            self.buttons &= !bit;
                        }
                        if pressed && rect.contains(pos) {
                            response.request_focus();
                        }
                        self.runtime.input(json!({"type":if pressed{"pointerdown"}else{"pointerup"},"x":(pos.x-rect.left())*scale,"y":(pos.y-rect.top())*scale,"button":button,"buttons":self.buttons,"shiftKey":modifiers.shift,"ctrlKey":modifiers.ctrl,"altKey":modifiers.alt}));
                    }
                }
                egui::Event::MouseWheel { delta, .. } => {
                    if response.hovered() {
                        let pos = ctx.input(|i| i.pointer.hover_pos()).unwrap_or(rect.min);
                        self.runtime.input(json!({"type":"wheel","deltaX":delta.x*scale,"deltaY":-delta.y*scale,"x":(pos.x-rect.left())*scale,"y":(pos.y-rect.top())*scale}));
                    }
                }
                egui::Event::Key {
                    key,
                    physical_key,
                    pressed,
                    repeat,
                    modifiers,
                } => {
                    if response.has_focus() {
                        self.runtime.input(json!({"type":if pressed{"keydown"}else{"keyup"},"key":format!("{key:?}"),"code":format!("{:?}",physical_key.unwrap_or(key)),"repeat":repeat,"shiftKey":modifiers.shift,"ctrlKey":modifiers.ctrl,"altKey":modifiers.alt}));
                    }
                }
                egui::Event::Text(text) => {
                    if response.has_focus() {
                        self.runtime.input(json!({"type":"textinput","text":text}));
                    }
                }
                _ => {}
            }
        }
    }
}
impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.poll();
        ctx.request_repaint_after(Duration::from_millis(16));
        egui::TopBottomPanel::bottom("prompt")
            .frame(egui::Frame::new().fill(BACKGROUND).inner_margin(12.))
            .show(ctx, |ui| {
                if !self.error.is_empty() {
                    ui.horizontal(|ui| {
                        ui.colored_label(Color32::LIGHT_RED, &self.error);
                        if ui.small_button("×").clicked() {
                            self.error.clear();
                        }
                    });
                }
                if !self.connected && self.submitted && !self.busy {
                    ui.label(
                        RichText::new("Codex disconnected — submit to reconnect")
                            .color(Color32::YELLOW),
                    );
                }
                if !self.response.is_empty() {
                    egui::ScrollArea::vertical()
                        .id_salt("reply")
                        .max_height(135.)
                        .stick_to_bottom(true)
                        .show(ui, |ui| {
                            ui.add(egui::Label::new(&self.response).wrap().selectable(true));
                        });
                }
                let action = composer(
                    ui,
                    &mut self.prompt,
                    self.busy,
                    !self.submitted && ctx.input(|i| i.time) < 1.,
                );
                if action.stop {
                    let _ = self.agent.tx.send(CommandIn::Stop);
                }
                if action.submit {
                    self.submit();
                    ctx.memory_mut(|m| m.request_focus(egui::Id::new("prompt-edit")));
                }
            });
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(BACKGROUND))
            .show(ctx, |ui| {
                let rect = ui.available_rect_before_wrap();
                let scale = ctx.pixels_per_point();
                let size = [
                    (rect.width() * scale).max(1.) as u32,
                    (rect.height() * scale).max(1.) as u32,
                ];
                if size != self.size {
                    self.size = size;
                    self.runtime
                        .input(json!({"type":"resize","width":size[0],"height":size[1]}));
                }
                let response = ui.allocate_rect(rect, egui::Sense::click_and_drag());
                if let Some(texture) = self.texture {
                    ui.painter().image(
                        texture,
                        rect,
                        egui::Rect::from_min_max(egui::pos2(0., 0.), egui::pos2(1., 1.)),
                        Color32::WHITE,
                    );
                }
                self.canvas_input(ctx, rect, &response);
            });
        if self.inspector {
            let mut open = true;
            egui::Window::new("Renderer inspector")
                .open(&mut open)
                .default_size([760., 560.])
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        if ui.button("Refresh").clicked() {
                            self.request("get_runtime", json!({}));
                        }
                        if ui.button("Save and reload").clicked() {
                            self.save_and_reload();
                        }
                        if ui.button("Resume").clicked() {
                            self.request_host(HostCommand::Resume);
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("File:");
                        ui.text_edit_singleline(&mut self.source_path);
                    });
                    egui::ScrollArea::vertical()
                        .max_height(360.)
                        .show(ui, |ui| {
                            ui.add(
                                TextEdit::multiline(&mut self.source)
                                    .code_editor()
                                    .desired_width(f32::INFINITY)
                                    .desired_rows(18),
                            );
                        });
                    ui.separator();
                    egui::ScrollArea::vertical()
                        .max_height(130.)
                        .stick_to_bottom(true)
                        .show(ui, |ui| {
                            for line in &self.logs {
                                ui.monospace(line);
                            }
                        });
                });
            self.inspector = open;
        }
    }
}
impl Drop for App {
    fn drop(&mut self) {
        let _ = self.agent.tx.send(CommandIn::Shutdown);
        let _ = self.runtime.host(HostCommand::Shutdown);
    }
}

#[derive(Default)]
struct ComposerAction {
    submit: bool,
    stop: bool,
}
fn composer(ui: &mut egui::Ui, prompt: &mut String, busy: bool, focus: bool) -> ComposerAction {
    let id = egui::Id::new("prompt-edit");
    let mut action = ComposerAction::default();
    let focused = ui.memory(|m| m.has_focus(id));
    let enter=focused&&ui.input_mut(|i|{
        let mut found=false;
        i.events.retain(|e|{
            if matches!(e,egui::Event::Key{key:Key::Enter,pressed:true,modifiers,..} if *modifiers==egui::Modifiers::NONE){found=true;false}else{true}
        });found
    });
    ui.horizontal(|ui| {
        if busy {
            ui.spinner();
        }
        let button_width = if busy { 130. } else { 80. };
        let edit = ui.add_sized(
            [ui.available_width() - button_width, 44.],
            TextEdit::multiline(prompt)
                .id(id)
                .hint_text("What do you want to do?  /help")
                .desired_rows(1)
                .lock_focus(true)
                .return_key(egui::KeyboardShortcut::new(
                    egui::Modifiers::SHIFT,
                    Key::Enter,
                )),
        );
        if focus {
            edit.request_focus();
        }
        if busy && ui.button("Stop").clicked() {
            action.stop = true;
        }
        action.submit = ui.button(if busy { "Steer" } else { "Submit" }).clicked() || enter;
    });
    action
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn enter_submits_shift_enter_inserts_newline_and_canvas_enter_stays_local() {
        let ctx = egui::Context::default();
        let mut text = String::new();
        fn frame(
            ctx: &egui::Context,
            text: &mut String,
            events: Vec<egui::Event>,
            focus: bool,
        ) -> bool {
            let mut submit = false;
            let input = egui::RawInput {
                events,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1000., 200.),
                )),
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    submit = composer(ui, text, true, focus).submit;
                });
            });
            submit
        }
        fn key(modifiers: egui::Modifiers) -> egui::Event {
            egui::Event::Key {
                key: Key::Enter,
                physical_key: Some(Key::Enter),
                pressed: true,
                repeat: false,
                modifiers,
            }
        }
        frame(&ctx, &mut text, vec![], true);
        frame(
            &ctx,
            &mut text,
            vec![egui::Event::Text("hello".into())],
            false,
        );
        assert!(!frame(
            &ctx,
            &mut text,
            vec![key(egui::Modifiers::SHIFT)],
            false
        ));
        frame(
            &ctx,
            &mut text,
            vec![egui::Event::Text("world".into())],
            false,
        );
        assert_eq!(text, "hello\nworld");
        assert!(frame(
            &ctx,
            &mut text,
            vec![key(egui::Modifiers::NONE)],
            false
        ));
        assert_eq!(text, "hello\nworld");
        ctx.memory_mut(|m| m.surrender_focus(egui::Id::new("prompt-edit")));
        assert!(!frame(
            &ctx,
            &mut text,
            vec![key(egui::Modifiers::NONE)],
            false
        ));
    }
    #[test]
    fn native_canvas_and_host_background_match_after_egui_presentation() {
        use field_native::gpu::{Gpu, Target, FORMAT};
        let mut gpu = Gpu::headless(128, 64).unwrap();
        let rgba = BACKGROUND.to_array();
        gpu.call("submit",json!({"commands":[{"op":"render","attachment":{"view":0,"clearValue":[rgba[0] as f64/255.,rgba[1] as f64/255.,rgba[2] as f64/255.,1]},"commands":[]}]})).unwrap();
        let canvas = gpu.target.clone();
        gpu.target = Target::new(&gpu.device, 128, 64);
        let mut renderer = eframe::egui_wgpu::Renderer::new(&gpu.device, FORMAT, None, 1, false);
        let texture = renderer.register_native_texture(
            &gpu.device,
            &canvas.display_view,
            wgpu::FilterMode::Linear,
        );
        let ctx = egui::Context::default();
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(128., 64.),
                )),
                ..Default::default()
            },
            |ctx| {
                let painter = ctx.layer_painter(egui::LayerId::background());
                painter.rect_filled(
                    egui::Rect::from_min_max(egui::pos2(0., 0.), egui::pos2(64., 64.)),
                    0.,
                    BACKGROUND,
                );
                painter.image(
                    texture,
                    egui::Rect::from_min_max(egui::pos2(64., 0.), egui::pos2(128., 64.)),
                    egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                    Color32::WHITE,
                );
            },
        );
        for (id, delta) in &output.textures_delta.set {
            renderer.update_texture(&gpu.device, &gpu.queue, *id, delta);
        }
        let jobs = ctx.tessellate(output.shapes, output.pixels_per_point);
        let screen = eframe::egui_wgpu::ScreenDescriptor {
            size_in_pixels: [128, 64],
            pixels_per_point: 1.,
        };
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        let callbacks =
            renderer.update_buffers(&gpu.device, &gpu.queue, &mut encoder, &jobs, &screen);
        {
            let mut pass = encoder
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &gpu.target.view,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                })
                .forget_lifetime();
            renderer.render(&mut pass, &jobs, &screen);
        }
        gpu.queue
            .submit(callbacks.into_iter().chain([encoder.finish()]));
        let image = image::load_from_memory(&gpu.snapshot().unwrap())
            .unwrap()
            .into_rgba8();
        assert_eq!(
            image.get_pixel(32, 32).0,
            rgba,
            "Host color should be unchanged"
        );
        assert_eq!(
            image.get_pixel(96, 32).0,
            rgba,
            "Canvas must match the host after presentation"
        );
    }
}
