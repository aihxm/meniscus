//! Draws one texture into a part of another, scaled and turned. Only used where a plain copy is not enough.

use super::{Target, cut, texture_size};
use std::sync::OnceLock;
use windows::Win32::Foundation::{E_FAIL, RECT};
use windows::Win32::Graphics::Direct3D::Fxc::{D3DCOMPILE_OPTIMIZATION_LEVEL3, D3DCompile};
use windows::Win32::Graphics::Direct3D::{D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP, ID3DBlob};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::{Error, PCSTR, Result, s};

const CODE: &str = r"
cbuffer C : register(b0) { float4 place; float4 u; float4 v; float4 mode; };
Texture2D src : register(t0);
SamplerState smp : register(s0);
struct O { float4 pos : SV_Position; float2 uv : TEXCOORD0; };
O vs(uint i : SV_VertexID) {
    float2 q = float2(i & 1, i >> 1);
    O o;
    o.pos = float4(place.xy + q * place.zw, 0, 1);
    o.uv = float2(dot(u.xy, q) + u.z, dot(v.xy, q) + v.z);
    return o;
}
float4 ps(O i) : SV_Target {
    // Four taps inside the footprint of the target pixel: an even average down to a quarter of the size.
    float2 dx = ddx(i.uv) * 0.25, dy = ddy(i.uv) * 0.25;
    float4 c = (src.SampleLevel(smp, i.uv + dx + dy, 0) + src.SampleLevel(smp, i.uv - dx + dy, 0)
        + src.SampleLevel(smp, i.uv + dx - dy, 0) + src.SampleLevel(smp, i.uv - dx - dy, 0)) * 0.25;
    if (mode.x > 0.5) c.a = 1;
    return c;
}";

fn compile(entry: PCSTR, target: PCSTR) -> Option<Vec<u8>> {
    unsafe {
        let mut blob: Option<ID3DBlob> = None;
        let (code, size) = (CODE.as_ptr() as _, CODE.len());
        D3DCompile(code, size, None, None, None, entry, target, D3DCOMPILE_OPTIMIZATION_LEVEL3, 0, &mut blob, None)
            .ok()?;
        let b = blob?;
        // SAFETY: the blob owns that many bytes, and they are copied before it is released.
        Some(std::slice::from_raw_parts(b.GetBufferPointer() as *const u8, b.GetBufferSize()).to_vec())
    }
}

pub struct Blit {
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    uniform: ID3D11Buffer,
    sampler: ID3D11SamplerState,
    raster: ID3D11RasterizerState,
    over: ID3D11BlendState,
}

/// Which part of the source lands in which part of the monitor.
pub struct Picture<'a> {
    pub view: &'a ID3D11ShaderResourceView,
    /// Where the whole picture lies, in pixels of the monitor.
    pub place: RECT,
    /// Used part of the texture, 1 for all of it.
    pub used: (f32, f32),
    pub rotation: DXGI_MODE_ROTATION,
    /// Laid over what is there already, with its own transparency.
    pub over: bool,
}

impl Blit {
    pub fn new(device: &ID3D11Device5) -> Result<Self> {
        type Code = Option<(Vec<u8>, Vec<u8>)>;
        static SHADERS: OnceLock<Code> = OnceLock::new();
        let made = SHADERS.get_or_init(|| Some((compile(s!("vs"), s!("vs_5_0"))?, compile(s!("ps"), s!("ps_5_0"))?)));
        let (v, p) = made.as_ref().ok_or_else(|| Error::new(E_FAIL, "the copy shader was not compiled"))?;
        unsafe {
            let (mut vs, mut ps, mut uniform, mut sampler, mut raster, mut over) = (None, None, None, None, None, None);
            device.CreateVertexShader(v, None, Some(&mut vs))?;
            device.CreatePixelShader(p, None, Some(&mut ps))?;
            let d = D3D11_BUFFER_DESC {
                ByteWidth: 64,
                BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                ..Default::default()
            };
            device.CreateBuffer(&d, None, Some(&mut uniform))?;
            let d = D3D11_SAMPLER_DESC {
                Filter: D3D11_FILTER_MIN_MAG_LINEAR_MIP_POINT,
                AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                ComparisonFunc: D3D11_COMPARISON_NEVER,
                ..Default::default()
            };
            device.CreateSamplerState(&d, Some(&mut sampler))?;
            let d = D3D11_RASTERIZER_DESC {
                FillMode: D3D11_FILL_SOLID,
                CullMode: D3D11_CULL_NONE,
                ScissorEnable: true.into(),
                DepthClipEnable: true.into(),
                ..Default::default()
            };
            device.CreateRasterizerState(&d, Some(&mut raster))?;
            let mut b = D3D11_BLEND_DESC::default();
            b.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
                BlendEnable: true.into(),
                SrcBlend: D3D11_BLEND_ONE,
                DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOp: D3D11_BLEND_OP_ADD,
                SrcBlendAlpha: D3D11_BLEND_ONE,
                DestBlendAlpha: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOpAlpha: D3D11_BLEND_OP_ADD,
                RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
            };
            device.CreateBlendState(&b, Some(&mut over))?;
            Ok(Self {
                vs: vs.unwrap(),
                ps: ps.unwrap(),
                uniform: uniform.unwrap(),
                sampler: sampler.unwrap(),
                raster: raster.unwrap(),
                over: over.unwrap(),
            })
        }
    }
}

