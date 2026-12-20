// The glass material. One function shades every glass surface in the product; the differences between
// a dock, a tile and a notification come only from the Material values.
//
// Layers, from back to front: the refracted desktop, light scattered inside the slab, the body colour,
// the surroundings mirrored at grazing angles, the soft light source, the rim, the pointer.

// Opacity that text-carrying glass reaches when the desktop behind it clashes with the text colour.
const ADAPT_TO: f32 = 0.84;

fn shade_glass(pixel: vec2f, rect: vec4f, radius: f32, mat_index: u32, tint_override: vec4f, second: vec3f) -> vec4f {
    let m = g.materials[mat_index];
    let s = g.scale;
    let half_size = rect.zw * 0.5;
    let q = pixel - rect.xy - half_size;
    let e = corner_exponent(half_size, radius);

    let d0 = sd_corner(q, half_size, radius, e);
    if (d0 > 1.5) {
        return vec4f(0.0);
    }
    let reveal = g.misc.y;
    let min_half = min(half_size.x, half_size.y);
    let bevel = max(min(m.optics.y * s, min_half * 0.96), 1.0);

    // The curve of the surface follows a contour with a corner at least as round as the rim is wide,
    // otherwise the two sides would meet in a crease. The outline itself keeps the requested radius.
    let soft_radius = max(radius, bevel * 1.04);
    let soft_e = corner_exponent(half_size, soft_radius);
    let h = 0.75;
    let grad = vec2f(
        sd_corner(q + vec2f(h, 0.0), half_size, soft_radius, soft_e) - sd_corner(q - vec2f(h, 0.0), half_size, soft_radius, soft_e),
        sd_corner(q + vec2f(0.0, h), half_size, soft_radius, soft_e) - sd_corner(q - vec2f(0.0, h), half_size, soft_radius, soft_e),
    ) / (2.0 * h);
    let glen = max(length(grad), 0.001);
    let n = grad / glen;
    let d = d0 / max(min(glen, 1.0), 0.4);
    let coverage = clamp(0.5 - d, 0.0, 1.0);
    let depth = max(-d, 0.0) / s;
    let inside = max(-sd_corner(q, half_size, soft_radius, soft_e), 0.0);
    let flat_part = smoothstep(0.0, 0.8, inside / bevel);

    // ------------------------------------------------------------------------- shape of the surface
    let profile = rim_profile(inside / bevel);
    var tilt = n * profile.y * min(m.body.y * s, bevel * 1.2) / bevel;
    if (m.body.w > 0.0) {
        tilt += liquid_slope(pixel / s, g.misc.z) * m.body.w;
    }
    let slope = length(tilt);
    let away = tilt / max(slope, 0.0001);

    // -------------------------------------------------------------------------------- transmission
    let gap = min(m.optics.z * s, min_half * 1.1) * reveal + profile.x * m.body.y * s * 0.5;
    let frost = m.optics.x * (0.35 + 0.65 * reveal);
    let fine = log2(max(s, 1.0)) * step(0.01, frost);
    // The rim is polished, so it stays clearer than the frosted face.
    let level = frost * mix(0.45, 1.0, flat_part) + fine;
    let bend = -away * refraction_shift(slope, gap, IOR);
    var c = backdrop_at(pixel + bend, level);
    if (m.optics.w > 0.0 && slope > 0.03) {
        // Blue bends more than red.
        c.r = backdrop_at(pixel - away * refraction_shift(slope, gap, IOR - m.optics.w), level).r;
        c.b = backdrop_at(pixel - away * refraction_shift(slope, gap, IOR + m.optics.w), level).b;
    }

    // Part of the light is scattered inside the slab: bright things behind it bloom, everything else
    // loses a little definition. The two layers are what separates the glass from a plain blur.
    let haze = ambient_at(pixel + bend * 0.5, 4.0 + fine);
    c = mix(c, haze, m.tone.w * mix(0.35, 1.0, flat_part));
    // Coloured glass that text stands on keeps its own brightness.
    let carries = m.body.w * step(0.001, m.body.w) * smoothstep(0.60, 0.80, tint_override.a) / max(m.body.w, 0.001);
    c += haze * haze * m.tone.w * 0.35 * (1.0 - carries);

    c = mix(vec3f(luma(c)), c, m.tone.x);
    c = max(c, vec3f(0.0)) * m.tone.y;

    // -------------------------------------------------------------------------------- body colour
    var tint = m.tint;
    if (tint_override.a > 0.0) {
        tint = vec4f(mix(tint.rgb, tint_override.rgb, tint_override.a), max(tint.a, tint_override.a));
    }
    if (m.body.w > 0.0) {
        // Two colours that run into each other along the waves.
        let run = dot(q / max(half_size, vec2f(1.0)), vec2f(0.46, 0.22)) + dot(tilt, vec2f(0.9, 0.7)) * 1.6;
        tint = vec4f(mix(tint.rgb, second, smoothstep(-0.55, 0.65, run)), tint.a);
    }
    // Glass that carries text gains body where the desktop would fight with it: white pages behind dark
    // glass, night behind light glass. Everywhere else it stays as clear as the material asks for.
    let dark_body = 1.0 - smoothstep(0.25, 0.6, luma(m.tint.rgb));
    let clash = smoothstep(0.30, 0.85, abs(luma(haze) - luma(tint.rgb)));
    let solid = max(tint.a, ADAPT_TO);
    var body = mix(tint.a, solid, clash * smoothstep(0.36, 0.5, tint.a)) * mix(0.6, 1.0, reveal);
    // Thinner towards the rim, where the ray crosses less glass. Dark glass shows that as a bright edge.
    body *= mix(mix(0.94, 0.62, dark_body), 1.0, flat_part);
    c = mix(c, tint.rgb, body);

    // ------------------------------------------------------------------------------- surroundings
    // Outside light arrives from where the rim points, so each side takes the colour next to it.
    let around = ambient_at(pixel + n * 26.0 * s, 4.0 + fine);
    let bright = luma(around);
    let f = fresnel(slope) * m.light.y;
    c = mix(c, around * 1.15 + 0.05, clamp(f, 0.0, 0.9));

    // ------------------------------------------------------------------------------------- lights
    let near = pointer_light(pixel, s);
    var light_dir = g.light.xy;
    let to_pointer = g.light.zw - pixel;
    light_dir = normalize(mix(light_dir, to_pointer / max(length(to_pointer), 1.0), 0.45 * near));
    // White light, coloured by the surroundings, and never so weak that the glass vanishes on black.
    let lamp = mix(vec3f(1.0), around / max(bright, 0.04), 0.35) * (0.80 + 0.60 * sqrt(bright));

    let box_light = softbox(tilt, light_dir);
    c += lamp * box_light * m.body.x * (1.0 + near) * (1.0 - 0.88 * carries * flat_part);

    // Broad gloss: lighter towards the light, darker away from it, curved like the face itself.
    let face = q / max(half_size, vec2f(1.0));
    let along = dot(face, g.light.xy);
    let curve = along + 0.16 * face.x * face.x;
    c += lamp * m.light.z * (curve * 0.5 + 0.22) * mix(0.7, 1.0, flat_part);

    let rim = rim_light(n, depth, light_dir);
    let spec = m.light.x * (1.0 + near * 1.4);
    let tone = mix(vec3f(1.0), film(depth * 0.07 + dot(n, vec2f(0.8, 0.3)) * 0.5), 0.14 * step(0.001, m.optics.w));
    // A dark line just inside the bright one gives the slab its thickness.
    let groove = exp(-pow((depth - 2.4) / 1.4, 2.0)) * (1.0 - rim.line);
    c *= 1.0 - m.tone.z * groove * (0.35 + 0.65 * smoothstep(0.02, 0.35, luma(c)));
    c += lamp * tone * (rim.line * spec + rim.glow * spec * 0.15);
    c += (haze * 0.85 + 0.10) * rim.far * m.body.z;

    c += near * 0.05 * (1.0 + m.tint.a);
    c += (hash21(pixel) - 0.5) * m.light.w / 255.0;

    return vec4f(clamp(c, vec3f(0.0), vec3f(1.0)), 1.0) * coverage;
}
