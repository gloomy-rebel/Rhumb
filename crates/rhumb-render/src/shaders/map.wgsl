struct Paint {
    color: vec4<f32>,
    width: f32,
    dash: f32,
}

struct Globals {
    viewport: vec2<f32>,
    scale: f32,
    paints: array<Paint, 128>,
}

struct Tile {
    right: vec2<f32>,
    down: vec2<f32>,
    origin: vec2<f32>,
    size: f32,
    clip: vec4<f32>,
}

@group(0) @binding(0) var<uniform> globals: Globals;
@group(1) @binding(0) var<uniform> tile: Tile;

struct Varying {
    @builtin(position) position: vec4<f32>,
    @location(0) local: vec2<f32>,
    @location(1) distance: f32,
    @location(2) @interpolate(flat) paint: u32,
}

@vertex
fn vertex(
    @location(0) position: vec2<i32>,
    @location(1) normal: vec2<f32>,
    @location(2) distance: f32,
    @builtin(instance_index) paint: u32,
) -> Varying {
    let grow = normal * globals.paints[paint].width * 0.5 / tile.size;
    let local = vec2<f32>(position) / 8192.0 + grow;
    let at = tile.origin + tile.right * local.x + tile.down * local.y;
    var out: Varying;
    out.position = vec4(at / globals.viewport * vec2(2.0, -2.0) + vec2(-1.0, 1.0), 0.0, 1.0);
    out.local = local;
    out.distance = distance * tile.size;
    out.paint = paint;
    return out;
}

@fragment
fn fragment(in: Varying) -> @location(0) vec4<f32> {
    // Neighbouring tiles overlap by a hair, so no gap can show between them.
    let seam = 0.6 / (tile.size * globals.scale);
    if any(in.local < tile.clip.xy - seam) || any(in.local > tile.clip.zw + seam) {
        discard;
    }
    let paint = globals.paints[in.paint];
    var color = paint.color;
    if paint.dash > 0.0 {
        let phase = abs(fract(in.distance / (2.0 * paint.dash)) - 0.5) * 2.0 * paint.dash;
        color.a *= clamp((phase - paint.dash * 0.5) * globals.scale + 0.5, 0.0, 1.0);
    }
    return color;
}