impl Target {
    /// Binds everything that stays the same for all pictures of one frame.
    pub fn begin(&self) {
        unsafe {
            let c = &self.context;
            let b = &self.blit;
            let (w, h) = texture_size(self.size, self.detail);
            c.OMSetRenderTargets(Some(&[Some(self.view.clone())]), None);
            c.RSSetViewports(Some(&[D3D11_VIEWPORT {
                Width: w as f32,
                Height: h as f32,
                MaxDepth: 1.0,
                ..Default::default()
            }]));
            c.RSSetState(&b.raster);
            c.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            c.VSSetShader(&b.vs, None);
            c.PSSetShader(&b.ps, None);
            c.VSSetConstantBuffers(0, Some(&[Some(b.uniform.clone())]));
            c.PSSetConstantBuffers(0, Some(&[Some(b.uniform.clone())]));
            c.PSSetSamplers(0, Some(&[Some(b.sampler.clone())]));
        }
    }

    /// Part of the monitor in texels, widened to whole ones.
    fn texels(&self, r: &RECT) -> RECT {
        let d = self.detail;
        RECT {
            left: (r.left as f32 * d).floor() as i32,
            top: (r.top as f32 * d).floor() as i32,
            right: (r.right as f32 * d).ceil() as i32,
            bottom: (r.bottom as f32 * d).ceil() as i32,
        }
    }

    /// Transparent: the renderer puts the wallpaper there.
    pub fn clear(&self, r: &RECT) {
        unsafe { self.context.ClearView(&self.view, &[0.0; 4], Some(&[self.texels(r)])) };
    }

    /// Draws the part of the picture that lies inside `part`.
    pub fn draw(&self, p: &Picture, part: &RECT) {
        let Some(part) = cut(&p.place, part) else { return };
        let (w, h) = (self.size.0 as f32, self.size.1 as f32);
        // Clip space runs from -1 to 1 and upwards.
        let (x, y) = (p.place.left as f32 / w * 2.0 - 1.0, 1.0 - p.place.top as f32 / h * 2.0);
        let (pw, ph) =
            ((p.place.right - p.place.left) as f32 / w * 2.0, (p.place.bottom - p.place.top) as f32 / h * 2.0);
        let (u, v) = turned(p.rotation);
        let data = [
            [x, y, pw, -ph],
            [u[0] * p.used.0, u[1] * p.used.0, u[2] * p.used.0, 0.0],
            [v[0] * p.used.1, v[1] * p.used.1, v[2] * p.used.1, 0.0],
            [!p.over as u32 as f32, 0.0, 0.0, 0.0],
        ];
        unsafe {
            let c = &self.context;
            c.UpdateSubresource(&self.blit.uniform, 0, None, data.as_ptr() as _, 0, 0);
            c.RSSetScissorRects(Some(&[self.texels(&part)]));
            c.OMSetBlendState(p.over.then_some(&self.blit.over), None, u32::MAX);
            c.PSSetShaderResources(0, Some(&[Some(p.view.clone())]));
            c.Draw(4, 0);
        }
    }

    /// Lets go of the source, which may belong to somebody else.
    pub fn end(&self) {
        unsafe { self.context.PSSetShaderResources(0, Some(&[None])) };
    }
}

/// Texture coordinates of a monitor that is turned: `u = a·x + b·y + c` over the picture as it is seen.
fn turned(r: DXGI_MODE_ROTATION) -> ([f32; 3], [f32; 3]) {
    match r {
        DXGI_MODE_ROTATION_ROTATE90 => ([0.0, 1.0, 0.0], [-1.0, 0.0, 1.0]),
        DXGI_MODE_ROTATION_ROTATE180 => ([-1.0, 0.0, 1.0], [0.0, -1.0, 1.0]),
        DXGI_MODE_ROTATION_ROTATE270 => ([0.0, -1.0, 1.0], [1.0, 0.0, 0.0]),
        _ => ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
    }
}

/// A rectangle of the unturned picture as it is seen on a monitor of `w` by `h` pixels.
pub fn as_seen(r: &RECT, rotation: DXGI_MODE_ROTATION, (w, h): (i32, i32)) -> RECT {
    match rotation {
        DXGI_MODE_ROTATION_ROTATE90 => RECT { left: w - r.bottom, top: r.left, right: w - r.top, bottom: r.right },
        DXGI_MODE_ROTATION_ROTATE180 => {
            RECT { left: w - r.right, top: h - r.bottom, right: w - r.left, bottom: h - r.top }
        }
        DXGI_MODE_ROTATION_ROTATE270 => RECT { left: r.top, top: h - r.right, right: r.bottom, bottom: h - r.left },
        _ => *r,
    }
}

#[cfg(test)]
mod tests {
    use super::super::area;
    use super::*;

    /// The two descriptions of a turned monitor have to agree: where a changed pixel is seen, and which
    /// pixel is fetched for that place.
    #[test]
    fn turned_monitors_fetch_what_changed() {
        for rotation in [
            DXGI_MODE_ROTATION_IDENTITY,
            DXGI_MODE_ROTATION_ROTATE90,
            DXGI_MODE_ROTATION_ROTATE180,
            DXGI_MODE_ROTATION_ROTATE270,
        ] {
            let upright = matches!(rotation, DXGI_MODE_ROTATION_IDENTITY | DXGI_MODE_ROTATION_ROTATE180);
            let seen = if upright { (1920, 1080) } else { (1080, 1920) };
            let raw = RECT { left: 100, top: 200, right: 140, bottom: 220 };
            let s = as_seen(&raw, rotation, seen);
            assert_eq!(area(&s), 800);
            let (x, y) =
                ((s.left + s.right) as f32 * 0.5 / seen.0 as f32, (s.top + s.bottom) as f32 * 0.5 / seen.1 as f32);
            let (u, v) = turned(rotation);
            let at = |k: [f32; 3]| k[0] * x + k[1] * y + k[2];
            assert!((at(u) * 1920.0 - 120.0).abs() < 0.01, "{rotation:?}");
            assert!((at(v) * 1080.0 - 210.0).abs() < 0.01, "{rotation:?}");
        }
    }
}
