@group(1) @binding(0) var<uniform> tile: Tile;

struct Varying {
    @builtin(position) position: vec4<f32>,
    @location(0) local: vec2<f32>,
    @location(1) distance: f32,
    @location(2) @interpolate(flat) paint: u32,
    @location(3) facing: f32,
}

@vertex
fn vertex(
    @location(0) position: vec2<i32>,
    @location(1) normal: vec2<f32>,
    @location(2) distance: f32,
    @builtin(instance_index) paint: u32,
) -> Varying {
    let grow = normal * globals.paints[paint].width * 0.5 / tile.extent;
    let local = vec2<f32>(position) / 8192.0 + grow;
    let at = place(tile.origin, tile.extent, tile.world, tile.world_size, local, 0.0);
    var out: Varying;
    out.position = to_clip(at.xyz);
    out.local = local;
    out.distance = distance * tile.extent;
    out.paint = paint;
    out.facing = at.w;
    return out;
}

@fragment
fn fragment(in: Varying) -> @location(0) vec4<f32> {
    // Neighbouring tiles overlap by a hair, so no gap can show between them.
    let seam = 0.6 / (tile.extent * globals.scale);
    if in.facing < 0.0 || any(in.local < tile.clip.xy - seam) || any(in.local > tile.clip.zw + seam) {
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
