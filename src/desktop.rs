//! Winit window and a two-texture wgpu compositor; no external UI renderer.
use crate::app::{App, Focus};
use anyhow::{Context, Result};
use serde_json::json;
use std::{sync::Arc, time::Instant};
use winit::{
    application::ApplicationHandler,
    dpi::{LogicalSize, PhysicalPosition, PhysicalSize},
    event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    window::{Window, WindowId},
};

pub fn run() -> Result<()> {
    let events = EventLoop::new()?;
    let mut desktop = Desktop {
        native: None,
        error: None,
    };
    events.run_app(&mut desktop)?;
    if let Some(error) = desktop.error {
        anyhow::bail!(error);
    }
    Ok(())
}
struct Desktop {
    native: Option<Native>,
    error: Option<String>,
}
struct Native {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    format: wgpu::TextureFormat,
    pipeline: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
    vertices: wgpu::Buffer,
    app: App,
    started: Instant,
    capture_host: bool,
    occluded: bool,
}
impl Native {
    fn new(event_loop: &ActiveEventLoop) -> Result<Self> {
        let window = Arc::new(
            event_loop.create_window(
                Window::default_attributes()
                    .with_title("Field")
                    .with_inner_size(LogicalSize::new(1100., 760.)),
            )?,
        );
        window.set_ime_allowed(true);
        let size = window.inner_size();
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor::default());
        let surface = instance.create_surface(window.clone())?;
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            compatible_surface: Some(&surface),
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
        }))
        .context("No compatible GPU adapter")?;
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default(), None))?;
        let caps = surface.get_capabilities(&adapter);
        let surface_format = caps
            .formats
            .iter()
            .copied()
            .find(|f| !f.is_srgb())
            .unwrap_or(caps.formats[0]);
        let format = surface_format.remove_srgb_suffix();
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format: surface_format,
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode: wgpu::PresentMode::Fifo,
            desired_maximum_frame_latency: 2,
            alpha_mode: caps.alpha_modes[0],
            view_formats: vec![format],
        };
        surface.configure(&device, &config);
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Field native compositor"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../assets/compositor.wgsl").into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Field native compositor"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: 16,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &[
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x2,
                            offset: 0,
                            shader_location: 0,
                        },
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x2,
                            offset: 8,
                            shader_location: 1,
                        },
                    ],
                }],
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview: None,
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });
        let vertices = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Field compositor quads"),
            size: 192,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let app = App::new(
            device.clone(),
            queue.clone(),
            size.width.max(1),
            size.height.max(1),
        )?;
        Ok(Self {
            window,
            surface,
            device,
            queue,
            config,
            format,
            pipeline,
            sampler,
            vertices,
            app,
            started: Instant::now(),
            capture_host: false,
            occluded: false,
        })
    }
    fn resize(&mut self, size: PhysicalSize<u32>) {
        if size.width > 0 && size.height > 0 {
            self.config.width = size.width;
            self.config.height = size.height;
            self.surface.configure(&self.device, &self.config);
        }
    }
    fn group(&self, view: &wgpu::TextureView) -> wgpu::BindGroup {
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Field presented texture"),
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        })
    }
    fn drawable(&self) -> bool {
        let size = self.window.inner_size();
        !self.occluded && size.width > 0 && size.height > 0
    }
    fn draw(&mut self) -> Result<()> {
        if !self.drawable() {
            return Ok(());
        }
        // Acquisition supplies the surface's clock/backpressure. Do not render
        // on a separate fixed-rate timer or queue work for unavailable images.
        let frame = match self.surface.get_current_texture() {
            Ok(f) => f,
            Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                self.surface.configure(&self.device, &self.config);
                return Ok(());
            }
            Err(wgpu::SurfaceError::Timeout) => return Ok(()),
            Err(e) => return Err(e.into()),
        };
        let host = self.app.update(
            self.config.width,
            self.config.height,
            self.window.scale_factor(),
            self.started.elapsed().as_secs_f64(),
        )?;
        self.app.render_canvas()?;
        let view = frame.texture.create_view(&wgpu::TextureViewDescriptor {
            format: Some(self.format),
            ..Default::default()
        });
        let host_group = self.group(&host.view);
        let canvas_group = self.app.target.as_ref().map(|t| self.group(&t.view));
        let mut vertices = Vec::<f32>::new();
        for height in [self.config.height, self.app.canvas_height] {
            for (x, y) in [(0., 0.), (1., 0.), (0., 1.), (0., 1.), (1., 0.), (1., 1.)] {
                vertices.extend([
                    x * 2. - 1.,
                    1. - y * height as f32 / self.config.height as f32 * 2.,
                    x,
                    y,
                ]);
            }
        }
        let bytes: Vec<u8> = vertices.into_iter().flat_map(f32::to_ne_bytes).collect();
        self.queue.write_buffer(&self.vertices, 0, &bytes);
        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Field presentation"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_vertex_buffer(0, self.vertices.slice(..));
            pass.set_bind_group(0, &host_group, &[]);
            pass.draw(0..6, 0..1);
            if !self.app.inspector {
                if let Some(group) = &canvas_group {
                    pass.set_bind_group(0, group, &[]);
                    pass.draw(6..12, 0..1);
                }
            }
        }
        self.queue.submit([encoder.finish()]);
        self.window.pre_present_notify();
        frame.present();
        let y = self.app.canvas_height.saturating_add(25);
        self.window
            .set_ime_cursor_area(PhysicalPosition::new(16, y), PhysicalSize::new(1, 24));
        Ok(())
    }
    fn pointer(&mut self, kind: &str, button: Option<u32>, pressed: bool) {
        let m = self.app.modifiers.state();
        let host = if self.app.buttons != 0 {
            self.capture_host
        } else {
            self.app.inspector || self.app.pointer[1] >= self.app.canvas_height as f64
        };
        if let Some(b) = button {
            let bit = match b {
                0 => 1,
                1 => 4,
                2 => 2,
                _ => 8,
            };
            if pressed {
                if self.app.buttons == 0 {
                    self.capture_host = host;
                }
                self.app.buttons |= bit;
                if !host {
                    self.app.focus = Focus::Canvas;
                }
            } else {
                self.app.buttons &= !bit;
            }
        }
        self.app.input(json!({"type":kind,"x":self.app.pointer[0],"y":self.app.pointer[1],"buttons":self.app.buttons,"button":button.unwrap_or(0),"shiftKey":m.shift_key(),"ctrlKey":m.control_key(),"altKey":m.alt_key()}),host);
    }
}
impl ApplicationHandler for Desktop {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.native.is_none() {
            match Native::new(event_loop) {
                Ok(native) => self.native = Some(native),
                Err(e) => {
                    self.error = Some(format!("{e:#}"));
                    event_loop.exit();
                }
            }
        }
    }
    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(n) = &mut self.native else {
            return;
        };
        if n.window.id() != id {
            return;
        }
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => n.resize(size),
            WindowEvent::Occluded(occluded) => n.occluded = occluded,
            WindowEvent::RedrawRequested => {
                if let Err(e) = n.draw() {
                    self.error = Some(format!("{e:#}"));
                    event_loop.exit();
                }
            }
            WindowEvent::ModifiersChanged(mods) => n.app.modifiers = mods,
            WindowEvent::KeyboardInput { event, .. } => n.app.key(event),
            WindowEvent::Ime(event) => n.app.ime(event),
            WindowEvent::CursorMoved { position, .. } => {
                n.app.pointer = [position.x, position.y];
                n.pointer("pointermove", None, false);
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let b = match button {
                    MouseButton::Left => 0,
                    MouseButton::Middle => 1,
                    MouseButton::Right => 2,
                    _ => 3,
                };
                let pressed = state == ElementState::Pressed;
                n.pointer(
                    if pressed { "pointerdown" } else { "pointerup" },
                    Some(b),
                    pressed,
                );
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let (x, y) = match delta {
                    MouseScrollDelta::LineDelta(x, y) => (x as f64 * 24., -y as f64 * 24.),
                    MouseScrollDelta::PixelDelta(p) => (p.x, -p.y),
                };
                let host = n.app.inspector || n.app.pointer[1] >= n.app.canvas_height as f64;
                n.app.input(json!({"type":"wheel","x":n.app.pointer[0],"y":n.app.pointer[1],"deltaX":x,"deltaY":y}),host);
            }
            WindowEvent::Focused(false) => {
                n.app.focus_lost();
                n.app.buttons = 0;
                n.app.input(json!({"type":"pointerup","buttons":0,"button":0,"x":n.app.pointer[0],"y":n.app.pointer[1]}),n.capture_host);
            }
            _ => {}
        }
    }
    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if let Some(n) = self.native.as_ref().filter(|n| n.drawable()) {
            n.window.request_redraw();
            // FIFO presentation paces this surface at its display's refresh rate.
            event_loop.set_control_flow(ControlFlow::Poll);
        } else {
            event_loop.set_control_flow(ControlFlow::Wait);
        }
    }
}
