// Backdrop pyramid. Level 0 is an exact copy of the region behind a surface, each further level is
// a 13-tap downsample of the one above. Any blur radius is then a single bicubic lookup.

struct Region {
    // uv rectangle of the source to read: origin.xy, size.xy
    rect: vec4f,
    // texel size of the source; does it have holes to fill, can black mean "not allowed to see"
    texel: vec4f,
}

@group(0) @binding(0) var<uniform> region: Region;
@group(0) @binding(1) var src: texture_2d<f32>;
@group(0) @binding(2) var smp: sampler;
// Wallpaper of the same monitor, for everything the source does not show. Only bound for `fs_copy`.
@group(0) @binding(3) var fill: texture_2d<f32>;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> FullscreenOut {
    return fullscreen_triangle(i);
}

@fragment
fn fs_copy(in: FullscreenOut) -> @location(0) vec4f {
    let uv = region.rect.xy + in.uv * region.rect.zw;
    let seen = textureSampleLevel(src, smp, uv, 0.0);
    var c = seen.rgb;
    if region.texel.z > 0.5 {
        // Captured windows with nothing behind them, and windows that forbid capture.
        c += textureSampleLevel(fill, smp, uv, 0.0).rgb * (1.0 - seen.a);
    }
    if region.texel.w > 0.5 && max(c.r, max(c.g, c.b)) == 0.0 {
        // Protected video arrives as perfect black. A dim glow of the wallpaper keeps the glass alive
        // and is too dark to be mistaken for the film. Real black windows get the same glow.
        c = textureSampleLevel(fill, smp, uv, 0.0).rgb * 0.3;
    }
    return vec4f(c, 1.0);
}

@fragment
fn fs_down(in: FullscreenOut) -> @location(0) vec4f {
    let t = region.texel.xy;
    let uv = in.uv;
    var c = textureSampleLevel(src, smp, uv, 0.0).rgb * 0.125;
    c += (textureSampleLevel(src, smp, uv + t * vec2f(-1.0, -1.0), 0.0).rgb
        + textureSampleLevel(src, smp, uv + t * vec2f(1.0, -1.0), 0.0).rgb
        + textureSampleLevel(src, smp, uv + t * vec2f(-1.0, 1.0), 0.0).rgb
        + textureSampleLevel(src, smp, uv + t * vec2f(1.0, 1.0), 0.0).rgb) * 0.125;
    c += (textureSampleLevel(src, smp, uv + t * vec2f(-2.0, 0.0), 0.0).rgb
        + textureSampleLevel(src, smp, uv + t * vec2f(2.0, 0.0), 0.0).rgb
        + textureSampleLevel(src, smp, uv + t * vec2f(0.0, -2.0), 0.0).rgb
        + textureSampleLevel(src, smp, uv + t * vec2f(0.0, 2.0), 0.0).rgb) * 0.0625;
    c += (textureSampleLevel(src, smp, uv + t * vec2f(-2.0, -2.0), 0.0).rgb
        + textureSampleLevel(src, smp, uv + t * vec2f(2.0, -2.0), 0.0).rgb
        + textureSampleLevel(src, smp, uv + t * vec2f(-2.0, 2.0), 0.0).rgb
        + textureSampleLevel(src, smp, uv + t * vec2f(2.0, 2.0), 0.0).rgb) * 0.03125;
    return vec4f(c, 1.0);
}
