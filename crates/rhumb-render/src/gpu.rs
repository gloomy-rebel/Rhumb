//! Uploads and draws frames.

use crate::atlas::ATLAS_SIZE;
use crate::map::Frame;
use crate::mesh::{TileMesh, Vertex};
use crate::placement::Instance;
use crate::route::RouteVertex;
use crate::style::Kind;
use bytemuck::{Pod, Zeroable};
use rhumb_geo::{Projection, UnwrappedTile, World};
use std::collections::HashMap;
use wgpu::util::DeviceExt;

const SCENE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// Cells along each edge of a picture laid over the globe.
const GLOBE_CELLS: u32 = 16;
const SAMPLES: u32 = 4;
const MAX_PAINTS: usize = 128;
const MAX_PANELS: usize = 16;
/// The blurred copy of the map is this many times smaller.
const BLUR_SHRINK: u32 = 4;
/// Frames after which the GPU copy of an unused tile is dropped.
const TILE_LIFETIME: u64 = 240;

/// A floating panel drawn as frosted glass, in logical pixels relative to the map.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlassPanel {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub radius: f32,
}

/// Size of the map on the target.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Area {
    /// Logical size.
    pub width: f32,
    pub height: f32,
    /// Physical pixels per logical pixel.
    pub scale: f32,
}

impl Area {
    fn pixels(self) -> (u32, u32) {
        let pixels = |length: f32| ((length * self.scale).round() as u32).max(1);
        (pixels(self.width), pixels(self.height))
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuPaint {
    color: [f32; 4],
    width: f32,
    dash: f32,
    padding: [f32; 2],
}

/// Builds a shader that draws the ground, with the shared code of `view.wgsl` in front.
macro_rules! ground_shader {
    ($name:literal) => {
        wgpu::ShaderModuleDescriptor {
            label: Some($name),
            source: wgpu::ShaderSource::Wgsl(std::borrow::Cow::Borrowed(concat!(
                include_str!("shaders/view.wgsl"),
                include_str!(concat!("shaders/", $name, ".wgsl")),
            ))),
        }
    };
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Globals {
    viewport: [f32; 2],
    scale: f32,
    globe: f32,
    matrix: [[f32; 4]; 4],
    east: [f32; 4],
    south: [f32; 4],
    up: [f32; 4],
    eye: [f32; 4],
    roof: [f32; 4],
    wall: [f32; 4],
    raise: f32,
    padding: [f32; 3],
    paints: [GpuPaint; MAX_PAINTS],
}

/// Where a tile goes, as `Tile` in `view.wgsl` has it.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuTilePlace {
    origin: [f32; 2],
    world: [f32; 2],
    extent: f32,
    world_size: f32,
    metres: f32,
    padding: f32,
    clip: [f32; 4],
}

impl GpuTilePlace {
    fn new(tile: UnwrappedTile, clip: [f32; 4], projection: &Projection) -> Self {
        let (origin, size) = (tile.origin(), tile.size());
        let middle = World::new(origin.x + size / 2.0, origin.y + size / 2.0);
        let scale = projection.world_size;
        Self {
            origin: [
                ((origin.x - projection.centre.x) * scale) as f32,
                ((origin.y - projection.centre.y) * scale) as f32,
            ],
            world: [origin.x as f32, origin.y as f32],
            extent: (size * scale) as f32,
            world_size: size as f32,
            metres: projection.pixels_per_metre(middle) as f32,
            padding: 0.0,
            clip,
        }
    }
}

/// A picture laid over a tile, as one instance of `image.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuImagePlace {
    origin: [f32; 2],
    world: [f32; 2],
    sizes: [f32; 2],
    cells: f32,
    /// 1 or -1 for a cap over the north or south pole, 0 for a tile.
    pole: f32,
    clip: [f32; 4],
    color: [f32; 4],
}

impl GpuImagePlace {
    fn new(tile: UnwrappedTile, clip: [f32; 4], color: [f32; 4], projection: &Projection) -> Self {
        let place = GpuTilePlace::new(tile, clip, projection);
        let cells = if projection.globe > 0.0 {
            // The largest tiles bend the most.
            GLOBE_CELLS << u32::from(tile.id.z <= 2)
        } else {
            1
        };
        Self {
            origin: place.origin,
            world: place.world,
            sizes: [place.extent, place.world_size],
            cells: cells as f32,
            pole: 0.0,
            clip,
            color,
        }
    }

