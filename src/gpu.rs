use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use std::{
    cell::RefCell,
    collections::{HashMap, VecDeque},
    future::Future,
    num::NonZeroU64,
    pin::Pin,
    sync::Arc,
    task::{Context as TaskContext, Poll, Waker},
};

type ValidationFuture = Pin<Box<dyn Future<Output = Option<wgpu::Error>>>>;
struct Validation {
    operation: String,
    future: ValidationFuture,
}
impl Validation {
    fn poll(&mut self) -> Poll<Option<wgpu::Error>> {
        self.future
            .as_mut()
            .poll(&mut TaskContext::from_waker(Waker::noop()))
    }
    fn message(&self, error: wgpu::Error) -> String {
        format!("GPU validation ({}): {error}", self.operation)
    }
}

#[derive(Default)]
struct Validations(VecDeque<Validation>);
impl Validations {
    fn enqueue(&mut self, mut validation: Validation) -> Result<()> {
        match validation.poll() {
            Poll::Ready(Some(error)) => bail!("{}", validation.message(error)),
            Poll::Ready(None) => {}
            Poll::Pending => self.0.push_back(validation),
        }
        Ok(())
    }
    fn collect(&mut self) -> Vec<String> {
        let mut errors = Vec::new();
        // Poll each selected future once. A slow check must not hold up ready
        // checks behind it, and a large backlog must not monopolize a frame.
        for _ in 0..self.0.len().min(256) {
            let mut validation = self.0.pop_front().unwrap();
            match validation.poll() {
                Poll::Ready(Some(error)) => errors.push(validation.message(error)),
                Poll::Ready(None) => {}
                Poll::Pending => self.0.push_back(validation),
            }
        }
        errors
    }
}

