// Procedural wallpapers. Three original scenes share one palette model, so every scene works in
// every colour variant. Rendered once for a still, or per frame when animation is on.

struct Wall {
    size: vec2f,
    time: f32,
    amount: f32,     // animation intensity 0..1
    deep: vec4f,     // cavity
    shade: vec4f,    // unlit body
    body: vec4f,     // lit body
    pale: vec4f,     // highlight
    scene: vec4u,
}

@group(0) @binding(0) var<uniform> w: Wall;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> FullscreenOut {
    return fullscreen_triangle(i);
}

// ---------------------------------------------------------------- scene 0: Folds
// Sheets of black glass stacked towards the viewer. Light leaks out from behind every sheet.

fn sd_box4(p: vec2f, lo: vec2f, hi: vec2f, radii: vec4f) -> f32 {
    // radii: top-left, top-right, bottom-right, bottom-left
    let c = (lo + hi) * 0.5;
    let h = (hi - lo) * 0.5;
    let q0 = p - c;
    let r = select(select(radii.x, radii.y, q0.x > 0.0), select(radii.w, radii.z, q0.x > 0.0), q0.y > 0.0);
    let q = abs(q0) - h + r;
    return min(max(q.x, q.y), 0.0) + length(max(q, vec2f(0.0))) - r;
}

fn sheet(under: vec3f, p: vec2f, lo: vec2f, hi: vec2f, radii: vec4f, spread: f32, gain: f32, light: vec2f, px: f32) -> vec3f {
    let d = sd_box4(p, lo, hi, radii);
    let e = 0.002;
    let n = normalize(vec2f(
        sd_box4(p + vec2f(e, 0.0), lo, hi, radii) - sd_box4(p - vec2f(e, 0.0), lo, hi, radii),
        sd_box4(p + vec2f(0.0, e), lo, hi, radii) - sd_box4(p - vec2f(0.0, e), lo, hi, radii),
    ) + vec2f(1e-5, 0.0));
    let facing = dot(n, light);
    let lit = gain * (0.74 + 0.30 * facing);

    // Leak: gaussian core with a long faint tail.
    let x = max(d, 0.0) / spread;
    let leak = (exp(-x * x) * 0.86 + exp(-x * 1.5) * 0.14) * lit;
    let hue = mix(mix(w.body.rgb, w.pale.rgb, 0.16), w.shade.rgb, smoothstep(0.0, 1.7, x));
    var c = under * (1.0 - 0.55 * exp(-x * 2.0)) + hue * leak;

    // Face: black, with a trace of light rolling over the edge.
    let inner = max(-d, 0.0);
    let face = w.deep.rgb + w.shade.rgb * (0.17 * exp(-inner / 0.045) + 0.05 * exp(-inner / 0.16)) * (0.5 + 0.5 * lit);
    c = mix(c, face, clamp(0.5 - d / px, 0.0, 1.0));

    // Lip: the thin polished edge.
    let lip = exp(-pow(d / (px * 0.95), 2.0)) * (0.28 + 0.72 * max(facing, 0.0) + 0.2 * max(-facing, 0.0));
    return c + w.pale.rgb * lip * 0.56 * gain;
}