    /// A cap over a pole, for one copy of the world.
    fn cap(wrap: i32, pole: f32, color: [f32; 4], projection: &Projection) -> Self {
        let tile = UnwrappedTile {
            id: rhumb_geo::TileId::new(0, 0, 0),
            wrap,
        };
        Self {
            pole,
            cells: (GLOBE_CELLS * 2) as f32,
            ..Self::new(tile, [0.0, 0.0, 1.0, 1.0], color, projection)
        }
    }

    fn vertices(&self) -> u32 {
        let cells = self.cells as u32;
        cells * cells * 6
    }
}

/// Which picture to draw over which tile.
#[derive(Debug, Clone, Copy)]
struct ImageCommand {
    /// The picture, or `None` for plain colour.
    image: Option<u64>,
    vertices: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuPanel {
    bounds: [f32; 4],
    radius: f32,
    padding: [f32; 3],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Screen {
    viewport: [f32; 2],
    scale: f32,
    count: u32,
    tint: [f32; 4],
    edge: [f32; 4],
    shadow: f32,
    linear_target: u32,
    padding: [f32; 2],
    panels: [GpuPanel; MAX_PANELS],
}

/// Draws the map with `wgpu`.
#[derive(Debug)]
pub struct Renderer {
    linear_target: bool,
    sampler: wgpu::Sampler,
    texture_layout: wgpu::BindGroupLayout,
    compose_layout: wgpu::BindGroupLayout,

    globals: wgpu::Buffer,
    globals_group: wgpu::BindGroup,
    places: Growing,
    places_layout: wgpu::BindGroupLayout,
    places_group: Option<wgpu::BindGroup>,
    place_stride: u32,
    map_pipeline: wgpu::RenderPipeline,
    meshes: HashMap<u64, GpuMesh>,
    commands: Vec<DrawCommand>,
    image_pipeline: wgpu::RenderPipeline,
    images: HashMap<u64, GpuImage>,
    /// The picture drawn by each instance in `image_places`: first the land of the globe,
    /// then imagery, then hill shading.
    image_commands: Vec<ImageCommand>,
    image_places: Growing,
    /// How many of the commands are land and imagery.
    ground_commands: usize,
    /// The map commands drawn below the hill shading.
    below_shading: usize,
    white_group: wgpu::BindGroup,
    building_pipeline: wgpu::RenderPipeline,
    building_commands: Vec<DrawCommand>,

    route_pipeline: wgpu::RenderPipeline,
    routes: Growing,
    route_vertices: u32,

    atlas: wgpu::Texture,
    atlas_group: wgpu::BindGroup,
    atlas_generation: u64,
    atlas_seen: usize,
    glyph_pipeline: wgpu::RenderPipeline,
    instances: Growing,
    instance_count: u32,

    screen: wgpu::Buffer,
    screen_group: wgpu::BindGroup,
    shrink_pipeline: wgpu::RenderPipeline,
    blur_across_pipeline: wgpu::RenderPipeline,
    blur_down_pipeline: wgpu::RenderPipeline,
    compose_pipeline: wgpu::RenderPipeline,
    targets: Option<Targets>,
    has_panels: bool,
    background: wgpu::Color,
    frame: u64,
}

#[derive(Debug)]
struct GpuMesh {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    used: u64,
}

#[derive(Debug)]
struct GpuImage {
    group: wgpu::BindGroup,
    used: u64,
}

#[derive(Debug)]
struct DrawCommand {
    mesh: u64,
    place: u32,
    paint: u32,
    indices: std::ops::Range<u32>,
}

/// A buffer that is replaced by a larger one when it gets too small.
#[derive(Debug)]
struct Growing {
    buffer: wgpu::Buffer,
    usage: wgpu::BufferUsages,
}

impl Growing {
    fn new(device: &wgpu::Device, usage: wgpu::BufferUsages) -> Self {
        let usage = usage | wgpu::BufferUsages::COPY_DST;
        Self {
            buffer: Self::allocate(device, 16 * 1024, usage),
            usage,
        }
    }

    fn allocate(device: &wgpu::Device, size: u64, usage: wgpu::BufferUsages) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("rhumb growing buffer"),
            size,
            usage,
            mapped_at_creation: false,
        })
    }

    /// Writes `data`. Returns `true` when the buffer was replaced.
    fn write(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, data: &[u8]) -> bool {
        let needed = data.len() as u64;
        let grown = needed > self.buffer.size();
        if grown {
            self.buffer = Self::allocate(device, needed.next_power_of_two(), self.usage);
        }
        queue.write_buffer(&self.buffer, 0, data);
        grown
    }
}

/// Textures that depend on the size of the map.
#[derive(Debug)]
struct Targets {
    size: (u32, u32),
    multisampled: wgpu::TextureView,
    depth: wgpu::TextureView,
    scene: wgpu::TextureView,
    scene_group: wgpu::BindGroup,
    /// The sharp and the blurred map together.
    compose_group: wgpu::BindGroup,
    /// Two small textures that take turns while blurring.
    small: [(wgpu::TextureView, wgpu::BindGroup); 2],
}

