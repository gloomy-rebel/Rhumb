// Blurs the finished map and lays it under floating glass panels.

struct Panel {
    // Left, top, width and height in logical pixels.
    bounds: vec4<f32>,
    radius: f32,
}

struct Screen {
    viewport: vec2<f32>,
    scale: f32,
    count: u32,
    tint: vec4<f32>,
    edge: vec4<f32>,
    shadow: f32,
    linear_target: u32,
    panels: array<Panel, 16>,
}

@group(0) @binding(0) var<uniform> screen: Screen;
@group(1) @binding(0) var source: texture_2d<f32>;
@group(1) @binding(1) var source_sampler: sampler;
// Only bound while composing. The app's GPU device allows no more than two groups.
@group(1) @binding(2) var blurred: texture_2d<f32>;

struct Varying {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex
fn vertex(@builtin(vertex_index) index: u32) -> Varying {
    let uv = vec2(f32((index << 1u) & 2u), f32(index & 2u));
    return Varying(vec4(uv * vec2(2.0, -2.0) + vec2(-1.0, 1.0), 0.0, 1.0), uv);
}

@fragment
fn shrink(in: Varying) -> @location(0) vec4<f32> {
    let texel = 1.0 / vec2<f32>(textureDimensions(source));
    var color = textureSample(source, source_sampler, in.uv + texel * vec2(-1.0, -1.0));
    color += textureSample(source, source_sampler, in.uv + texel * vec2(1.0, -1.0));
    color += textureSample(source, source_sampler, in.uv + texel * vec2(-1.0, 1.0));
    color += textureSample(source, source_sampler, in.uv + texel * vec2(1.0, 1.0));
    return color * 0.25;
}

fn blur(uv: vec2<f32>, direction: vec2<f32>) -> vec4<f32> {
    let texel = direction / vec2<f32>(textureDimensions(source));
    var color = textureSample(source, source_sampler, uv) * 0.08078;
    // A Gaussian with a standard deviation of five texels.
    var weights = array<f32, 6>(0.15375, 0.12613, 0.08832, 0.05278, 0.02692, 0.01172);
    for (var i = 0; i < 6; i++) {
        // Between two texels, so that one sample reads both.
        let step = texel * (f32(i) * 2.0 + 1.5);
        color += textureSample(source, source_sampler, uv + step) * weights[i];
        color += textureSample(source, source_sampler, uv - step) * weights[i];
    }
    return color;
}

@fragment
fn blur_across(in: Varying) -> @location(0) vec4<f32> {
    return blur(in.uv, vec2(1.0, 0.0));
}

@fragment
fn blur_down(in: Varying) -> @location(0) vec4<f32> {
    return blur(in.uv, vec2(0.0, 1.0));
}

fn distance_to(panel: Panel, at: vec2<f32>) -> f32 {
    let half_size = panel.bounds.zw * 0.5;
    let corner = abs(at - panel.bounds.xy - half_size) - half_size + panel.radius;
    return length(max(corner, vec2(0.0))) + min(max(corner.x, corner.y), 0.0) - panel.radius;
}

@fragment
fn compose(in: Varying) -> @location(0) vec4<f32> {
    var color = textureSample(source, source_sampler, in.uv).rgb;
    let soft = textureSample(blurred, source_sampler, in.uv).rgb;
    let at = in.uv * screen.viewport;

    for (var i = 0u; i < screen.count; i++) {
        let panel = screen.panels[i];
        let shade = distance_to(panel, at - vec2(0.0, 5.0));
        let contact = distance_to(panel, at - vec2(0.0, 1.0));
        color *= 1.0 - screen.shadow * pow(clamp(1.0 - shade / 22.0, 0.0, 1.0), 2.0);
        color *= 1.0 - screen.shadow * 0.6 * clamp(1.0 - contact / 2.5, 0.0, 1.0);
    }
    for (var i = 0u; i < screen.count; i++) {
        let distance = distance_to(screen.panels[i], at);
        let inside = clamp(0.5 - distance * screen.scale, 0.0, 1.0);
        let rim = inside * clamp((distance + 1.0) * screen.scale + 0.5, 0.0, 1.0);
        // A little extra saturation keeps the blurred map lively under the tint.
        let grey = dot(soft, vec3(0.299, 0.587, 0.114));
        let vivid = clamp(mix(vec3(grey), soft, 1.5), vec3(0.0), vec3(1.0));
        let glass = mix(vivid, screen.tint.rgb, screen.tint.a);
        color = mix(color, glass, inside);
        color = mix(color, screen.edge.rgb, rim * screen.edge.a);
    }

    if screen.linear_target == 1u {
        let low = color / 12.92;
        let high = pow((color + 0.055) / 1.055, vec3(2.4));
        color = select(high, low, color <= vec3(0.04045));
    }
    return vec4(color, 1.0);
}