pub const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
pub struct Target {
    pub texture: wgpu::Texture,
    pub view: wgpu::TextureView,
    pub width: u32,
    pub height: u32,
}
impl Target {
    pub fn new(device: &wgpu::Device, width: u32, height: u32) -> Arc<Self> {
        let width = width.clamp(1, device.limits().max_texture_dimension_2d);
        let height = height.clamp(1, device.limits().max_texture_dimension_2d);
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Field canvas"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[wgpu::TextureFormat::Rgba8UnormSrgb],
        });
        let view = texture.create_view(&Default::default());
        Arc::new(Self {
            texture,
            view,
            width,
            height,
        })
    }
}
enum Resource {
    Buffer(wgpu::Buffer),
    Texture(wgpu::Texture),
    View(wgpu::TextureView),
    Sampler(wgpu::Sampler),
    Shader(wgpu::ShaderModule, String),
    Render(wgpu::RenderPipeline),
    Compute(wgpu::ComputePipeline),
    Layout(wgpu::BindGroupLayout),
    Group(wgpu::BindGroup),
}
macro_rules! getter {
    ($name:ident,$variant:ident,$ty:ty) => {
        fn $name(&self, id: u32) -> Result<&$ty> {
            match self.resources.get(&id) {
                Some(Resource::$variant(value)) => Ok(value),
                _ => bail!("Invalid {} handle: {}", stringify!($variant), id),
            }
        }
    };
}
pub struct Gpu {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub target: Arc<Target>,
    resources: HashMap<u32, Resource>,
    next: u32,
    validations: RefCell<Validations>,
}
pub fn number(v: &Value, key: &str, default: u64) -> u64 {
    v[key].as_u64().unwrap_or(default)
}
fn id(v: &Value) -> Result<u32> {
    v.as_u64()
        .or_else(|| v["id"].as_u64())
        .and_then(|x| x.try_into().ok())
        .context("Missing resource handle")
}
fn text<'a>(v: &'a Value, key: &str, default: &'a str) -> &'a str {
    v[key].as_str().unwrap_or(default)
}
fn array<'a>(v: &'a Value, key: &str) -> Result<&'a Vec<Value>> {
    v[key]
        .as_array()
        .with_context(|| format!("Expected {key} array"))
}
fn format(name: &str) -> Result<wgpu::TextureFormat> {
    Ok(match name {
        "rgba8unorm" => FORMAT,
        "rgba8unorm-srgb" => wgpu::TextureFormat::Rgba8UnormSrgb,
        "r8unorm" => wgpu::TextureFormat::R8Unorm,
        "rgba16float" => wgpu::TextureFormat::Rgba16Float,
        "depth24plus" => wgpu::TextureFormat::Depth24Plus,
        "depth32float" => wgpu::TextureFormat::Depth32Float,
        _ => bail!("Unsupported texture format: {name}"),
    })
}
fn vertex_format(s: &str) -> Result<wgpu::VertexFormat> {
    use wgpu::VertexFormat::*;
    Ok(match s {
        "float32" => Float32,
        "float32x2" => Float32x2,
        "float32x3" => Float32x3,
        "float32x4" => Float32x4,
        "uint32" => Uint32,
        "uint32x2" => Uint32x2,
        "uint32x3" => Uint32x3,
        "uint32x4" => Uint32x4,
        "unorm8x4" => Unorm8x4,
        _ => bail!("Unsupported vertex format: {s}"),
    })
}
fn color(v: &Value) -> wgpu::Color {
    if let Some(a) = v.as_array() {
        return wgpu::Color {
            r: a.first().and_then(Value::as_f64).unwrap_or(0.),
            g: a.get(1).and_then(Value::as_f64).unwrap_or(0.),
            b: a.get(2).and_then(Value::as_f64).unwrap_or(0.),
            a: a.get(3).and_then(Value::as_f64).unwrap_or(1.),
        };
    }
    wgpu::Color {
        r: v["r"].as_f64().unwrap_or(0.),
        g: v["g"].as_f64().unwrap_or(0.),
        b: v["b"].as_f64().unwrap_or(0.),
        a: v["a"].as_f64().unwrap_or(1.),
    }
}
impl Gpu {
    pub fn new(device: wgpu::Device, queue: wgpu::Queue, width: u32, height: u32) -> Self {
        let target = Target::new(&device, width, height);
        Self {
            device,
            queue,
            target,
            resources: HashMap::new(),
            next: 1,
            validations: RefCell::new(Validations::default()),
        }
    }
    pub fn headless(width: u32, height: u32) -> Result<Self> {
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor::default());
        let adapter =
            pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
                .context("No GPU adapter")?;
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default(), None))?;
        Ok(Self::new(device, queue, width, height))
    }
    fn insert(&mut self, resource: Resource) -> Value {
        let id = self.next;
        self.next += 1;
        self.resources.insert(id, resource);
        json!(id)
    }
    getter!(buffer, Buffer, wgpu::Buffer);
    getter!(texture, Texture, wgpu::Texture);
    getter!(view, View, wgpu::TextureView);
    getter!(sampler, Sampler, wgpu::Sampler);
    fn shader(&self, id: u32) -> Result<&wgpu::ShaderModule> {
        match self.resources.get(&id) {
            Some(Resource::Shader(module, _)) => Ok(module),
            _ => bail!("Invalid Shader handle: {id}"),
        }
    }
    fn shader_source(&self, id: u32) -> Option<&str> {
        match self.resources.get(&id) {
            Some(Resource::Shader(_, code)) => Some(code),
            _ => None,
        }
    }
    getter!(render, Render, wgpu::RenderPipeline);
    getter!(compute, Compute, wgpu::ComputePipeline);
    getter!(layout, Layout, wgpu::BindGroupLayout);
    getter!(group, Group, wgpu::BindGroup);
    fn target_view(&self, handle: u32) -> Result<&wgpu::TextureView> {
        if handle == 0 {
            Ok(&self.target.view)
        } else {
            self.view(handle)
        }
    }
    pub fn resize(&mut self, width: u32, height: u32) {
        self.target = Target::new(&self.device, width, height);
    }
    pub fn call(&mut self, op: &str, d: Value) -> Result<Value> {
        self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let result = self.call_inner(op, &d);
        self.finish_validation(op.into())?;
        result
    }
    fn finish_validation(&self, operation: String) -> Result<()> {
        self.validations.borrow_mut().enqueue(Validation {
            operation,
            future: Box::pin(self.device.pop_error_scope()),
        })
    }
    /// Advance validation callbacks without waiting for GPU work to complete.
    /// Called by the runtime between script callbacks, including while paused.
    pub fn poll_validation_errors(&self) -> Vec<String> {
        if self.validations.borrow().0.is_empty() {
            return Vec::new();
        }
        self.device.poll(wgpu::Maintain::Poll);
        self.validations.borrow_mut().collect()
    }
    #[cfg(test)]
    pub(crate) fn defer_validation_for_test(
        &self,
        operation: &str,
        future: impl Future<Output = Option<wgpu::Error>> + 'static,
    ) {
        self.validations
            .borrow_mut()
            .enqueue(Validation {
                operation: operation.into(),
                future: Box::pin(future),
            })
            .unwrap();
    }
    fn call_inner(&mut self, op: &str, d: &Value) -> Result<Value> {
        match op {
            "buffer" => {
                let size = number(d, "size", 4)
                    .max(4)
                    .checked_next_multiple_of(4)
                    .context("Buffer size overflow")?;
                if size > self.device.limits().max_buffer_size {
                    bail!("Buffer exceeds device limits");
                }
                let usage = wgpu::BufferUsages::from_bits(d["usage"].as_u64().unwrap_or(0) as u32)
                    .context("Invalid buffer usage")?;
                let value = self.device.create_buffer(&wgpu::BufferDescriptor {
                    label: None,
                    size,
                    usage,
                    mapped_at_creation: false,
                });
                Ok(self.insert(Resource::Buffer(value)))
            }
            "texture" => {
                let size = array(d, "size")?;
                let width = size.first().and_then(Value::as_u64).unwrap_or(1) as u32;
                let height = size.get(1).and_then(Value::as_u64).unwrap_or(1) as u32;
                let limit = self.device.limits().max_texture_dimension_2d;
                if width == 0 || height == 0 || width > limit || height > limit {
                    bail!("Invalid texture dimensions");
                }
                let usage = wgpu::TextureUsages::from_bits(number(d, "usage", 6) as u32)
                    .context("Invalid texture usage")?;
                let value = self.device.create_texture(&wgpu::TextureDescriptor {
                    label: None,
                    size: wgpu::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: format(text(d, "format", "rgba8unorm"))?,
                    usage,
                    view_formats: &[],
                });
                Ok(self.insert(Resource::Texture(value)))
            }
            "view" => {
                let view = self
                    .texture(id(&d["texture"])?)?
                    .create_view(&Default::default());
                Ok(self.insert(Resource::View(view)))
            }
            "sampler" => {
                let filter = if text(d, "magFilter", "linear") == "nearest" {
                    wgpu::FilterMode::Nearest
                } else {
                    wgpu::FilterMode::Linear
                };
                let value = self.device.create_sampler(&wgpu::SamplerDescriptor {
                    mag_filter: filter,
                    min_filter: filter,
                    ..Default::default()
                });
                Ok(self.insert(Resource::Sampler(value)))
            }
            "shader" => {
                crate::renderer_process::trace_gpu("shader", d);
                let value = self
                    .device
                    .create_shader_module(wgpu::ShaderModuleDescriptor {
                        label: None,
                        source: wgpu::ShaderSource::Wgsl(text(d, "code", "").into()),
                    });
                Ok(self.insert(Resource::Shader(value, text(d, "code", "").into())))
            }
            "renderPipeline" => {
                let vertex = &d["vertex"];
                let fragment = &d["fragment"];
                let shader = self.shader(id(&vertex["module"])?)?;
                let fragment_shader = self.shader(id(&fragment["module"])?)?;
                crate::renderer_process::trace_gpu(
                    "renderPipeline",
                    &json!({"descriptor":d,"vertexSource":self.shader_source(id(&vertex["module"])?) ,"fragmentSource":self.shader_source(id(&fragment["module"])?) }),
                );
                let buffer_descs = vertex["buffers"].as_array().cloned().unwrap_or_default();
                let attributes: Vec<Vec<wgpu::VertexAttribute>> = buffer_descs
                    .iter()
                    .map(|b| {
                        array(b, "attributes")?
                            .iter()
                            .map(|a| {
                                Ok(wgpu::VertexAttribute {
                                    format: vertex_format(text(a, "format", "float32x2"))?,
                                    offset: number(a, "offset", 0),
                                    shader_location: number(a, "shaderLocation", 0) as u32,
                                })
                            })
                            .collect()
                    })
                    .collect::<Result<_>>()?;
                let buffers: Vec<_> = buffer_descs
                    .iter()
                    .enumerate()
                    .map(|(i, b)| wgpu::VertexBufferLayout {
                        array_stride: number(b, "arrayStride", 8),
                        step_mode: if text(b, "stepMode", "vertex") == "instance" {
                            wgpu::VertexStepMode::Instance
                        } else {
                            wgpu::VertexStepMode::Vertex
                        },
                        attributes: &attributes[i],
                    })
                    .collect();
                let topology = match text(&d["primitive"], "topology", "triangle-list") {
                    "line-list" => wgpu::PrimitiveTopology::LineList,
                    "line-strip" => wgpu::PrimitiveTopology::LineStrip,
                    "point-list" => wgpu::PrimitiveTopology::PointList,
                    "triangle-strip" => wgpu::PrimitiveTopology::TriangleStrip,
                    _ => wgpu::PrimitiveTopology::TriangleList,
                };
                let target = &fragment["targets"][0];
                let targets = [Some(wgpu::ColorTargetState {
                    format: format(text(target, "format", "rgba8unorm"))?,
                    blend: if target["blend"].is_null() || target["blend"] == false {
                        None
                    } else {
                        Some(wgpu::BlendState::ALPHA_BLENDING)
                    },
                    write_mask: wgpu::ColorWrites::ALL,
                })];
                let depth = if d["depthStencil"].is_object() {
                    Some(wgpu::DepthStencilState {
                        format: format(text(&d["depthStencil"], "format", "depth24plus"))?,
                        depth_write_enabled: d["depthStencil"]["depthWriteEnabled"]
                            .as_bool()
                            .unwrap_or(true),
                        depth_compare: match text(&d["depthStencil"], "depthCompare", "less") {
                            "always" => wgpu::CompareFunction::Always,
                            "less-equal" => wgpu::CompareFunction::LessEqual,
                            _ => wgpu::CompareFunction::Less,
                        },
                        stencil: Default::default(),
                        bias: Default::default(),
                    })
                } else {
                    None
                };
                let value = self
                    .device
                    .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                        label: None,
                        layout: None,
                        vertex: wgpu::VertexState {
                            module: shader,
                            entry_point: Some(text(vertex, "entryPoint", "vs")),
                            compilation_options: Default::default(),
                            buffers: &buffers,
                        },
                        fragment: Some(wgpu::FragmentState {
                            module: fragment_shader,
                            entry_point: Some(text(fragment, "entryPoint", "fs")),
                            compilation_options: Default::default(),
                            targets: &targets,
                        }),
                        primitive: wgpu::PrimitiveState {
                            topology,
                            cull_mode: if text(&d["primitive"], "cullMode", "none") == "back" {
                                Some(wgpu::Face::Back)
                            } else {
                                None
                            },
                            ..Default::default()
                        },
                        depth_stencil: depth,
                        multisample: Default::default(),
                        multiview: None,
                        cache: None,
                    });
                Ok(self.insert(Resource::Render(value)))
            }
            "computePipeline" => {
                crate::renderer_process::trace_gpu(
                    "computePipeline",
                    &json!({"descriptor":d,"source":self.shader_source(id(&d["compute"]["module"])?) }),
                );
                let value = self
                    .device
                    .create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                        label: None,
                        layout: None,
                        module: self.shader(id(&d["compute"]["module"])?)?,
                        entry_point: Some(text(&d["compute"], "entryPoint", "main")),
                        compilation_options: Default::default(),
                        cache: None,
                    });
                Ok(self.insert(Resource::Compute(value)))
            }
            "layout" => {
                let pipeline = id(&d["pipeline"])?;
                let index = number(d, "index", 0) as u32;
                if index >= self.device.limits().max_bind_groups {
                    bail!("Bind group index exceeds limits");
                }
                let value = if text(d, "kind", "render") == "compute" {
                    self.compute(pipeline)?.get_bind_group_layout(index)
                } else {
                    self.render(pipeline)?.get_bind_group_layout(index)
                };
                Ok(self.insert(Resource::Layout(value)))
            }
            "bindGroup" => {
                let entries = array(d, "entries")?
                    .iter()
                    .map(|entry| {
                        let resource = &entry["resource"];
                        let handle = id(resource)?;
                        let binding = match text(resource, "kind", "") {
                            "buffer" => wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                                buffer: self.buffer(handle)?,
                                offset: number(resource, "offset", 0),
                                size: resource["size"].as_u64().and_then(NonZeroU64::new),
                            }),
                            "view" => wgpu::BindingResource::TextureView(self.view(handle)?),
                            "sampler" => wgpu::BindingResource::Sampler(self.sampler(handle)?),
                            _ => bail!("Bind resource must be a buffer, texture view, or sampler"),
                        };
                        Ok(wgpu::BindGroupEntry {
                            binding: number(entry, "binding", 0) as u32,
                            resource: binding,
                        })
                    })
                    .collect::<Result<Vec<_>>>()?;
                let value = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: None,
                    layout: self.layout(id(&d["layout"])?)?,
                    entries: &entries,
                });
                Ok(self.insert(Resource::Group(value)))
            }
            "submit" => {
                self.submit(array(d, "commands")?)?;
                Ok(Value::Null)
            }
            "destroy" => {
                self.resources.remove(&id(&d["resource"])?);
                Ok(Value::Null)
            }
            _ => bail!("Unknown GPU operation: {op}"),
        }
    }
    pub fn write(&self, op: &str, handle: u32, bytes: &[u8], options: &Value) -> Result<()> {
        self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let result = (|| {
            match op {
                "buffer" => {
                    let buffer = self.buffer(handle)?;
                    let offset = number(options, "offset", 0);
                    if !offset.is_multiple_of(4)
                        || !bytes.len().is_multiple_of(4)
                        || offset
                            .checked_add(bytes.len() as u64)
                            .is_none_or(|end| end > buffer.size())
                    {
                        bail!("Buffer write requires 4-byte alignment and sufficient capacity");
                    }
                    self.queue.write_buffer(buffer, offset, bytes);
                }
                "texture" => {
                    let texture = self.texture(handle)?;
                    let bpp = match texture.format() {
                        wgpu::TextureFormat::R8Unorm => 1,
                        wgpu::TextureFormat::Rgba8Unorm | wgpu::TextureFormat::Rgba8UnormSrgb => 4,
                        wgpu::TextureFormat::Rgba16Float => 8,
                        _ => bail!("Texture format is not uploadable"),
                    };
                    let row = number(options, "bytesPerRow", (texture.width() * bpp) as u64) as u32;
                    if row < texture.width() * bpp
                        || bytes.len()
                            < (row as u64 * (texture.height() - 1) as u64
                                + (texture.width() * bpp) as u64)
                                as usize
                    {
                        bail!("Texture data is too short");
                    }
                    self.queue.write_texture(
                        wgpu::TexelCopyTextureInfo {
                            texture,
                            mip_level: 0,
                            origin: Default::default(),
                            aspect: Default::default(),
                        },
                        bytes,
                        wgpu::TexelCopyBufferLayout {
                            offset: 0,
                            bytes_per_row: Some(row),
                            rows_per_image: Some(texture.height()),
                        },
                        texture.size(),
                    );
                }
                _ => bail!("Unknown upload operation"),
            }
            Ok(())
        })();
        self.finish_validation(format!("{op} upload, handle {handle}"))?;
        result
    }
    fn submit(&self, commands: &[Value]) -> Result<()> {
        let mut encoder = self.device.create_command_encoder(&Default::default());
        for command in commands {
            match text(command, "op", "") {
                "render" => {
                    let attachment = &command["attachment"];
                    let view = self.target_view(number(attachment, "view", 0) as u32)?;
                    let attachments = [Some(wgpu::RenderPassColorAttachment {
                        view,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: if text(attachment, "loadOp", "clear") == "load" {
                                wgpu::LoadOp::Load
                            } else {
                                wgpu::LoadOp::Clear(color(&attachment["clearValue"]))
                            },
                            store: wgpu::StoreOp::Store,
                        },
                    })];
                    let depth = if command["depth"].is_object() {
                        let d = &command["depth"];
                        Some(wgpu::RenderPassDepthStencilAttachment {
                            view: self.view(number(d, "view", 0) as u32)?,
                            depth_ops: Some(wgpu::Operations {
                                load: wgpu::LoadOp::Clear(
                                    d["depthClearValue"].as_f64().unwrap_or(1.) as f32,
                                ),
                                store: wgpu::StoreOp::Store,
                            }),
                            stencil_ops: None,
                        })
                    } else {
                        None
                    };
                    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: None,
                        color_attachments: &attachments,
                        depth_stencil_attachment: depth,
                        timestamp_writes: None,
                        occlusion_query_set: None,
                    });
                    for c in array(command, "commands")? {
                        match text(c, "op", "") {
                            "pipeline" => {
                                pass.set_pipeline(self.render(number(c, "id", 0) as u32)?)
                            }
                            "vertex" => {
                                let b = self.buffer(number(c, "id", 0) as u32)?;
                                let offset = number(c, "offset", 0);
                                if offset >= b.size() {
                                    bail!("Vertex buffer offset out of bounds");
                                }
                                pass.set_vertex_buffer(
                                    number(c, "slot", 0) as u32,
                                    b.slice(offset..),
                                );
                            }
                            "index" => pass.set_index_buffer(
                                self.buffer(number(c, "id", 0) as u32)?.slice(..),
                                if text(c, "format", "uint32") == "uint16" {
                                    wgpu::IndexFormat::Uint16
                                } else {
                                    wgpu::IndexFormat::Uint32
                                },
                            ),
                            "group" => pass.set_bind_group(
                                number(c, "index", 0) as u32,
                                self.group(number(c, "id", 0) as u32)?,
                                &[],
                            ),
                            "draw" => {
                                let first = number(c, "firstVertex", 0) as u32;
                                let instance = number(c, "firstInstance", 0) as u32;
                                pass.draw(
                                    first
                                        ..first
                                            .checked_add(
                                                number(c, "count", 0)
                                                    .try_into()
                                                    .context("Draw count overflow")?,
                                            )
                                            .context("Draw range overflow")?,
                                    instance
                                        ..instance
                                            .checked_add(
                                                number(c, "instances", 1)
                                                    .try_into()
                                                    .context("Instance count overflow")?,
                                            )
                                            .context("Instance range overflow")?,
                                );
                            }
                            "drawIndexed" => {
                                let first = number(c, "firstIndex", 0) as u32;
                                let instance = number(c, "firstInstance", 0) as u32;
                                pass.draw_indexed(
                                    first
                                        ..first
                                            .checked_add(
                                                number(c, "count", 0)
                                                    .try_into()
                                                    .context("Draw count overflow")?,
                                            )
                                            .context("Draw range overflow")?,
                                    c["baseVertex"].as_i64().unwrap_or(0) as i32,
                                    instance
                                        ..instance
                                            .checked_add(
                                                number(c, "instances", 1)
                                                    .try_into()
                                                    .context("Instance count overflow")?,
                                            )
                                            .context("Instance range overflow")?,
                                );
                            }
                            "scissor" => pass.set_scissor_rect(
                                number(c, "x", 0) as u32,
                                number(c, "y", 0) as u32,
                                number(c, "width", 1) as u32,
                                number(c, "height", 1) as u32,
                            ),
                            _ => bail!("Unknown render command"),
                        }
                    }
                }
                "compute" => {
                    let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                        label: None,
                        timestamp_writes: None,
                    });
                    for c in array(command, "commands")? {
                        match text(c, "op", "") {
                            "pipeline" => {
                                pass.set_pipeline(self.compute(number(c, "id", 0) as u32)?)
                            }
                            "group" => pass.set_bind_group(
                                number(c, "index", 0) as u32,
                                self.group(number(c, "id", 0) as u32)?,
                                &[],
                            ),
                            "dispatch" => pass.dispatch_workgroups(
                                number(c, "x", 1) as u32,
                                number(c, "y", 1) as u32,
                                number(c, "z", 1) as u32,
                            ),
                            _ => bail!("Unknown compute command"),
                        }
                    }
                }
                "copyBuffer" => encoder.copy_buffer_to_buffer(
                    self.buffer(number(command, "source", 0) as u32)?,
                    number(command, "sourceOffset", 0),
                    self.buffer(number(command, "destination", 0) as u32)?,
                    number(command, "destinationOffset", 0),
                    number(command, "size", 0),
                ),
                _ => bail!("Unknown command encoder operation"),
            }
        }
        self.queue.submit([encoder.finish()]);
        Ok(())
    }
    pub fn read_buffer(&self, handle: u32) -> Result<Vec<u8>> {
        let source = self.buffer(handle)?;
        if !source.usage().contains(wgpu::BufferUsages::COPY_SRC) {
            bail!("readBuffer requires COPY_SRC usage");
        }
        let staging = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: source.size(),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        encoder.copy_buffer_to_buffer(source, 0, &staging, 0, source.size());
        self.queue.submit([encoder.finish()]);
        read_mapped(&self.device, &staging)
    }
    pub fn read_pixels(&self) -> Result<Vec<u8>> {
        let row = (self.target.width * 4).next_multiple_of(256);
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: (row * self.target.height) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &self.target.texture,
                mip_level: 0,
                origin: Default::default(),
                aspect: Default::default(),
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: Some(self.target.height),
                },
            },
            self.target.texture.size(),
        );
        self.queue.submit([encoder.finish()]);
        let raw = read_mapped(&self.device, &buffer)?;
        let width_bytes = (self.target.width * 4) as usize;
        let mut pixels = Vec::with_capacity(width_bytes * self.target.height as usize);
        for source_row in raw.chunks(row as usize) {
            pixels.extend_from_slice(&source_row[..width_bytes]);
        }
        Ok(pixels)
    }
    pub fn snapshot(&self) -> Result<Vec<u8>> {
        let image =
            image::RgbaImage::from_raw(self.target.width, self.target.height, self.read_pixels()?)
                .context("Invalid readback dimensions")?;
        let mut png = std::io::Cursor::new(Vec::new());
        image.write_to(&mut png, image::ImageFormat::Png)?;
        Ok(png.into_inner())
    }
}
fn read_mapped(device: &wgpu::Device, buffer: &wgpu::Buffer) -> Result<Vec<u8>> {
    let (tx, rx) = std::sync::mpsc::channel();
    buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    device.poll(wgpu::Maintain::Wait);
    rx.recv()??;
    let bytes = buffer.slice(..).get_mapped_range().to_vec();
    buffer.unmap();
    Ok(bytes)
}

