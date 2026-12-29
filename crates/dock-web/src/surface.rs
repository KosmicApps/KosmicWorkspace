//! Drawing a web view's frames with a persistent GPU texture.
//!
//! CEF paints BGRA frames on the main thread ([`FrameBuffer::paint`]). Each frame
//! iced draws, the view's [`Primitive`] uploads only what changed since the last
//! upload into a texture kept per view, then draws it as one textured quad. The
//! texture always holds the last complete frame, so nothing flashes while a new
//! frame is on its way, and there is no per-frame image allocation.
//!
//! The shader also cuts the widget's rounded corners, with smoothed edges.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use cosmic::iced::{Color, Rectangle};
use cosmic::iced::wgpu;
use cosmic::iced::widget::shader::{Pipeline as PipelineTrait, Primitive as PrimitiveTrait, Viewport};

/// A region in physical pixels.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Region {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Default)]
struct Popup {
    region: Region,
    bgra: Vec<u8>,
}

/// The latest frame of one view, shared between CEF's paint callback and the GPU.
#[derive(Debug, Default)]
pub(crate) struct FrameBuffer {
    width: u32,
    height: u32,
    bgra: Vec<u8>,
    /// Changed regions not uploaded yet; `None` means everything.
    damage: Option<Vec<Region>>,
    /// An open `<select>` or similar, drawn over the view.
    popup: Option<Popup>,
    generation: u64,
}

impl FrameBuffer {
    /// Stores a painted view frame. `dirty` regions are in physical pixels.
    pub fn paint(&mut self, bgra: &[u8], width: u32, height: u32, dirty: &[Region]) {
        let resized = width != self.width || height != self.height;
        self.width = width;
        self.height = height;
        self.bgra.clear();
        self.bgra.extend_from_slice(bgra);
        if resized || dirty.is_empty() {
            self.damage = None;
        } else if let Some(damage) = &mut self.damage {
            damage.extend_from_slice(dirty);
        }
        // (Any open popup is uploaded again on top after the view.)
        self.generation += 1;
    }

    /// Stores the popup's pixels at `region` (physical pixels within the view).
    pub fn paint_popup(&mut self, bgra: &[u8], region: Region) {
        self.popup = Some(Popup { region, bgra: bgra.to_vec() });
        self.generation += 1;
    }

    pub fn hide_popup(&mut self) {
        if let Some(popup) = self.popup.take() {
            // Uncover what was under it.
            self.damage.get_or_insert_with(Vec::new).push(popup.region);
            self.generation += 1;
        }
    }

    /// A copy of the current frame (BGRA), for debugging.
    pub fn snapshot(&self) -> Option<(u32, u32, Vec<u8>)> {
        (self.width > 0).then(|| (self.width, self.height, self.bgra.clone()))
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }
}

pub(crate) type SharedFrame = Arc<Mutex<FrameBuffer>>;

static NEXT_KEY: AtomicU64 = AtomicU64::new(1);
static UPLOADS: AtomicU64 = AtomicU64::new(0);

/// How many frames have been uploaded to the GPU, across all views (for diagnostics:
/// compare with frames painted to see if any are dropped before the screen).
pub fn frames_uploaded() -> u64 {
    UPLOADS.load(Ordering::Relaxed)
}

/// What the widget draws: a handle to one view's frames.
#[derive(Debug, Clone)]
pub struct Surface {
    key: u64,
    frame: SharedFrame,
}

impl Surface {
    pub(crate) fn new(frame: SharedFrame) -> Self {
        Self { key: NEXT_KEY.fetch_add(1, Ordering::Relaxed), frame }
    }

    /// `radius` is in logical pixels. `fill` shows where the page hasn't painted yet.
    pub(crate) fn primitive(&self, radius: f32, fill: Color) -> Primitive {
        Primitive { key: self.key, frame: self.frame.clone(), radius, fill }
    }
}

