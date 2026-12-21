@group(1) @binding(0) var<uniform> tile: Tile;

struct Varying {
    @builtin(position) position: vec4<f32>,
    @location(0) local: vec2<f32>,
    @location(1) color: vec4<f32>,
}

// Roofs are lit from above; walls are darker, the more they face away from the light in the
// north-west.
@vertex
fn vertex(
    @location(0) position: vec2<i32>,
    @location(1) normal: vec2<f32>,
    @location(2) height: f32,
) -> Varying {
    let local = vec2<f32>(position) / 8192.0;
    let lifted = height * tile.metres * globals.raise;
    let at = place(tile.origin, tile.extent, tile.world, tile.world_size, local, lifted);
    var color = globals.roof;
    if any(normal != vec2(0.0)) {
        // Normals point east and south, like the tile.
        let light = dot(normalize(normal), vec2(-0.6, -0.8));
        color = vec4(globals.wall.rgb * (0.88 + 0.12 * light), 1.0);
    }
    return Varying(to_clip(at.xyz), local, color);
}

@fragment
fn fragment(in: Varying) -> @location(0) vec4<f32> {
    if any(in.local < tile.clip.xy) || any(in.local > tile.clip.zw) {
        discard;
    }
    return in.color;
}
