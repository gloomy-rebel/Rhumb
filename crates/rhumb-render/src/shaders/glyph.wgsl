struct Globals {
    viewport: vec2<f32>,
    scale: f32,
}

@group(0) @binding(0) var<uniform> globals: Globals;
@group(1) @binding(0) var atlas: texture_2d<f32>;
@group(1) @binding(1) var atlas_sampler: sampler;

// How far distances reach, in atlas pixels.
const SPREAD: f32 = 6.0;

struct Instance {
    @location(0) centre: vec2<f32>,
    @location(1) axis: vec2<f32>,
    @location(2) offset: vec2<f32>,
    @location(3) size: vec2<f32>,
    @location(4) uv: vec4<f32>,
    @location(5) color: vec4<f32>,
    @location(6) border: vec4<f32>,
    // Growth or border width, pixels per atlas pixel, corner radius.
    @location(7) shape: vec4<f32>,
}

struct Varying {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) local: vec2<f32>,
    @location(2) @interpolate(flat) color: vec4<f32>,
    @location(3) @interpolate(flat) border: vec4<f32>,
    @location(4) @interpolate(flat) shape: vec4<f32>,
    @location(5) @interpolate(flat) half_size: vec2<f32>,
}

@vertex
fn vertex(@builtin(vertex_index) index: u32, in: Instance) -> Varying {
    let corner = vec2(f32(index & 1u), f32(index >> 1u));
    let flat = in.offset + corner * in.size;
    let at = in.centre + in.axis * flat.x + vec2(-in.axis.y, in.axis.x) * flat.y;
    var out: Varying;
    out.position = vec4(at / globals.viewport * vec2(2.0, -2.0) + vec2(-1.0, 1.0), 0.0, 1.0);
    out.uv = in.uv.xy + corner * in.uv.zw;
    out.local = (corner - 0.5) * in.size;
    out.color = in.color;
    out.border = in.border;
    out.shape = in.shape;
    out.half_size = in.size * 0.5 - 1.0;
    return out;
}

@fragment
fn fragment(in: Varying) -> @location(0) vec4<f32> {
    // Sampled before branching, as required for texture derivatives.
    let field = textureSample(atlas, atlas_sampler, in.uv).r;
    if in.shape.y > 0.0 {
        let inside = (field - 0.5) * 2.0 * SPREAD * in.shape.y + in.shape.x;
        let coverage = clamp(inside * globals.scale + 0.5, 0.0, 1.0);
        return vec4(in.color.rgb, in.color.a * coverage);
    }
    let radius = in.shape.z;
    let corner = abs(in.local) - in.half_size + radius;
    let distance = length(max(corner, vec2(0.0))) + min(max(corner.x, corner.y), 0.0) - radius;
    let coverage = clamp(0.5 - distance * globals.scale, 0.0, 1.0);
    let edge = clamp((distance + in.shape.x) * globals.scale + 0.5, 0.0, 1.0);
    let color = mix(in.color, in.border, edge);
    return vec4(color.rgb, color.a * coverage);
}