fn scene_folds(uv: vec2f, aspect: f32, px: f32) -> vec3f {
    var p = vec2f((uv.x - 0.5) * aspect, uv.y - 0.5);
    let t = w.time * 0.16;
    let k = w.amount * 0.016;
    let a = -1.95 + 0.35 * w.amount * sin(t * 0.7);
    let light = vec2f(cos(a), sin(a));
    let s = 0.088;

    var c = w.deep.rgb;
    // Nested channel on the left, running off the bottom, with a tongue resting in its first bend.
    c = sheet(c, p, vec2f(-1.5, -0.375 + k * sin(t)), vec2f(0.44 + k * sin(t * 0.8), 2.0), vec4f(0.0, 0.31, 0.0, 0.0), s * 1.1, 0.74, light, px);
    c = sheet(c, p, vec2f(-1.5, -0.222 + k * sin(t + 3.0)), vec2f(-0.04 + k * 2.0 * sin(t * 0.8 + 1.2), -0.062 + k * sin(t + 3.0)), vec4f(0.0, 0.08, 0.08, 0.0), s * 0.82, 0.98, light, px);
    c = sheet(c, p, vec2f(-1.5, 0.075 + k * sin(t + 0.9)), vec2f(0.225 + k * sin(t * 0.9 + 1.0), 2.0), vec4f(0.0, 0.215, 0.0, 0.0), s, 0.92, light, px);
    c = sheet(c, p, vec2f(-0.60 + k * sin(t * 0.7 + 4.0), 0.245 + k * sin(t + 1.8)), vec2f(0.03 + k * sin(t + 2.0), 2.0), vec4f(0.15, 0.15, 0.0, 0.0), s * 0.9, 1.0, light, px);
    // Two tongues slide in from the right over the channel.
    c = sheet(c, p, vec2f(0.37 + k * 2.0 * sin(t * 1.1 + 0.5), -0.205), vec2f(2.4, 0.055), vec4f(0.13, 0.0, 0.0, 0.13), s * 0.95, 1.0, light, px);
    c = sheet(c, p, vec2f(0.57 + k * sin(t * 1.1 + 2.2), 0.255), vec2f(2.4, 2.0), vec4f(0.17, 0.0, 0.0, 0.0), s, 0.88, light, px);

    let v = length(p * vec2f(0.62, 0.95));
    return c * (1.0 - 0.42 * smoothstep(0.42, 0.95, v));
}

// ---------------------------------------------------------------- scene 1: Tide
// A fan of glossy blades. Each blade is a ribbon that rolls over itself, so a pale lit lobe and a
// dark hollow alternate along its length.

fn roll(x: f32) -> f32 {
    // Smooth square wave: long flats joined by steep S-curves.
    let s = sin(x);
    return s / sqrt(s * s + 0.10);
}

fn scene_tide(uv: vec2f, aspect: f32, px: f32) -> vec3f {
    let focus = vec2f(aspect * 0.985, 1.10);
    let p = vec2f(uv.x * aspect, uv.y) - focus;
    let t = w.time * 0.10;
    let r = length(p);
    let ang = atan2(-p.y, -p.x);       // 0 = left, pi/2 = up
    let blades = 34.0;
    let warped = ang + 0.035 * sin(ang * 3.0 + 0.6) * (1.0 + 0.3 * w.amount * sin(t));
    let a = (warped / PI + 0.04) * blades;
    let id = floor(a);
    let u = fract(a);
    let width = r * PI / blades;       // blade width in screen units
    let apx = px / max(width, px);

    // Lobes keep their proportions, so their length grows with the distance from the focus.
    let s = log(max(r, 0.02)) * 6.2;
    let phase = id * 2.399 + sin(id * 1.7) * 0.8 + w.amount * 0.5 * sin(t + id * 0.55);
    let x = s + phase;
    let wave = roll(x);
    let edge = 0.50 + 0.40 * wave;     // crest line across the blade
    let slope = cos(x);

    // Distance to the crest, corrected for its steepness.
    let dx = 0.002;
    let steep = (roll(x + dx) - wave) / dx * 0.40 * 6.2 * width / r;
    let d = (u - edge) / sqrt(1.0 + steep * steep);

    // Lit lobe (below the crest).
    let along = 0.5 + 0.5 * sin(x + 0.95);
    let across = u / max(edge, 0.05);
    var lobe = mix(w.shade.rgb, w.body.rgb, smoothstep(0.02, 0.78, along));
    lobe = mix(lobe, w.pale.rgb, smoothstep(0.18, 0.95, across) * smoothstep(0.10, 0.85, along) * 0.96);
    lobe *= 0.42 + 0.58 * smoothstep(0.0, 0.50, u + 0.30 * along);
    lobe += w.pale.rgb * 0.10 * exp(-pow((across - 0.72) / 0.13, 2.0)) * along;

    // Hollow (above the crest): black under the overhang, teal light returning at the far wall.
    let depth = clamp(d / 0.62, 0.0, 1.0);
    var hollow = mix(w.deep.rgb, w.shade.rgb * 0.78, smoothstep(0.28, 1.0, depth));
    hollow = mix(hollow, w.body.rgb * 0.72, smoothstep(0.62, 1.25, depth + 0.25 * (0.5 - 0.5 * wave)) * 0.65);
    hollow *= 0.50 + 0.50 * smoothstep(-0.9, 0.9, -slope);

    var c = mix(lobe, hollow, clamp(0.5 + d / apx, 0.0, 1.0));
    // Crest highlight and the shadow it throws.
    c += w.pale.rgb * 0.38 * exp(-pow(d / (apx * 1.3), 2.0)) * (0.25 + 0.75 * along);
    c *= 1.0 - 0.55 * exp(-max(d, 0.0) / 0.10) * step(0.0, d);

    // Seams between blades: a black gap with one lit lip.
    let gap = min(u, 1.0 - u);
    c *= smoothstep(0.004, 0.050, gap);
    let lip = exp(-pow((u - 0.058) / max(apx * 1.1, 0.009), 2.0));
    c += mix(w.body.rgb, w.pale.rgb, 0.5) * lip * (0.14 + 0.40 * along);

    // Blades sink into darkness at the focus and at the far right.
    c *= smoothstep(0.02, 0.55, r) * 0.9 + 0.1;
    c *= 1.0 - 0.55 * smoothstep(1.9, 2.9, ang);
    return c;
}

