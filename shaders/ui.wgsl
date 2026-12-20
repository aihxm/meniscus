// One instanced pipeline draws a whole surface: shadows, glass, shapes, glyphs and icons, in order.

struct Material {
    tint: vec4f,    // rgb, opacity
    optics: vec4f,  // frost (pyramid level), bevel px, refraction px, dispersion
    light: vec4f,   // specular, fresnel, gloss, noise
    tone: vec4f,    // saturation, gain, inner shade, scatter
    body: vec4f,    // reflection, thickness px, far-side glow, liquid
}

struct Globals {
    size: vec2f,
    scale: f32,
    time: f32,
    xform: vec4f,     // anchor.xy, scale, opacity
    backdrop: vec4f,  // surface pixel to backdrop pixel offset, 1 / backdrop size
    light: vec4f,     // direction towards the light, pointer.xy
    misc: vec4f,      // pointer strength, reveal, liquid phase, text contrast
    materials: array<Material, 8>,
}

@group(0) @binding(0) var<uniform> g: Globals;
@group(0) @binding(1) var smp: sampler;
@group(0) @binding(2) var backdrop: texture_2d<f32>;
@group(0) @binding(3) var glyphs: texture_2d<f32>;
@group(0) @binding(4) var icons: texture_2d_array<f32>;

struct Instance {
    @location(0) rect: vec4f,
    @location(1) color: vec4f,
    @location(2) color2: vec4f,
    @location(3) params: vec4f,
    @location(4) uv: vec4f,
    @location(5) clip: vec4f,
    @location(6) info: vec4u,
}

struct VOut {
    @builtin(position) pos: vec4f,
    @location(0) local: vec2f,
    @location(1) @interpolate(flat) rect: vec4f,
    @location(2) @interpolate(flat) color: vec4f,
    @location(3) @interpolate(flat) color2: vec4f,
    @location(4) @interpolate(flat) params: vec4f,
    @location(5) @interpolate(flat) uv: vec4f,
    @location(6) @interpolate(flat) clip: vec4f,
    @location(7) @interpolate(flat) info: vec4u,
}

const KIND_SOLID: u32 = 0u;
const KIND_BORDER: u32 = 1u;
const KIND_SHADOW: u32 = 2u;
const KIND_GLYPH: u32 = 3u;
const KIND_ICON: u32 = 4u;
const KIND_GLASS: u32 = 5u;
const KIND_RING: u32 = 6u;
const KIND_BACKDROP: u32 = 7u;
const KIND_LINE: u32 = 8u;

@vertex
fn vs(@builtin(vertex_index) vi: u32, inst: Instance) -> VOut {
    let corner = vec2f(f32(vi & 1u), f32(vi >> 1u));
    let kind = inst.info.x;
    var grow = 1.0;
    if (kind == KIND_SHADOW) {
        grow = inst.params.y * 3.0 + 1.0;
    } else if (kind == KIND_SOLID) {
        grow = inst.params.y + 1.0;
    } else if (kind == KIND_GLYPH) {
        grow = 0.0;
    }
    let local = mix(inst.rect.xy - grow, inst.rect.xy + inst.rect.zw + grow, corner);
    let moved = (local - g.xform.xy) * g.xform.z + g.xform.xy;
    var out: VOut;
    out.pos = vec4f(moved / g.size * vec2f(2.0, -2.0) + vec2f(-1.0, 1.0), 0.0, 1.0);
    out.local = local;
    out.rect = inst.rect;
    out.color = inst.color;
    out.color2 = inst.color2;
    out.params = inst.params;
    out.uv = inst.uv;
    out.clip = inst.clip;
    out.info = inst.info;
    return out;
}

// Closed-form blurred box along one axis, good enough for rounded shadows.
fn shadow_mask(q: vec2f, half_size: vec2f, radius: f32, sigma: f32) -> f32 {
    let d = sd_corner(q, half_size, radius, 2.0);
    let x = d / max(sigma, 0.001);
    return 1.0 / (1.0 + exp(x * 1.75 + 0.2));
}

