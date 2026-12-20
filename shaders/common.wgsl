// Shared helpers. Every shader module is this file plus the files it needs, joined at compile time.

const PI: f32 = 3.14159265;

struct FullscreenOut {
    @builtin(position) pos: vec4f,
    @location(0) uv: vec2f,
}

fn fullscreen_triangle(index: u32) -> FullscreenOut {
    let uv = vec2f(f32((index << 1u) & 2u), f32(index & 2u));
    var out: FullscreenOut;
    out.pos = vec4f(uv * vec2f(2.0, -2.0) + vec2f(-1.0, 1.0), 0.0, 1.0);
    out.uv = uv;
    return out;
}

fn hash21(p: vec2f) -> f32 {
    var q = fract(vec3f(p.xyx) * 0.1031);
    q += dot(q, q.yzx + 33.33);
    return fract((q.x + q.y) * q.z);
}

// Triangular noise of about one 8-bit step. Dark gradients band badly without it.
fn dither(pixel: vec2f) -> f32 {
    return (hash21(pixel) + hash21(pixel + 71.7) - 1.0) / 255.0;
}

fn luma(c: vec3f) -> f32 {
    return dot(c, vec3f(0.2126, 0.7152, 0.0722));
}

// Rounded box with a superellipse corner. exponent 2 is a circular arc, about 2.8 matches the
// continuous corners in the references. Scaled so the zero contour keeps the requested radius.
fn sd_corner(p: vec2f, half_size: vec2f, radius: f32, exponent: f32) -> f32 {
    let r = min(radius, min(half_size.x, half_size.y));
    let q = abs(p) - half_size + r;
    let m = max(q, vec2f(0.0));
    var outside = 0.0;
    if (m.x > 0.0 && m.y > 0.0) {
        outside = pow(pow(m.x, exponent) + pow(m.y, exponent), 1.0 / exponent);
    } else {
        outside = max(m.x, m.y);
    }
    return outside + min(max(q.x, q.y), 0.0) - r;
}

fn corner_exponent(half_size: vec2f, radius: f32) -> f32 {
    // Capsules and circles must stay round, everything else gets a continuous corner.
    let fill = radius / max(min(half_size.x, half_size.y), 0.001);
    return mix(2.8, 2.0, smoothstep(0.75, 0.98, fill));
}