impl Renderer {
    /// Creates a renderer that draws to targets of the given format.
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let uniform_layout = |label, dynamic, size| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(label),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: dynamic,
                        min_binding_size: wgpu::BufferSize::new(size),
                    },
                    count: None,
                }],
            })
        };
        let globals_layout = uniform_layout("rhumb globals", false, size_of::<Globals>() as u64);
        let places_layout =
            uniform_layout("rhumb tile place", true, size_of::<GpuTilePlace>() as u64);
        let screen_layout = uniform_layout("rhumb screen", false, size_of::<Screen>() as u64);
        let texture_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let sampler_entry = wgpu::BindGroupLayoutEntry {
            binding: 1,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        };
        let texture_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("rhumb texture"),
            entries: &[texture_entry(0), sampler_entry],
        });
        let compose_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("rhumb compose"),
            entries: &[texture_entry(0), sampler_entry, texture_entry(2)],
        });

        let uniform = |label, size| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let globals = uniform("rhumb globals", size_of::<Globals>() as u64);
        let screen = uniform("rhumb screen", size_of::<Screen>() as u64);
        let whole = |layout, buffer: &wgpu::Buffer| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("rhumb uniform"),
                layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: buffer.as_entire_binding(),
                }],
            })
        };
        let globals_group = whole(&globals_layout, &globals);
        let screen_group = whole(&screen_layout, &screen);

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("rhumb sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let atlas = device.create_texture(&texture(
            "rhumb atlas",
            (ATLAS_SIZE, ATLAS_SIZE),
            1,
            wgpu::TextureFormat::R8Unorm,
            wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        ));
        let atlas_group = texture_group(
            device,
            &texture_layout,
            &sampler,
            &atlas.create_view(&Default::default()),
            None,
        );

        let white = device.create_texture(&texture(
            "rhumb white",
            (1, 1),
            1,
            wgpu::TextureFormat::Rgba8Unorm,
            wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        ));
        queue.write_texture(
            white.as_image_copy(),
            &[255; 4],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4),
                rows_per_image: None,
            },
            wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
        );
        let white_group = texture_group(
            device,
            &texture_layout,
            &sampler,
            &white.create_view(&Default::default()),
            None,
        );
        let mesh_buffers = [wgpu::VertexBufferLayout {
            array_stride: size_of::<Vertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![
                0 => Sint16x2, 1 => Snorm16x2, 2 => Float32
            ],
        }];
        let map_pipeline = pipeline(
            device,
            &PipelineOptions {
                shader: ground_shader!("map"),
                fragment: "fragment",
                layouts: &[&globals_layout, &places_layout],
                buffers: &mesh_buffers,
                strip: false,
                samples: SAMPLES,
                format: SCENE_FORMAT,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                depth: Some(Depth::Ignore),
            },
        );
        let building_pipeline = pipeline(
            device,
            &PipelineOptions {
                shader: ground_shader!("building"),
                fragment: "fragment",
                layouts: &[&globals_layout, &places_layout],
                buffers: &mesh_buffers,
                strip: false,
                samples: SAMPLES,
                format: SCENE_FORMAT,
                blend: None,
                depth: Some(Depth::Solid),
            },
        );
        let image_pipeline = pipeline(
            device,
            &PipelineOptions {
                shader: ground_shader!("image"),
                fragment: "fragment",
                layouts: &[&globals_layout, &texture_layout],
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: size_of::<GpuImagePlace>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &wgpu::vertex_attr_array![
                        0 => Float32x2, 1 => Float32x2, 2 => Float32x2, 3 => Float32x2,
                        4 => Float32x4, 5 => Float32x4
                    ],
                }],
                strip: false,
                samples: SAMPLES,
                format: SCENE_FORMAT,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                depth: Some(Depth::Ignore),
            },
        );
        let route_pipeline = pipeline(
            device,
            &PipelineOptions {
                shader: wgpu::include_wgsl!("shaders/route.wgsl"),
                fragment: "fragment",
                layouts: &[&globals_layout],
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: size_of::<RouteVertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x2, 1 => Unorm8x4],
                }],
                strip: false,
                samples: SAMPLES,
                format: SCENE_FORMAT,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                depth: Some(Depth::Ignore),
            },
        );
        let glyph_pipeline = pipeline(
            device,
            &PipelineOptions {
                shader: wgpu::include_wgsl!("shaders/glyph.wgsl"),
                fragment: "fragment",
                layouts: &[&globals_layout, &texture_layout],
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: size_of::<Instance>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &wgpu::vertex_attr_array![
                        0 => Float32x2, 1 => Float32x2, 2 => Float32x2, 3 => Float32x2,
                        4 => Float32x4, 5 => Float32x4, 6 => Float32x4, 7 => Float32x4
                    ],
                }],
                strip: true,
                samples: SAMPLES,
                format: SCENE_FORMAT,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                depth: Some(Depth::Ignore),
            },
        );
        let screen_pipeline = |fragment, layouts, format| {
            pipeline(
                device,
                &PipelineOptions {
                    shader: wgpu::include_wgsl!("shaders/screen.wgsl"),
                    fragment,
                    layouts,
                    buffers: &[],
                    strip: false,
                    samples: 1,
                    format,
                    blend: None,
                    depth: None,
                },
            )
        };
        let small = [&screen_layout, &texture_layout];
        let full = [&screen_layout, &compose_layout];

        let place_stride = (size_of::<GpuTilePlace>() as u32)
            .next_multiple_of(device.limits().min_uniform_buffer_offset_alignment);
        Self {
            linear_target: format.is_srgb(),
            shrink_pipeline: screen_pipeline("shrink", &small, SCENE_FORMAT),
            blur_across_pipeline: screen_pipeline("blur_across", &small, SCENE_FORMAT),
            blur_down_pipeline: screen_pipeline("blur_down", &small, SCENE_FORMAT),
            compose_pipeline: screen_pipeline("compose", &full, format),
            sampler,
            texture_layout,
            compose_layout,
            globals,
            globals_group,
            places: Growing::new(device, wgpu::BufferUsages::UNIFORM),
            places_layout,
            places_group: None,
            place_stride,
            map_pipeline,
            meshes: HashMap::new(),
            commands: Vec::new(),
            image_pipeline,
            images: HashMap::new(),
            image_commands: Vec::new(),
            image_places: Growing::new(device, wgpu::BufferUsages::VERTEX),
            ground_commands: 0,
            below_shading: 0,
            white_group,
            building_pipeline,
            building_commands: Vec::new(),
            route_pipeline,
            routes: Growing::new(device, wgpu::BufferUsages::VERTEX),
            route_vertices: 0,
            atlas,
            atlas_group,
            atlas_generation: 0,
            atlas_seen: 0,
            glyph_pipeline,
            instances: Growing::new(device, wgpu::BufferUsages::VERTEX),
            instance_count: 0,
            screen,
            screen_group,
            targets: None,
            has_panels: false,
            background: wgpu::Color::BLACK,
            frame: 0,
        }
    }

    /// Uploads whatever is new in `frame`.
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        frame: &Frame,
        area: Area,
        panels: &[GlassPanel],
    ) {
        self.frame += 1;
        let pixels = area.pixels();
        if self.targets.as_ref().is_none_or(|t| t.size != pixels) {
            self.targets = Some(self.create_targets(device, pixels));
        }
        let colors = &frame.theme.colors;
        // Around the globe is the sky; on the flat map, unloaded places show bare land.
        let clear = if frame.projection.globe > 0.0 {
            colors.sky
        } else {
            colors.land
        };
        let [r, g, b] = clear.0.map(f64::from);
        self.background = wgpu::Color { r, g, b, a: 1.0 };

        self.prepare_globals(queue, frame, area);
        self.prepare_tiles(device, queue, frame);
        self.prepare_atlas(queue, frame);
        self.route_vertices = frame.routes.len() as u32;
        self.routes
            .write(device, queue, bytemuck::cast_slice(&frame.routes));
        self.instance_count = frame.instances.len() as u32;
        self.instances
            .write(device, queue, bytemuck::cast_slice(&frame.instances));
        self.prepare_screen(queue, frame, area, panels);
    }

    fn prepare_globals(&self, queue: &wgpu::Queue, frame: &Frame, area: Area) {
        let mut globals = Globals::zeroed();
        globals.viewport = [area.width, area.height];
        globals.scale = area.scale;
        let projection = &frame.projection;
        globals.globe = projection.globe as f32;
        globals.matrix = projection.clip_from_frame().as_mat4().to_cols_array_2d();
        let [east, south, up] = projection
            .basis()
            .map(|row| row.as_vec3().extend(0.0).into());
        (globals.east, globals.south, globals.up) = (east, south, up);
        globals.eye = projection
            .eye
            .as_vec3()
            .extend(projection.radius as f32)
            .into();
        let colors = &frame.theme.colors;
        globals.roof = colors.building.with_alpha(1.0);
        // Walls are the roof in shadow.
        let shadow = if frame.theme.dark { 0.7 } else { 0.9 };
        globals.wall = colors
            .building
            .with_alpha(1.0)
            .map(|channel| channel * shadow);
        globals.wall[3] = 1.0;
        globals.raise = frame.raise;
        debug_assert!(frame.paints.len() <= MAX_PAINTS);
        for (slot, (_, paint)) in globals.paints.iter_mut().zip(&frame.paints) {
            *slot = GpuPaint {
                color: paint.color,
                width: paint.width,
                dash: paint.dash,
                padding: [0.0; 2],
            };
        }
        queue.write_buffer(&self.globals, 0, bytemuck::bytes_of(&globals));
    }

    fn prepare_tiles(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, frame: &Frame) {
        let projection = &frame.projection;
        let stride = self.place_stride as usize;
        let mut places = vec![0; stride * frame.tiles.len().max(1)];
        for (tile, bytes) in frame.tiles.iter().zip(places.chunks_mut(stride)) {
            let place = GpuTilePlace::new(tile.tile, tile.clip, projection);
            bytes[..size_of::<GpuTilePlace>()].copy_from_slice(bytemuck::bytes_of(&place));
        }

        // The land of the globe, imagery and hill shading are all pictures over tiles.
        let mut image_places = Vec::new();
        self.image_commands.clear();
        let commands = &mut self.image_commands;
        let mut add = |place: GpuImagePlace, image| {
            commands.push(ImageCommand {
                image,
                vertices: place.vertices(),
            });
            image_places.push(place);
        };
        let globe_land = if projection.globe > 0.0 {
            frame.tiles.len()
        } else {
            0
        };
        let caps = if projection.globe > 0.0 { 4 } else { 0 };
        self.ground_commands = caps + globe_land + frame.images.len();
        let colors = &frame.theme.colors;
        if caps > 0 {
            // The sea around the North Pole and the ice of Antarctica, on the world in view
            // and the one beside it.
            let wrap = projection.centre.x.floor() as i32;
            let side = if projection.centre.x.fract() < 0.5 {
                -1
            } else {
                1
            };
            for wrap in [wrap, wrap + side] {
                add(
                    GpuImagePlace::cap(wrap, 1.0, colors.water.with_alpha(1.0), projection),
                    None,
                );
                add(
                    GpuImagePlace::cap(wrap, -1.0, colors.ice.with_alpha(1.0), projection),
                    None,
                );
            }
        }
        if globe_land > 0 {
            let land = colors.land.with_alpha(1.0);
            for tile in &frame.tiles {
                add(
                    GpuImagePlace::new(tile.tile, tile.clip, land, projection),
                    None,
                );
            }
        }
        for image in &frame.images {
            let place = GpuImagePlace::new(image.tile, image.clip, [1.0; 4], projection);
            add(place, Some(image.data.id));
        }
        let shade = [1.0, 1.0, 1.0, frame.shade_opacity];
        for image in &frame.shades {
            let place = GpuImagePlace::new(image.tile, image.clip, shade, projection);
            add(place, Some(image.data.id));
        }
        self.image_places
            .write(device, queue, bytemuck::cast_slice(&image_places));
        for image in frame.images.iter().chain(&frame.shades) {
            let data = &image.data;
            if !self.images.contains_key(&data.id) {
                let group = self.upload_image(device, queue, data);
                self.images.insert(data.id, GpuImage { group, used: 0 });
            }
            if let Some(uploaded) = self.images.get_mut(&data.id) {
                uploaded.used = self.frame;
            }
        }
        for tile in &frame.tiles {
            let mesh = &tile.data.mesh;
            let frame = self.frame;
            self.meshes
                .entry(mesh.id)
                .or_insert_with(|| GpuMesh::new(device, mesh))
                .used = frame;
        }
        if self.places.write(device, queue, &places) || self.places_group.is_none() {
            let binding = wgpu::BufferBinding {
                buffer: &self.places.buffer,
                offset: 0,
                size: wgpu::BufferSize::new(size_of::<GpuTilePlace>() as u64),
            };
            self.places_group = Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("rhumb tile places"),
                layout: &self.places_layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(binding),
                }],
            }));
        }
        let oldest = self.frame.saturating_sub(TILE_LIFETIME);
        self.meshes.retain(|_, mesh| mesh.used >= oldest);
        self.images.retain(|_, image| image.used >= oldest);

        self.commands.clear();
        self.below_shading = 0;
        for (paint, (kind, _)) in frame.paints.iter().take(MAX_PAINTS).enumerate() {
            for (index, tile) in frame.tiles.iter().enumerate() {
                let indices = tile.data.mesh.range(*kind);
                if !indices.is_empty() {
                    self.commands.push(DrawCommand {
                        mesh: tile.data.mesh.id,
                        place: index as u32 * self.place_stride,
                        paint: paint as u32,
                        indices,
                    });
                }
            }
            // Hills are shaded above areas and water, and below roads and names.
            if *kind == Kind::Water {
                self.below_shading = self.commands.len();
            }
        }
        self.building_commands.clear();
        if frame.raise > 0.0 {
            for (index, tile) in frame.tiles.iter().enumerate() {
                for kind in [Kind::Building, Kind::BuildingWall] {
                    let indices = tile.data.mesh.range(kind);
                    if !indices.is_empty() {
                        self.building_commands.push(DrawCommand {
                            mesh: tile.data.mesh.id,
                            place: index as u32 * self.place_stride,
                            paint: 0,
                            indices,
                        });
                    }
                }
            }
        }
    }

    fn upload_image(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        image: &crate::map::ImageTile,
    ) -> wgpu::BindGroup {
        let size = (image.width.max(1), image.height.max(1));
        // The colours are drawn as they are stored, like those of the styles.
        let picture = device.create_texture(&texture(
            "rhumb image",
            size,
            1,
            wgpu::TextureFormat::Rgba8Unorm,
            wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        ));
        if !image.pixels.is_empty() {
            queue.write_texture(
                picture.as_image_copy(),
                &image.pixels,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(image.width * 4),
                    rows_per_image: None,
                },
                wgpu::Extent3d {
                    width: image.width,
                    height: image.height,
                    depth_or_array_layers: 1,
                },
            );
        }
        let view = picture.create_view(&Default::default());
        texture_group(device, &self.texture_layout, &self.sampler, &view, None)
    }

    fn prepare_atlas(&mut self, queue: &wgpu::Queue, frame: &Frame) {
        let atlas = frame.atlas.lock();
        if atlas.generation() != self.atlas_generation {
            self.atlas_generation = atlas.generation();
            self.atlas_seen = 0;
        }
        let written = atlas.written_since(self.atlas_seen);
        for slot in written {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &self.atlas,
                    mip_level: 0,
                    origin: wgpu::Origin3d {
                        x: slot.x,
                        y: slot.y,
                        z: 0,
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                &atlas.copy_out(*slot),
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(slot.width),
                    rows_per_image: None,
                },
                wgpu::Extent3d {
                    width: slot.width,
                    height: slot.height,
                    depth_or_array_layers: 1,
                },
            );
        }
        self.atlas_seen += written.len();
    }

    fn prepare_screen(
        &mut self,
        queue: &wgpu::Queue,
        frame: &Frame,
        area: Area,
        panels: &[GlassPanel],
    ) {
        let theme = &frame.theme;
        let mut screen = Screen::zeroed();
        screen.viewport = [area.width, area.height];
        screen.scale = area.scale;
        screen.count = panels.len().min(MAX_PANELS) as u32;
        screen.tint = theme.colors.panel.with_alpha(theme.panel_opacity);
        screen.edge = theme
            .colors
            .panel_edge
            .with_alpha(if theme.dark { 0.12 } else { 0.65 });
        screen.shadow = if theme.dark { 0.34 } else { 0.13 };
        screen.linear_target = u32::from(self.linear_target);
        for (slot, panel) in screen.panels.iter_mut().zip(panels) {
            slot.bounds = [panel.x, panel.y, panel.width, panel.height];
            slot.radius = panel.radius.min(panel.width / 2.0).min(panel.height / 2.0);
        }
        self.has_panels = screen.count > 0;
        queue.write_buffer(&self.screen, 0, bytemuck::bytes_of(&screen));
    }

    /// Draws the prepared frame.
    ///
    /// `position` is the top-left corner of the map on the target and `clip` the part of the
    /// target that may be changed, both in physical pixels.
    pub fn render(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        position: (f32, f32),
        clip: (u32, u32, u32, u32),
    ) {
        let (Some(targets), Some(places)) = (&self.targets, &self.places_group) else {
            return;
        };
        {
            let mut pass = begin(
                encoder,
                &targets.multisampled,
                Some(&targets.scene),
                wgpu::LoadOp::Clear(self.background),
                Some(&targets.depth),
            );
            pass.set_bind_group(0, &self.globals_group, &[]);
            let (ground, shading) = self.image_commands.split_at(self.ground_commands);
            self.draw_images(&mut pass, ground, 0);
            let (below, above) = self.commands.split_at(self.below_shading);
            self.draw_meshes(&mut pass, &self.map_pipeline, places, below);
            self.draw_images(&mut pass, shading, self.ground_commands as u32);
            self.draw_meshes(&mut pass, &self.map_pipeline, places, above);
            self.draw_meshes(
                &mut pass,
                &self.building_pipeline,
                places,
                &self.building_commands,
            );
            if self.route_vertices > 0 {
                pass.set_pipeline(&self.route_pipeline);
                pass.set_vertex_buffer(0, self.routes.buffer.slice(..));
                pass.draw(0..self.route_vertices, 0..1);
            }
            if self.instance_count > 0 {
                pass.set_pipeline(&self.glyph_pipeline);
                pass.set_bind_group(1, &self.atlas_group, &[]);
                pass.set_vertex_buffer(0, self.instances.buffer.slice(..));
                pass.draw(0..4, 0..self.instance_count);
            }
        }

        let [(small_a, group_a), (small_b, group_b)] = &targets.small;
        if self.has_panels {
            let steps = [
                (&self.shrink_pipeline, &targets.scene_group, small_a),
                (&self.blur_across_pipeline, group_a, small_b),
                (&self.blur_down_pipeline, group_b, small_a),
                (&self.blur_across_pipeline, group_a, small_b),
                (&self.blur_down_pipeline, group_b, small_a),
            ];
            for (pipeline, source, view) in steps {
                let mut pass = begin(encoder, view, None, wgpu::LoadOp::Load, None);
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, &self.screen_group, &[]);
                pass.set_bind_group(1, source, &[]);
                pass.draw(0..3, 0..1);
            }
        }

        let mut pass = begin(encoder, target, None, wgpu::LoadOp::Load, None);
        let (width, height) = targets.size;
        pass.set_viewport(
            position.0,
            position.1,
            width as f32,
            height as f32,
            0.0,
            1.0,
        );
        pass.set_scissor_rect(clip.0, clip.1, clip.2, clip.3);
        pass.set_pipeline(&self.compose_pipeline);
        pass.set_bind_group(0, &self.screen_group, &[]);
        pass.set_bind_group(1, &targets.compose_group, &[]);
        pass.draw(0..3, 0..1);
    }

    /// Draws pictures over tiles; the first command is instance `first`.
    fn draw_images(&self, pass: &mut wgpu::RenderPass<'_>, commands: &[ImageCommand], first: u32) {
        if commands.is_empty() {
            return;
        }
        pass.set_pipeline(&self.image_pipeline);
        pass.set_vertex_buffer(0, self.image_places.buffer.slice(..));
        for (index, command) in (first..).zip(commands) {
            let group = match command.image {
                Some(id) => match self.images.get(&id) {
                    Some(image) => &image.group,
                    None => continue,
                },
                None => &self.white_group,
            };
            pass.set_bind_group(1, group, &[]);
            pass.draw(0..command.vertices, index..index + 1);
        }
    }

    fn draw_meshes(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        pipeline: &wgpu::RenderPipeline,
        places: &wgpu::BindGroup,
        commands: &[DrawCommand],
    ) {
        if commands.is_empty() {
            return;
        }
        pass.set_pipeline(pipeline);
        let mut bound = None;
        for command in commands {
            let Some(mesh) = self.meshes.get(&command.mesh) else {
                continue;
            };
            if bound != Some(command.place) {
                pass.set_bind_group(1, places, &[command.place]);
                pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                pass.set_index_buffer(mesh.indices.slice(..), wgpu::IndexFormat::Uint32);
                bound = Some(command.place);
            }
            pass.draw_indexed(command.indices.clone(), 0, command.paint..command.paint + 1);
        }
    }

    fn create_targets(&self, device: &wgpu::Device, size: (u32, u32)) -> Targets {
        let view = |label, size, samples, usage| {
            device
                .create_texture(&texture(label, size, samples, SCENE_FORMAT, usage))
                .create_view(&Default::default())
        };
        let drawn = wgpu::TextureUsages::RENDER_ATTACHMENT;
        let sampled = drawn | wgpu::TextureUsages::TEXTURE_BINDING;
        let group =
            |view: &_| texture_group(device, &self.texture_layout, &self.sampler, view, None);

        let scene = view("rhumb scene", size, 1, sampled);
        let small_size = (size.0.div_ceil(BLUR_SHRINK), size.1.div_ceil(BLUR_SHRINK));
        let small = || {
            let view = view("rhumb blur", small_size, 1, sampled);
            let group = group(&view);
            (view, group)
        };
        let small = [small(), small()];
        let depth = device
            .create_texture(&texture("rhumb depth", size, SAMPLES, DEPTH_FORMAT, drawn))
            .create_view(&Default::default());
        Targets {
            size,
            depth,
            multisampled: view("rhumb multisampled", size, SAMPLES, drawn),
            compose_group: texture_group(
                device,
                &self.compose_layout,
                &self.sampler,
                &scene,
                Some(&small[0].0),
            ),
            scene_group: group(&scene),
            scene,
            small,
        }
    }
}