@fragment
fn fs(in: VOut) -> @location(0) vec4f {
    let p = in.local;
    let half_size = in.rect.zw * 0.5;
    let q = p - in.rect.xy - half_size;
    let radius = in.params.x;
    var c = vec4f(0.0);

    switch (in.info.x) {
        case 0u: {
            let d = sd_corner(q, half_size, radius, corner_exponent(half_size, radius));
            let soft = max(in.params.y, 0.5);
            let a = clamp(0.5 - d / (soft * 2.0), 0.0, 1.0);
            let axis = select((p.y - in.rect.y) / in.rect.w, (p.x - in.rect.x) / in.rect.z, in.params.z > 0.5);
            let col = mix(in.color, in.color2, clamp(axis, 0.0, 1.0));
            c = vec4f(col.rgb, 1.0) * col.a * a;
        }
        case 1u: {
            let d = sd_corner(q, half_size, radius, corner_exponent(half_size, radius));
            let w = in.params.y;
            let a = clamp(0.5 - (abs(d + w * 0.5) - w * 0.5), 0.0, 1.0);
            let col = mix(in.color, in.color2, clamp((p.y - in.rect.y) / in.rect.w, 0.0, 1.0));
            c = vec4f(col.rgb, 1.0) * col.a * a;
        }
        case 2u: {
            let a = shadow_mask(q, half_size, radius, in.params.y) * in.color.a;
            c = vec4f(in.color.rgb, 1.0) * a;
        }
        case 3u: {
            let uv = mix(in.uv.xy, in.uv.zw, (p - in.rect.xy) / in.rect.zw);
            let a = pow(textureSampleLevel(glyphs, smp, uv, 0.0).r, g.misc.w);
            c = vec4f(in.color.rgb, 1.0) * in.color.a * a;
        }
        case 4u: {
            let uv = mix(in.uv.xy, in.uv.zw, (p - in.rect.xy) / in.rect.zw);
            let texels = abs(in.uv.zw - in.uv.xy) * vec2f(textureDimensions(icons, 0)) / (in.rect.zw * g.xform.z);
            let lod = max(log2(max(texels.x, texels.y)) - 0.25, 0.0);
            let t = textureSampleLevel(icons, smp, uv, i32(in.info.y), lod);
            var a = 1.0;
            if (radius > 0.0) {
                a = clamp(0.5 - sd_corner(q, half_size, radius, corner_exponent(half_size, radius)), 0.0, 1.0);
            } else if (any(uv < vec2f(0.0)) || any(uv > vec2f(1.0))) {
                a = 0.0;
            }
            c = vec4f(t.rgb * in.color.rgb, t.a) * in.color.a * a;
        }
        case 5u: {
            c = shade_glass(p, in.rect, radius, in.info.y, in.color, in.color2.rgb) * in.color2.a;
        }
        case 6u: {
            // Progress ring, clockwise from twelve o'clock. params: width, progress.
            let r = min(half_size.x, half_size.y) - in.params.x * 0.5;
            let len = length(q);
            let w = in.params.x * 0.5;
            let track = clamp(0.5 - (abs(len - r) - w), 0.0, 1.0);
            let sweep = fract(atan2(q.x, -q.y) / (2.0 * PI));
            let end = in.params.y * 2.0 * PI;
            let cap0 = length(q - vec2f(0.0, -r)) - w;
            let cap1 = length(q - vec2f(sin(end), -cos(end)) * r) - w;
            var arc = select(0.0, track, sweep <= in.params.y);
            arc = max(arc, clamp(0.5 - min(cap0, cap1), 0.0, 1.0) * step(0.001, in.params.y));
            let col = mix(in.color2, in.color, arc);
            c = vec4f(col.rgb, 1.0) * col.a * max(track, arc);
        }
        case 7u: {
            let d = sd_corner(q, half_size, radius, corner_exponent(half_size, radius));
            let a = clamp(0.5 - d, 0.0, 1.0);
            let col = mix(backdrop_at(p, in.params.y), in.color.rgb, in.color.a);
            c = vec4f(col, 1.0) * a;
        }
        case 8u: {
            // Stroke with round ends from uv.xy to uv.zw, params.x is half its width.
            let along = in.uv.zw - in.uv.xy;
            let h = clamp(dot(p - in.uv.xy, along) / max(dot(along, along), 0.0001), 0.0, 1.0);
            let d = length(p - in.uv.xy - along * h) - in.params.x;
            c = vec4f(in.color.rgb, 1.0) * in.color.a * clamp(0.5 - d, 0.0, 1.0);
        }
        default: {}
    }

    let cl = clamp(min(p - in.clip.xy, in.clip.zw - p) + 0.5, vec2f(0.0), vec2f(1.0));
    return c * cl.x * cl.y * g.xform.w;
}
