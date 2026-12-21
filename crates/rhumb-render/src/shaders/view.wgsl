// Shared by the shaders that draw the ground: the uniforms of a frame and how points of a
// tile are placed in the view, on the flat map or on the globe. It is put in front of each
// of those shaders when they are built.

struct Paint {
    color: vec4<f32>,
    width: f32,
    dash: f32,
}

struct Globals {
    viewport: vec2<f32>,
    scale: f32,
    // How much the world is a globe, from 0 to 1.
    globe: f32,
    // From the frame (east, south and up from the centre of the view) to clip space.
    matrix: mat4x4<f32>,
    // Turn a direction from the centre of the earth into the frame's axes.
    east: vec4<f32>,
    south: vec4<f32>,
    up: vec4<f32>,
    // The camera in the frame, and the radius of the globe.
    eye: vec4<f32>,
    roof: vec4<f32>,
    wall: vec4<f32>,
    // How far buildings are raised, from 0 to 1.
    raise: f32,
    paints: array<Paint, 128>,
}

@group(0) @binding(0) var<uniform> globals: Globals;

const PI: f32 = 3.14159265358979;

// A point of a tile, `height` pixels above the ground, in the frame. The fourth value is
// negative where the globe faces away from the camera.
fn place(
    origin: vec2<f32>,
    extent: f32,
    world: vec2<f32>,
    world_size: f32,
    local: vec2<f32>,
    height: f32,
) -> vec4<f32> {
    let flat = vec3(origin + local * extent, height);
    if globals.globe <= 0.0 {
        return vec4(flat, 1.0);
    }
    let w = world + local * world_size;
    let lon = (w.x - 0.5) * 2.0 * PI;
    let lat = 2.0 * atan(exp((0.5 - w.y) * 2.0 * PI)) - 0.5 * PI;
    return on_globe(flat, lon, lat, height);
}

// Mixes a point on the flat map with the point at `lon` and `lat` (in radians) on the globe.
fn on_globe(flat: vec3<f32>, lon: f32, lat: f32, height: f32) -> vec4<f32> {
    let direction = vec3(cos(lat) * cos(lon), cos(lat) * sin(lon), sin(lat));
    let normal = vec3(
        dot(globals.east.xyz, direction),
        dot(globals.south.xyz, direction),
        dot(globals.up.xyz, direction),
    );
    let radius = globals.eye.w;
    let round = normal * (radius + height) - vec3(0.0, 0.0, radius);
    let facing = dot(normal, globals.eye.xyz - round);
    return vec4(mix(flat, round, globals.globe), facing);
}

fn to_clip(position: vec3<f32>) -> vec4<f32> {
    return globals.matrix * vec4(position, 1.0);
}

struct Tile {
    // Top-left corner on the flat map, in pixels from the centre of the view.
    origin: vec2<f32>,
    // Top-left corner in world coordinates.
    world: vec2<f32>,
    // Edge length in pixels on the flat map, and in world units.
    extent: f32,
    world_size: f32,
    // Pixels per metre, for heights.
    metres: f32,
    clip: vec4<f32>,
}
