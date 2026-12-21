struct Globals {
    viewport: vec2<f32>,
    scale: f32,
}

@group(0) @binding(0) var<uniform> globals: Globals;
@group(1) @binding(0) var picture: texture_2d<f32>;
@group(1) @binding(1) var blend: sampler;

struct Varying {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

// Four corners of the visible part of the tile, as a triangle strip.
@vertex
fn vertex(
    @builtin(vertex_index) index: u32,
    @location(0) right: vec2<f32>,
    @location(1) down: vec2<f32>,
    @location(2) origin: vec2<f32>,
    @location(3) clip: vec4<f32>,
) -> Varying {
    let corner = vec2(f32(index & 1u), f32(index >> 1u));
    let uv = mix(clip.xy, clip.zw, corner);
    let at = origin + right * uv.x + down * uv.y;
    let position = at / globals.viewport * vec2(2.0, -2.0) + vec2(-1.0, 1.0);
    return Varying(vec4(position, 0.0, 1.0), uv);
}

@fragment
fn fragment(in: Varying) -> @location(0) vec4<f32> {
    return vec4(textureSample(picture, blend, in.uv).rgb, 1.0);
}