#[cfg(test)]
mod validation_tests {
    use super::*;
    use std::{
        future::poll_fn,
        sync::atomic::{AtomicBool, AtomicUsize, Ordering},
    };

    #[test]
    fn pending_checks_never_wait_or_hide_ready_errors() {
        let mut checks = Validations::default();
        let ready = Arc::new(AtomicBool::new(false));
        let polls = Arc::new(AtomicUsize::new(0));
        let gate = ready.clone();
        let count = polls.clone();
        checks
            .enqueue(Validation {
                operation: "slow upload".into(),
                future: Box::pin(poll_fn(move |_| {
                    count.fetch_add(1, Ordering::Relaxed);
                    if gate.load(Ordering::Relaxed) {
                        Poll::Ready(None)
                    } else {
                        Poll::Pending
                    }
                })),
            })
            .unwrap();
        assert_eq!(polls.load(Ordering::Relaxed), 1);
        let mut first_poll = true;
        checks
            .enqueue(Validation {
                operation: "later upload".into(),
                future: Box::pin(poll_fn(move |_| {
                    if first_poll {
                        first_poll = false;
                        return Poll::Pending;
                    }
                    Poll::Ready(Some(wgpu::Error::Validation {
                        source: Box::new(std::io::Error::other("bad upload")),
                        description: "bad upload".into(),
                    }))
                })),
            })
            .unwrap();
        assert_eq!(
            checks.collect(),
            ["GPU validation (later upload): bad upload"]
        );
        assert_eq!(
            polls.load(Ordering::Relaxed),
            2,
            "No busy-polling of pending checks"
        );
        assert_eq!(checks.0.len(), 1);
        ready.store(true, Ordering::Relaxed);
        assert!(checks.collect().is_empty());
        assert!(
            checks.0.is_empty(),
            "Completed checks release their futures"
        );
    }
}