impl GpuMesh {
    fn new(device: &wgpu::Device, mesh: &TileMesh) -> Self {
        let buffer = |label, contents: &[u8], usage| {
            // Empty tiles still need buffers, and those may not be empty.
            let contents = if contents.is_empty() {
                &[0; 16]
            } else {
                contents
            };
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents,
                usage,
            })
        };
        Self {
            vertices: buffer(
                "rhumb vertices",
                bytemuck::cast_slice(&mesh.vertices),
                wgpu::BufferUsages::VERTEX,
            ),
            indices: buffer(
                "rhumb indices",
                bytemuck::cast_slice(&mesh.indices),
                wgpu::BufferUsages::INDEX,
            ),
            used: 0,
        }
    }
}

fn begin<'a>(
    encoder: &'a mut wgpu::CommandEncoder,
    view: &wgpu::TextureView,
    resolve_target: Option<&wgpu::TextureView>,
    load: wgpu::LoadOp<wgpu::Color>,
    depth: Option<&wgpu::TextureView>,
) -> wgpu::RenderPass<'a> {
    let store = if resolve_target.is_some() {
        wgpu::StoreOp::Discard
    } else {
        wgpu::StoreOp::Store
    };
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("rhumb"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target,
            ops: wgpu::Operations { load, store },
        })],
        depth_stencil_attachment: depth.map(|view| wgpu::RenderPassDepthStencilAttachment {
            view,
            depth_ops: Some(wgpu::Operations {
                load: wgpu::LoadOp::Clear(1.0),
                store: wgpu::StoreOp::Discard,
            }),
            stencil_ops: None,
        }),
        timestamp_writes: None,
        occlusion_query_set: None,
    })
}

