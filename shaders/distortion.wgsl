// Refraction. A panel is a slab with a rounded rim: flat in the middle, steep at the edge. A ray that
// comes straight from the viewer is bent there by Snell's law and meets the desktop further inside, so
// the rim shows a compressed, mirrored strip of what lies behind the panel.

const IOR: f32 = 1.5;

// Cubic B-spline lookup at one pyramid level, built from four bilinear taps.
fn backdrop_spline(uv: vec2f, level: f32) -> vec3f {
    let size = vec2f(textureDimensions(backdrop, i32(level)));
    let p = uv * size - 0.5;
    let i = floor(p);
    let f = p - i;
    let f2 = f * f;
    let f3 = f2 * f;
    let w0 = (1.0 - f) * (1.0 - f) * (1.0 - f) / 6.0;
    let w1 = (4.0 - 6.0 * f2 + 3.0 * f3) / 6.0;
    let w3 = f3 / 6.0;
    let w2 = 1.0 - w0 - w1 - w3;
    let g0 = w0 + w1;
    let g1 = w2 + w3;
    let h0 = (i - 0.5 + w1 / g0) / size;
    let h1 = (i + 1.5 + w3 / g1) / size;
    return (textureSampleLevel(backdrop, smp, vec2f(h0.x, h0.y), level).rgb * g0.x
        + textureSampleLevel(backdrop, smp, vec2f(h1.x, h0.y), level).rgb * g1.x) * g0.y
        + (textureSampleLevel(backdrop, smp, vec2f(h0.x, h1.y), level).rgb * g0.x
        + textureSampleLevel(backdrop, smp, vec2f(h1.x, h1.y), level).rgb * g1.x) * g1.y;
}

fn backdrop_at(pixel: vec2f, level: f32) -> vec3f {
    let uv = (pixel + g.backdrop.xy) * g.backdrop.zw;
    if (level < 0.02) {
        return textureSampleLevel(backdrop, smp, uv, 0.0).rgb;
    }
    let top = f32(textureNumLevels(backdrop) - 1u);
    let l = min(level, top);
    let a = floor(l);
    let b = min(a + 1.0, top);
    return mix(backdrop_spline(uv, a), backdrop_spline(uv, b), l - a);
}

// The light of the surroundings: a wide blur, one level is enough.
fn ambient_at(pixel: vec2f, level: f32) -> vec3f {
    let top = f32(textureNumLevels(backdrop) - 1u);
    return backdrop_spline((pixel + g.backdrop.xy) * g.backdrop.zw, min(level, top));
}

// Superellipse profile of the rim. x: 0 at the very edge, 1 where the face is flat.
// Returns height and slope, both relative to the bevel.
fn rim_profile(x: f32) -> vec2f {
    let u = 1.0 - clamp(x, 0.0, 1.0);
    let u3 = u * u * u;
    let h = sqrt(sqrt(max(1.0 - u3 * u, 0.0004)));
    return vec2f(h, u3 / (h * h * h));
}

// Sideways shift of a vertical ray after `depth` behind a surface of this slope.
fn refraction_shift(slope: f32, depth: f32, ior: f32) -> f32 {
    let cos1 = 1.0 / sqrt(1.0 + slope * slope);
    let sin1 = slope * cos1;
    let sin2 = sin1 / ior;
    let cos2 = sqrt(1.0 - sin2 * sin2);
    return depth * (sin1 * cos2 - cos1 * sin2) / (cos1 * cos2 + sin1 * sin2);
}

// Slope of a slowly moving liquid surface. p in logical pixels, phase moves it.
fn liquid_slope(p: vec2f, phase: f32) -> vec2f {
    var q = p * 0.0115;
    var out = vec2f(0.0);
    var amp = 1.0;
    for (var i = 0; i < 3; i++) {
        let a = q.yx * vec2f(1.31, -1.17) + vec2f(phase, -phase * 0.83) + f32(i) * 2.1;
        let wave = vec2f(cos(q.x + sin(a.x)), cos(q.y + sin(a.y)));
        out += wave * amp;
        q = vec2f(q.x * 0.82 + q.y * 0.62, q.y * 0.82 - q.x * 0.62) * 1.75 + wave * 0.35;
        amp *= 0.55;
    }
    return out;
}