#[derive(Debug)]
pub(crate) struct Primitive {
    key: u64,
    frame: SharedFrame,
    radius: f32,
    fill: Color,
}

struct Entry {
    texture: wgpu::Texture,
    uniforms: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    size: (u32, u32),
    uploaded: u64,
    /// The widget's bounds, in physical pixels of the target.
    viewport: [f32; 4],
    used: bool,
}

pub(crate) struct Pipeline {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    srgb: bool,
    texture_format: wgpu::TextureFormat,
    entries: HashMap<u64, Entry>,
}

const SHADER: &str = r"
struct Out {
    @builtin(position) position: vec4<f32>,
    // Physical pixels from the widget's top-left corner.
    @location(0) at: vec2<f32>,
};

struct Uniforms {
    fill: vec4<f32>,
    size: vec2<f32>,
    radius: f32,
    unused: f32,
};

@group(0) @binding(0) var page: texture_2d<f32>;
@group(0) @binding(1) var<uniform> u: Uniforms;

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> Out {
    // Triangle strip covering the viewport: (0,0) (1,0) (0,1) (1,1).
    let uv = vec2<f32>(f32(i & 1u), f32(i >> 1u));
    var out: Out;
    out.position = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
    out.at = uv * u.size;
    return out;
}

@fragment
fn fs_main(in: Out) -> @location(0) vec4<f32> {
    // Frame pixels map 1:1 to the screen's, which keeps text crisp. A frame that lags
    // behind a resize is cropped or filled in, never stretched.
    let pixel = vec2<i32>(floor(in.at));
    var color = u.fill.rgb;
    if (all(pixel < vec2<i32>(textureDimensions(page)))) {
        color = textureLoad(page, pixel, 0).rgb;
    }
    // Distance to the edge of the rounded rectangle (negative inside).
    let half_size = u.size * 0.5;
    let q = abs(in.at - half_size) - half_size + u.radius;
    let distance = length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - u.radius;
    let alpha = clamp(0.5 - distance, 0.0, 1.0);
    return vec4<f32>(color * alpha, alpha);
}
";

fn uniform_bytes(fill: [f32; 3], size: (f32, f32), radius: f32) -> [u8; 32] {
    let mut out = [0; 32];
    let values = [fill[0], fill[1], fill[2], 1.0, size.0, size.1, radius, 0.0];
    for (chunk, value) in out.as_chunks_mut::<4>().0.iter_mut().zip(values) {
        *chunk = value.to_ne_bytes();
    }
    out
}

impl PipelineTrait for Pipeline {
    fn new(device: &wgpu::Device, _queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        // CEF's pixels are sRGB-encoded. If the target encodes to sRGB on write, the
        // texture must decode on read, or colours come out washed out.
        let texture_format =
            if format.is_srgb() { wgpu::TextureFormat::Bgra8UnormSrgb } else { wgpu::TextureFormat::Bgra8Unorm };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("dock-web page"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("dock-web page"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("dock-web page"),
            bind_group_layouts: &[&layout],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("dock-web page"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    // Pages are opaque; only the corners' edges blend.
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleStrip, ..Default::default() },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        Self { pipeline, layout, srgb: format.is_srgb(), texture_format, entries: HashMap::new() }
    }

    fn trim(&mut self) {
        // Drop textures of views that weren't drawn since the last trim.
        self.entries.retain(|_, e| std::mem::take(&mut e.used));
    }
}

impl Pipeline {
    fn create_entry(&self, device: &wgpu::Device, width: u32, height: u32) -> Entry {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("dock-web page"),
            size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.texture_format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("dock-web page"),
            size: 32,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("dock-web page"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) },
                wgpu::BindGroupEntry { binding: 1, resource: uniforms.as_entire_binding() },
            ],
        });
        Entry {
            texture,
            uniforms,
            bind_group,
            size: (width, height),
            uploaded: 0,
            viewport: [0.0; 4],
            used: true,
        }
    }
}