// ---------------------------------------------------------------- scene 2: Current
// Liquid metal: a height field folded by slow warps and lit by a soft studio strip.

fn current_height(p0: vec2f, t: f32) -> f32 {
    var p = p0;
    p += 0.34 * vec2f(sin(p.y * 1.9 + t), cos(p.x * 1.5 - t * 0.8));
    p += 0.17 * vec2f(sin(p.y * 3.3 - t * 0.7 + 1.3), cos(p.x * 2.7 + t * 0.6 + 0.4));
    return sin(p.x * 2.1 + p.y * 3.4) * 0.5 + 0.22 * sin(p.y * 4.6 - p.x * 2.2 + 1.0);
}

fn scene_current(uv: vec2f, aspect: f32, px: f32) -> vec3f {
    let p = vec2f((uv.x - 0.5) * aspect, uv.y - 0.5) * 1.18 + vec2f(0.35, 0.2);
    let t = 1.7 + w.time * 0.09 * w.amount;
    let e = 0.004;
    let h = current_height(p, t);
    let gx = (current_height(p + vec2f(e, 0.0), t) - h) / e;
    let gy = (current_height(p + vec2f(0.0, e), t) - h) / e;
    let n = normalize(vec3f(-gx * 0.52, -gy * 0.52, 1.0));
    let refl = reflect(vec3f(0.0, 0.0, -1.0), n);

    // Studio: one broad strip above with a hard lower edge, a thin one below it, a soft lamp to the
    // side that fades out instead of ending, and a dim floor.
    let up = dot(refl, normalize(vec3f(-0.30, -0.82, 0.48)));
    let strip = smoothstep(0.50, 0.58, up);
    let depth = smoothstep(0.50, 0.98, up);
    let line = exp(-pow((up - 0.41) / 0.020, 2.0));
    let lamp = max(dot(refl, normalize(vec3f(0.86, 0.20, 0.46))), 0.0);
    let side = pow(lamp, 9.0);
    let floor_light = smoothstep(0.15, 0.95, refl.y);
    let grazing = pow(1.0 - n.z, 1.6);

    var c = w.deep.rgb + w.shade.rgb * (0.07 + 0.42 * grazing + 0.34 * floor_light);
    c += mix(w.shade.rgb, w.body.rgb, side) * side * 0.85;
    // The strip is brightest along its lower edge and turns into body colour above it.
    let lit = mix(w.pale.rgb, mix(w.body.rgb, w.shade.rgb, smoothstep(0.35, 1.0, depth)), smoothstep(0.0, 0.42, depth));
    c = mix(c, lit, strip);
    c += w.pale.rgb * line * 0.26;
    c *= 0.34 + 0.66 * smoothstep(-0.62, 0.40, h);
    let v = length(vec2f((uv.x - 0.5) * 1.1, uv.y - 0.5));
    return c * (1.0 - 0.5 * smoothstep(0.35, 0.85, v));
}

@fragment
fn fs(in: FullscreenOut) -> @location(0) vec4f {
    let aspect = w.size.x / w.size.y;
    let px = 1.0 / w.size.y;
    var c = vec3f(0.0);
    switch (w.scene.x) {
        case 0u: { c = scene_folds(in.uv, aspect, px); }
        case 1u: { c = scene_tide(in.uv, aspect, px); }
        default: { c = scene_current(in.uv, aspect, px); }
    }
    c = clamp(c, vec3f(0.0), vec3f(1.0)) + dither(in.pos.xy);
    return vec4f(c, 1.0);
}
