//! Small commands for development: wallpapers as pictures, and the application icon.

use crate::config::settings::{Scene, Tone};
use crate::renderer::gpu::Gpu;
use crate::renderer::wallpaper::Wallpaper;
use crate::utils::image::save_png;

/// Returns true when the arguments were one of these commands.
pub fn run(args: &[String]) -> bool {
    let result = match args.first().map(String::as_str) {
        Some("--render-wallpaper") => wallpaper(&args[1..]),
        Some("--screenshot") => screenshot(&args[1..]),
        Some("--render-icon") => crate::app::preview::icon(&args[1..]),
        Some("--preview") => crate::app::preview::run(&args[1..]),
        _ => return false,
    };
    if let Err(e) = result {
        eprintln!("{e}");
        std::process::exit(1);
    }
    true
}

/// `--render-wallpaper <scene 0-2> <tone 0-3> <width> <height> <file.png>`
fn wallpaper(a: &[String]) -> Result<(), String> {
    let n = |i: usize| a.get(i).and_then(|s| s.parse::<u32>().ok()).ok_or("scene, tone, width, height, file");
    let scene = *Scene::GENERATED.get(n(0)? as usize).ok_or("scene is 0 to 2")?;
    let tone = *Tone::ALL.get(n(1)? as usize).ok_or("tone is 0 to 3")?;
    let (w, h) = (n(2)?, n(3)?);
    let file = a.get(4).ok_or("a file name is missing")?;
    let gpu = Gpu::new()?;
    let wp = Wallpaper::new(&gpu, w, h);
    wp.render(&gpu, scene, tone, 0.0, 0.0);
    let px = gpu.read_texture(&wp.texture)?;
    save_png(file.as_ref(), w, h, &px).map_err(|e| e.message())
}

/// `--screenshot <x> <y> <width> <height> <file.png>`: a part of the first display as the compositor
/// shows it. GDI screenshots can miss composition surfaces, Desktop Duplication does not.
fn screenshot(a: &[String]) -> Result<(), String> {
    use windows::Win32::Foundation::HMODULE;
    use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
    use windows::Win32::Graphics::Direct3D11::*;
    use windows::Win32::Graphics::Dxgi::*;
    use windows::core::Interface;
    let n = |i: usize| a.get(i).and_then(|s| s.parse::<u32>().ok()).ok_or("x, y, width, height, file");
    let (x, y, w, h) = (n(0)?, n(1)?, n(2)?, n(3)?);
    let file = a.get(4).ok_or("a file name is missing")?;
    let run = || -> windows::core::Result<Vec<u8>> {
        unsafe {
            let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
            let adapter = factory.EnumAdapters1(0)?;
            let output: IDXGIOutput1 = adapter.EnumOutputs(0)?.cast()?;
            let (mut device, mut context) = (None, None);
            D3D11CreateDevice(
                &adapter,
                D3D_DRIVER_TYPE_UNKNOWN,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )?;
            let (device, context) = (device.unwrap(), context.unwrap());
            let dup = output.DuplicateOutput(&device)?;
            let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
            let mut res = None;
            // The very first frame can be empty, later ones are complete.
            for i in 0..6 {
                let mut next = None;
                if i > 0 {
                    dup.ReleaseFrame()?;
                }
                dup.AcquireNextFrame(1000, &mut info, &mut next)?;
                res = next;
                if i > 0 && info.LastPresentTime != 0 {
                    break;
                }
            }
            let Some(res) = res else { return Err(windows::Win32::Foundation::E_FAIL.into()) };
            let frame: ID3D11Texture2D = res.cast()?;
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            frame.GetDesc(&mut desc);
            desc.Usage = D3D11_USAGE_STAGING;
            desc.BindFlags = 0;
            desc.MiscFlags = 0;
            desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
            let mut copy = None;
            device.CreateTexture2D(&desc, None, Some(&mut copy))?;
            let copy = copy.unwrap();
            context.CopyResource(&copy, &frame);
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            context.Map(&copy, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
            let mut out = Vec::with_capacity((w * h * 4) as usize);
            for row in y..(y + h).min(desc.Height) {
                let p = (map.pData as *const u8).add((row * map.RowPitch + x * 4) as usize);
                for q in std::slice::from_raw_parts(p, (w * 4) as usize).as_chunks::<4>().0 {
                    out.extend([q[2], q[1], q[0], 255]);
                }
            }
            context.Unmap(&copy, 0);
            Ok(out)
        }
    };
    let px = run().map_err(|e| e.message())?;
    save_png(file.as_ref(), w, h, &px).map_err(|e| e.message())
}