/// Copies `region` of a `stride_px`-wide BGRA buffer into the texture at the same place.
fn upload(queue: &wgpu::Queue, texture: &wgpu::Texture, bgra: &[u8], stride_px: u32, region: Region, at: (u32, u32)) {
    let tex = texture.size();
    let width = region.width.min(tex.width.saturating_sub(at.0));
    let height = region.height.min(tex.height.saturating_sub(at.1));
    if width == 0 || height == 0 {
        return;
    }
    let offset = (region.y as u64 * stride_px as u64 + region.x as u64) * 4;
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d { x: at.0, y: at.1, z: 0 },
            aspect: wgpu::TextureAspect::All,
        },
        bgra,
        wgpu::TexelCopyBufferLayout { offset, bytes_per_row: Some(stride_px * 4), rows_per_image: None },
        wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
    );
}

impl PrimitiveTrait for Primitive {
    type Pipeline = Pipeline;

    fn prepare(
        &self,
        pipeline: &mut Pipeline,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bounds: &Rectangle,
        viewport: &Viewport,
    ) {
        let mut frame = self.frame.lock().unwrap_or_else(|e| e.into_inner());
        if frame.width == 0 || frame.height == 0 {
            return;
        }
        let size = (frame.width, frame.height);
        let recreate = pipeline.entries.get(&self.key).is_none_or(|e| e.size != size);
        if recreate {
            let entry = pipeline.create_entry(device, size.0, size.1);
            pipeline.entries.insert(self.key, entry);
        }
        let srgb = pipeline.srgb;
        let Some(entry) = pipeline.entries.get_mut(&self.key) else { return };
        entry.used = true;

        if recreate || entry.uploaded != frame.generation {
            let full = Region { x: 0, y: 0, width: size.0, height: size.1 };
            let regions = match (&frame.damage, recreate) {
                (Some(d), false) => d.clone(),
                _ => vec![full],
            };
            for r in regions {
                upload(queue, &entry.texture, &frame.bgra, size.0, r, (r.x, r.y));
            }
            if let Some(popup) = &frame.popup {
                let r = popup.region;
                upload(queue, &entry.texture, &popup.bgra, r.width, Region { x: 0, y: 0, ..r }, (r.x, r.y));
            }
            frame.damage = Some(Vec::new());
            entry.uploaded = frame.generation;
            UPLOADS.fetch_add(1, Ordering::Relaxed);
        }

        // Edges are rounded separately, so the size always reaches the far edge's pixel.
        let scale = viewport.scale_factor() as f32;
        let (x, y) = ((bounds.x * scale).round(), (bounds.y * scale).round());
        let width = ((bounds.x + bounds.width) * scale).round() - x;
        let height = ((bounds.y + bounds.height) * scale).round() - y;
        entry.viewport = [x, y, width, height];
        let fill = if srgb {
            let [r, g, b, _] = self.fill.into_linear();
            [r, g, b]
        } else {
            [self.fill.r, self.fill.g, self.fill.b]
        };
        let radius = (self.radius * scale).min(width / 2.0).min(height / 2.0).max(0.0);
        queue.write_buffer(&entry.uniforms, 0, &uniform_bytes(fill, (width, height), radius));
    }

    fn draw(&self, pipeline: &Pipeline, pass: &mut wgpu::RenderPass<'_>) -> bool {
        let Some(entry) = pipeline.entries.get(&self.key) else { return true };
        let [vx, vy, vw, vh] = entry.viewport;
        if vw < 1.0 || vh < 1.0 {
            return true;
        }
        pass.set_viewport(vx, vy, vw, vh, 0.0, 1.0);
        pass.set_pipeline(&pipeline.pipeline);
        pass.set_bind_group(0, &entry.bind_group, &[]);
        pass.draw(0..4, 0..1);
        true
    }
}
