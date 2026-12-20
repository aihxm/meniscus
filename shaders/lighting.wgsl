// Lighting for glass: a directional rim, the reflection of a soft light source in the curved edge, the
// colour of the surroundings at grazing angles, and a gentle light under the pointer.

struct RimLight {
    line: f32,
    glow: f32,
    far: f32,
}

// depth: distance inside the rim in logical pixels.
fn rim_light(normal: vec2f, depth: f32, light_dir: vec2f) -> RimLight {
    let facing = dot(normal, light_dir);
    let near_side = max(facing, 0.0);
    let far_side = max(-facing, 0.0);
    // Bright where the rim faces the light, a weaker return where it leaves the glass again, and never
    // quite dark along the flanks.
    let directional = 0.15 + 0.85 * near_side * near_side + 0.58 * far_side * far_side * far_side;
    var out: RimLight;
    out.line = directional * exp(-max(depth - 0.4, 0.0) * 0.95);
    out.glow = directional * exp(-depth * 0.16);
    // Light that travelled through the slab collects at the side away from the source.
    out.far = far_side * far_side * exp(-depth * 0.085);
    return out;
}

// Reflection of a soft box above the desk. tilt is the surface slope, so the band follows the curve of
// the rim and widens wherever the surface is flatter.
fn softbox(tilt: vec2f, light_dir: vec2f) -> f32 {
    let nz2 = 1.0 / (1.0 + dot(tilt, tilt));
    let r = 2.0 * nz2 * tilt;
    let up = 2.0 * nz2 - 1.0;
    let a = dot(r, light_dir);
    let across = dot(r, vec2f(-light_dir.y, light_dir.x));
    let window = smoothstep(0.34, 0.74, a) * smoothstep(-0.35, 0.15, up);
    let bounce = smoothstep(0.42, 0.86, -a) * smoothstep(-0.35, 0.15, up) * 0.42;
    return (window + bounce) * exp(-across * across * 2.2);
}

// Schlick's approximation, with a softer exponent because the rim is only a few pixels wide.
fn fresnel(slope: f32) -> f32 {
    let x = 1.0 - 1.0 / sqrt(1.0 + slope * slope);
    return 0.02 + 0.98 * x * x * x;
}

// Thin-film colour, centred on white.
fn film(x: f32) -> vec3f {
    return 1.0 + 0.5 * cos(2.0 * PI * (x + vec3f(0.0, 0.33, 0.67)));
}

fn pointer_light(pixel: vec2f, scale: f32) -> f32 {
    let d = (pixel - g.light.zw) / (96.0 * scale);
    return g.misc.x * exp(-dot(d, d));
}
