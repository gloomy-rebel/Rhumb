struct Globals {
    viewport: vec2<f32>,
    scale: f32,
}

@group(0) @binding(0) var<uniform> globals: Globals;

struct Varying {
    @builtin(position) position: vec4<f32>,
    @location(0) color: vec4<f32>,
}

@vertex
fn vertex(@location(0) at: vec2<f32>, @location(1) color: vec4<f32>) -> Varying {
    let position = at / globals.viewport * vec2(2.0, -2.0) + vec2(-1.0, 1.0);
    return Varying(vec4(position, 0.0, 1.0), color);
}

@fragment
fn fragment(in: Varying) -> @location(0) vec4<f32> {
    return in.color;
}