fn texture(
    label: &'static str,
    (width, height): (u32, u32),
    sample_count: u32,
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
) -> wgpu::TextureDescriptor<'static> {
    wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    }
}

/// Binds a texture and the sampler, and a second texture if the layout has one.
fn texture_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    sampler: &wgpu::Sampler,
    view: &wgpu::TextureView,
    second: Option<&wgpu::TextureView>,
) -> wgpu::BindGroup {
    let texture = |binding, view| wgpu::BindGroupEntry {
        binding,
        resource: wgpu::BindingResource::TextureView(view),
    };
    let mut entries = vec![
        texture(0, view),
        wgpu::BindGroupEntry {
            binding: 1,
            resource: wgpu::BindingResource::Sampler(sampler),
        },
    ];
    entries.extend(second.map(|view| texture(2, view)));
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("rhumb texture"),
        layout,
        entries: &entries,
    })
}

/// How a pipeline uses the depth of what is already drawn.
#[derive(Debug, Clone, Copy)]
enum Depth {
    /// Drawn in order, over everything before.
    Ignore,
    /// Hides what is behind and is hidden by what is in front, like solid things.
    Solid,
}

struct PipelineOptions<'a> {
    shader: wgpu::ShaderModuleDescriptor<'a>,
    fragment: &'a str,
    layouts: &'a [&'a wgpu::BindGroupLayout],
    buffers: &'a [wgpu::VertexBufferLayout<'a>],
    strip: bool,
    samples: u32,
    format: wgpu::TextureFormat,
    blend: Option<wgpu::BlendState>,
    /// For pipelines that draw into a pass with depth.
    depth: Option<Depth>,
}

fn pipeline(device: &wgpu::Device, options: &PipelineOptions) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(options.shader.clone());
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("rhumb"),
        bind_group_layouts: options.layouts,
        push_constant_ranges: &[],
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(options.fragment),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vertex"),
            compilation_options: Default::default(),
            buffers: options.buffers,
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some(options.fragment),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: options.format,
                blend: options.blend,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: wgpu::PrimitiveState {
            topology: if options.strip {
                wgpu::PrimitiveTopology::TriangleStrip
            } else {
                wgpu::PrimitiveTopology::TriangleList
            },
            ..Default::default()
        },
        depth_stencil: options.depth.map(|depth| wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: matches!(depth, Depth::Solid),
            depth_compare: match depth {
                Depth::Ignore => wgpu::CompareFunction::Always,
                Depth::Solid => wgpu::CompareFunction::Less,
            },
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: wgpu::MultisampleState {
            count: options.samples,
            ..Default::default()
        },
        multiview: None,
        cache: None,
    })
}
