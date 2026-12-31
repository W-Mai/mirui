// Instanced solid-fill and inward-border rounded-rect shader.
// Consecutive axis-aligned fills and borders sharing a clip scissor
// coalesce into a single instanced triangle-strip draw call.

struct Viewport {
    // Window size in logical pixels.
    size: vec2<f32>,
    _pad: vec2<f32>,
};

@group(0) @binding(0) var<uniform> view: Viewport;

struct RectIn {
    // Top-left in logical pixels.
    @location(0) pos: vec2<f32>,
    // Width / height in logical pixels.
    @location(1) size: vec2<f32>,
    // Straight RGBA, premultiplied by hardware blend or fs_replace.
    @location(2) color: vec4<f32>,
    // .x = corner radius in logical pixels (0 = square).
    // .y = inward border stroke width in logical pixels (<= 0 = solid fill).
    // .zw = reserved.
    @location(3) radius_stroke: vec4<f32>,
};

struct VertexOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) local: vec2<f32>,
    @location(1) @interpolate(flat) size: vec2<f32>,
    @location(2) @interpolate(flat) color: vec4<f32>,
    @location(3) @interpolate(flat) radius_stroke: vec2<f32>,
};

@vertex
fn vs_main(in: RectIn, @builtin(vertex_index) idx: u32) -> VertexOut {
    // Triangle strip:
    //   idx 0: top-left      (0, 0)
    //   idx 1: top-right     (1, 0)
    //   idx 2: bottom-left   (0, 1)
    //   idx 3: bottom-right  (1, 1)
    let lx = f32(idx & 1u);
    let ly = f32((idx >> 1u) & 1u);
    let pixel = in.pos + in.size * vec2<f32>(lx, ly);

    // Flip Y: mirui uses screen-space (Y down), NDC is Y up.
    let ndc = vec2<f32>(
        (pixel.x / view.size.x) * 2.0 - 1.0,
        1.0 - (pixel.y / view.size.y) * 2.0,
    );

    var out: VertexOut;
    out.clip = vec4<f32>(ndc, 0.0, 1.0);
    out.local = vec2<f32>(lx, ly);
    out.size = in.size;
    out.color = in.color;
    out.radius_stroke = in.radius_stroke.xy;
    return out;
}

@fragment
fn fs_main(v: VertexOut) -> @location(0) vec4<f32> {
    let half_size = v.size * 0.5;
    let pixel_local = v.local * v.size;
    // Vector from rect centre to current pixel.
    let centre = pixel_local - half_size;
    // Clamp the requested radius so it never exceeds half the smaller side.
    let r = min(v.radius_stroke.x, min(half_size.x, half_size.y));
    // SDF for a rounded rectangle (inigo quilez style):
    //   |centre| - half + r, then collapse outside-corner distance.
    let q = abs(centre) - half_size + vec2<f32>(r);
    let dist = length(max(q, vec2<f32>(0.0, 0.0))) + min(max(q.x, q.y), 0.0) - r;

    let stroke_w = v.radius_stroke.y;
    var d: f32;
    if (stroke_w <= 0.0 || stroke_w * 2.0 >= min(v.size.x, v.size.y)) {
        d = dist;
    } else {
        d = abs(dist + stroke_w * 0.5) - stroke_w * 0.5;
    }

    // 1-physical-pixel anti-alias edge across arbitrary HiDPI scale factors.
    let aa = max(abs(dpdx(pixel_local.x)), 0.0001);
    let coverage = clamp(0.5 - d / aa, 0.0, 1.0);

    return vec4<f32>(v.color.rgb, v.color.a * coverage);
}

@fragment
fn fs_replace(v: VertexOut) -> @location(0) vec4<f32> {
    return vec4<f32>(v.color.rgb * v.color.a, v.color.a);
}
