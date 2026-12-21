@group(1) @binding(0) var picture: texture_2d<f32>;
@group(1) @binding(1) var blend: sampler;

// One picture laid over a tile, as a grid that can bend with the globe.
struct Instance {
    @location(0) origin: vec2<f32>,
    @location(1) world: vec2<f32>,
    // Edge length in pixels on the flat map, and in world units.
    @location(2) sizes: vec2<f32>,
    // Cells along each edge of the grid, and which pole it covers: 1 for the north, -1 for
    // the south, or 0 for a tile.
    @location(3) cells: vec2<f32>,
    @location(4) clip: vec4<f32>,
    @location(5) color: vec4<f32>,
}

const MAX_LATITUDE: f32 = 1.4844222297453324;

struct Varying {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) facing: f32,
    @location(2) color: vec4<f32>,
}

@vertex
fn vertex(@builtin(vertex_index) index: u32, instance: Instance) -> Varying {
    var corners = array(
        vec2(0.0, 0.0), vec2(1.0, 0.0), vec2(0.0, 1.0),
        vec2(0.0, 1.0), vec2(1.0, 0.0), vec2(1.0, 1.0),
    );
    let cells = max(u32(instance.cells.x), 1u);
    let cell = index / 6u;
    let grid = (vec2(f32(cell % cells), f32(cell / cells)) + corners[index % 6u]) / f32(cells);
    let uv = mix(instance.clip.xy, instance.clip.zw, grid);
    var at: vec4<f32>;
    let pole = instance.cells.y;
    if pole == 0.0 {
        at = place(instance.origin, instance.sizes.x, instance.world, instance.sizes.y, uv, 0.0);
    } else {
        // The flat map ends short of the poles, so the globe gets a cap there that shrinks
        // into the edge of the flat map.
        let edge = select(instance.sizes.x, 0.0, pole > 0.0);
        let flat = vec3(instance.origin + vec2(grid.x * instance.sizes.x, edge), 0.0);
        let lon = (instance.world.x + grid.x - 0.5) * 2.0 * PI;
        let lat = pole * mix(0.5 * PI, MAX_LATITUDE, grid.y);
        at = on_globe(flat, lon, lat, 0.0);
    }
    return Varying(to_clip(at.xyz), uv, at.w, instance.color);
}

@fragment
fn fragment(in: Varying) -> @location(0) vec4<f32> {
    let color = textureSample(picture, blend, in.uv) * in.color;
    if in.facing < 0.0 {
        discard;
    }
    return color;
}
