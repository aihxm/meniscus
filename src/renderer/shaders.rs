//! WGSL has no include mechanism, so modules are joined at compile time.

pub const UI: &str = concat!(
    include_str!("../../shaders/common.wgsl"),
    include_str!("../../shaders/ui.wgsl"),
    include_str!("../../shaders/distortion.wgsl"),
    include_str!("../../shaders/lighting.wgsl"),
    include_str!("../../shaders/glass.wgsl"),
);

pub const BLUR: &str = concat!(include_str!("../../shaders/common.wgsl"), include_str!("../../shaders/blur.wgsl"));

pub const WALLPAPER: &str =
    concat!(include_str!("../../shaders/common.wgsl"), include_str!("../../shaders/wallpaper.wgsl"));

pub const BLIT: &str = concat!(include_str!("../../shaders/common.wgsl"), include_str!("../../shaders/blit.wgsl"));
