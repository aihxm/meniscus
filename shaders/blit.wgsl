// Wallpaper presentation: draws the finished wallpaper, cross-fading from the previous one.

struct Blit {
    // uv scale.xy and offset.zw, so that pictures fill the screen without distortion
    fit: vec4f,
    // mix from old (0) to new (1), unused
    fade: vec4f,
}

@group(0) @binding(0) var<uniform> b: Blit;
@group(0) @binding(1) var old_tex: texture_2d<f32>;
@group(0) @binding(2) var new_tex: texture_2d<f32>;
@group(0) @binding(3) var smp: sampler;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> FullscreenOut {
    return fullscreen_triangle(i);
}

@fragment
fn fs(in: FullscreenOut) -> @location(0) vec4f {
    let uv = in.uv * b.fit.xy + b.fit.zw;
    let n = textureSampleLevel(new_tex, smp, uv, 0.0).rgb;
    if (b.fade.x >= 0.999) {
        return vec4f(n, 1.0);
    }
    // A soft front sweeps from the dock upwards.
    let front = smoothstep(0.0, 0.35, b.fade.x * 1.35 - (1.0 - in.uv.y) * 1.0);
    let o = textureSampleLevel(old_tex, smp, in.uv, 0.0).rgb;
    return vec4f(mix(o, n, front) + dither(in.pos.xy), 1.0);
}
