//! Installed applications: the same list the Start menu shows, with icons and launching.

use crate::renderer::icons::{IconPixels, SIZE};
use crate::utils::hstr;
use std::collections::HashMap;
use windows::Win32::Foundation::{PROPERTYKEY, SIZE as WSIZE};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::EnhancedStorage::{PKEY_Link_Arguments, PKEY_Link_TargetParsingPath};
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, HICON};
use windows::core::{Interface, PCWSTR, PWSTR, Result};

#[derive(Clone, Debug, PartialEq)]
pub struct InstalledApp {
    /// Name inside `shell:AppsFolder`, usually the application user model id.
    pub id: String,
    pub name: String,
    /// Lower-case path of the program, when the entry is a classic shortcut.
    pub target: Option<String>,
    /// Arguments of the shortcut. Web apps share the program of their browser and differ only here.
    pub args: String,
}

fn take(p: PWSTR) -> String {
    unsafe {
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as _));
        s
    }
}

pub fn list() -> Vec<InstalledApp> {
    let mut out: Vec<InstalledApp> = Vec::with_capacity(200);
    let _ = unsafe { collect(&mut out) };
    out.sort_by_key(|a| crate::utils::fold(&a.name));
    out.dedup_by(|a, b| a.id == b.id);
    out
}

unsafe fn collect(out: &mut Vec<InstalledApp>) -> Result<()> {
    unsafe {
        let folder: IShellItem = SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)?;
        let items: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
        loop {
            let mut one = [None];
            let mut got = 0;
            if items.Next(&mut one, Some(&mut got)).is_err() || got == 0 {
                return Ok(());
            }
            let Some(item) = one[0].take() else { continue };
            let (Ok(name), Ok(id)) =
                (item.GetDisplayName(SIGDN_NORMALDISPLAY), item.GetDisplayName(SIGDN_PARENTRELATIVEPARSING))
            else {
                continue;
            };
            let (name, id) = (take(name), take(id));
            let text = |key: &PROPERTYKEY| item.cast::<IShellItem2>().and_then(|i| i.GetString(key)).ok().map(take);
            let target = text(&PKEY_Link_TargetParsingPath).map(|s| s.to_lowercase());
            if is_program(&id, &name, target.as_deref()) {
                let args = text(&PKEY_Link_Arguments).unwrap_or_default();
                out.push(InstalledApp { id, name, target, args });
            }
        }
    }
}

/// The Start menu folder also holds manuals, web links and uninstallers.
fn is_program(id: &str, name: &str, target: Option<&str>) -> bool {
    let lower = name.to_lowercase();
    if lower.starts_with("uninstall") || lower.ends_with(" uninstall") || lower.starts_with("désinstaller") {
        return false;
    }
    if id.starts_with("http://") || id.starts_with("https://") {
        return false;
    }
    match target.and_then(|t| t.rsplit_once('.')).map(|(_, e)| e) {
        Some(ext) => !matches!(ext, "txt" | "url" | "html" | "htm" | "chm" | "pdf" | "rtf" | "md" | "ini"),
        None => true,
    }
}

/// Lookup by application id or program path.
#[derive(Default)]
pub struct Index {
    pub list: Vec<InstalledApp>,
    by_id: HashMap<String, usize>,
    by_target: HashMap<String, usize>,
}

impl Index {
    pub fn new(list: Vec<InstalledApp>) -> Self {
        let mut by_id = HashMap::new();
        let mut by_target = HashMap::new();
        for (i, a) in list.iter().enumerate() {
            by_id.insert(a.id.to_lowercase(), i);
            if let Some(t) = &a.target {
                // The plain shortcut stands for the program, then the shortest name: "Word" wins over
                // "Word (safe mode)" and over a web app that merely runs in it.
                let e = by_target.entry(t.clone()).or_insert(i);
                let rank = |a: &InstalledApp| (!a.args.is_empty(), a.name.len());
                if rank(&list[*e]) > rank(a) {
                    *e = i;
                }
            }
        }
        Self { list, by_id, by_target }
    }

    pub fn by_id(&self, id: &str) -> Option<&InstalledApp> {
        self.by_id.get(&id.to_lowercase()).map(|i| &self.list[*i])
    }

    pub fn by_target(&self, path: &str) -> Option<&InstalledApp> {
        self.by_target.get(&path.to_lowercase()).map(|i| &self.list[*i])
    }

    /// The application whose folder contains a helper program, such as the window process of Steam.
    pub fn by_folder(&self, path: &str) -> Option<&InstalledApp> {
        let path = path.to_lowercase();
        let mut dir = path.rsplit_once('\\')?.0;
        // Three levels up at most, and never into folders that many programs share.
        for _ in 0..4 {
            if dir.matches('\\').count() < 2 || dir.ends_with("\\programs") || dir.starts_with("c:\\windows") {
                return None;
            }
            let mut inside = self.by_target.iter().filter(|(t, _)| t.rsplit_once('\\').is_some_and(|(d, _)| d == dir));
            match (inside.next(), inside.next()) {
                (Some((_, i)), None) => return Some(&self.list[*i]),
                (Some(_), Some(_)) => return None,
                _ => {}
            }
            dir = dir.rsplit_once('\\')?.0;
        }
        None
    }
}

/// `id` is an AppsFolder entry or an absolute program path.
pub fn shell_path(id: &str) -> String {
    if id.contains(":\\") { id.to_owned() } else { format!("shell:AppsFolder\\{id}") }
}

pub fn launch(id: &str) -> std::result::Result<(), String> {
    super::shell::open(&shell_path(id))
}

/// Programs pinned to the native taskbar with their arguments, so the dock starts out familiar.
pub fn taskbar_pins() -> Vec<(String, String)> {
    let Some(base) = std::env::var_os("APPDATA") else { return Vec::new() };
    let dir = std::path::Path::new(&base).join("Microsoft\\Internet Explorer\\Quick Launch\\User Pinned\\TaskBar");
    let Ok(read) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut links: Vec<_> =
        read.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "lnk")).collect();
    links.sort_by_key(|p| std::fs::metadata(p).and_then(|m| m.created()).ok());
    links.iter().filter_map(|p| resolve_link(p)).collect()
}

/// Where a shortcut leads to.
pub fn link_target(path: &std::path::Path) -> Option<String> {
    resolve_link(path).map(|l| l.0)
}

fn resolve_link(path: &std::path::Path) -> Option<(String, String)> {
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        let file: IPersistFile = link.cast().ok()?;
        file.Load(&hstr(path.to_string_lossy()), STGM_READ).ok()?;
        let mut b = [0u16; 520];
        link.GetPath(&mut b, std::ptr::null_mut(), 0).ok()?;
        let s = crate::utils::from_wide(&b);
        let mut a = [0u16; 1024];
        let _ = link.GetArguments(&mut a);
        (!s.is_empty()).then(|| (s, crate::utils::from_wide(&a)))
    }
}

/// Icon of an application, file or folder.
pub fn load_icon(path: &str) -> Option<IconPixels> {
    unsafe {
        let f: IShellItemImageFactory = SHCreateItemFromParsingName(&hstr(path), None).ok()?;
        let bmp = f.GetImage(WSIZE { cx: 256, cy: 256 }, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK).ok()?;
        let out = bitmap_pixels(bmp);
        let _ = DeleteObject(bmp.into());
        out.and_then(|(w, h, px)| normalise(w, h, &px)).map(IconPixels::new)
    }
}

/// Icon from a resource reference such as `%windir%\system32\mmres.dll,-3010`.
pub fn load_resource_icon(reference: &str) -> Option<IconPixels> {
    unsafe {
        let (file, index) = reference.rsplit_once(',')?;
        let index: i32 = index.trim().parse().ok()?;
        let mut full = [0u16; 520];
        windows::Win32::System::Environment::ExpandEnvironmentStringsW(
            &hstr(file.trim_start_matches('@')),
            Some(&mut full),
        );
        let mut icon = HICON::default();
        SHDefExtractIconW(PCWSTR(full.as_ptr()), index, 0, Some(&mut icon), None, 256).ok().ok()?;
        let out = icon_pixels(icon);
        let _ = DestroyIcon(icon);
        out.map(IconPixels::new)
    }
}

/// Premultiplied pixels of an icon in the size of the atlas.
pub fn icon_pixels(icon: HICON) -> Option<Vec<u8>> {
    unsafe {
        let mut info = Default::default();
        windows::Win32::UI::WindowsAndMessaging::GetIconInfo(icon, &mut info).ok()?;
        let out = bitmap_pixels(info.hbmColor);
        let _ = DeleteObject(info.hbmColor.into());
        let _ = DeleteObject(info.hbmMask.into());
        // Icons store straight alpha.
        let (w, h, mut px) = out?;
        for p in px.as_chunks_mut::<4>().0 {
            for c in 0..3 {
                p[c] = (p[c] as u32 * p[3] as u32 / 255) as u8;
            }
        }
        normalise(w, h, &px)
    }
}

fn bitmap_pixels(bmp: HBITMAP) -> Option<(usize, usize, Vec<u8>)> {
    unsafe {
        let mut b = BITMAP::default();
        if GetObjectW(bmp.into(), size_of::<BITMAP>() as i32, Some(&mut b as *mut _ as *mut _)) == 0 {
            return None;
        }
        let (w, h) = (b.bmWidth as usize, b.bmHeight.unsigned_abs() as usize);
        let mut bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w as i32,
                biHeight: -(h as i32),
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut px = vec![0u8; w * h * 4];
        let dc = GetDC(None);
        let n = GetDIBits(dc, bmp, 0, h as u32, Some(px.as_mut_ptr() as _), &mut bi, DIB_RGB_COLORS);
        ReleaseDC(None, dc);
        if n == 0 {
            return None;
        }
        let opaque = px.as_chunks::<4>().0.iter().all(|p| p[3] == 0);
        for p in px.as_chunks_mut::<4>().0 {
            p.swap(0, 2);
            if opaque {
                p[3] = 255;
            }
        }
        Some((w, h, px))
    }
}

/// Width of the thin frame Windows draws around old icons that are much too small. 0 when there is none.
fn frame(w: usize, h: usize, px: &[u8]) -> usize {
    const REACH: usize = 6;
    if w < 64 || h < 64 {
        return 0;
    }
    let clear = |x: usize, y: usize| px[(y * w + x) * 4 + 3] <= 12;
    let ring = |d: usize| {
        (d..w - d).all(|x| clear(x, d) && clear(x, h - 1 - d)) && (d..h - d).all(|y| clear(d, y) && clear(w - 1 - d, y))
    };
    // Something at the very edge, and nothing right behind it.
    if (0..3).all(ring) || !(REACH..REACH + 4).all(ring) { 0 } else { REACH }
}

/// Crops the empty border and scales to the atlas size, so that all icons have the same optical size.
fn normalise(w: usize, h: usize, px: &[u8]) -> Option<Vec<u8>> {
    let edge = frame(w, h, px);
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
    for y in edge..h - edge {
        for x in edge..w - edge {
            if px[(y * w + x) * 4 + 3] > 12 {
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x + 1);
                y1 = y1.max(y + 1);
            }
        }
    }
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    let side = (x1 - x0).max(y1 - y0) as f32;
    let (cx, cy) = ((x0 + x1) as f32 * 0.5, (y0 + y1) as f32 * 0.5);
    let (left, top) = (cx - side * 0.5, cy - side * 0.5);
    let n = SIZE as usize;
    let step = side / n as f32;
    // Area average when shrinking, bilinear when enlarging.
    let taps = if side < 100.0 { 4 } else { (step * 2.0).ceil().clamp(2.0, 8.0) as usize };
    let mut out = vec![0u8; n * n * 4];
    // Old icons have hard steps along their edges. A wider kernel hides them when they are enlarged.
    let spread = if side < 100.0 { 0.75 } else { 0.0 };
    let sample = |x: f32, y: f32| -> [f32; 4] {
        let (fx, fy) = (x - 0.5, y - 0.5);
        let (ix, iy) = (fx.floor(), fy.floor());
        let (tx, ty) = (fx - ix, fy - iy);
        let at = |x: f32, y: f32| -> [f32; 4] {
            if x < 0.0 || y < 0.0 || x >= w as f32 || y >= h as f32 {
                return [0.0; 4];
            }
            let i = (y as usize * w + x as usize) * 4;
            std::array::from_fn(|c| px[i + c] as f32)
        };
        let (a, b, c, d) = (at(ix, iy), at(ix + 1.0, iy), at(ix, iy + 1.0), at(ix + 1.0, iy + 1.0));
        std::array::from_fn(|i| (a[i] * (1.0 - tx) + b[i] * tx) * (1.0 - ty) + (c[i] * (1.0 - tx) + d[i] * tx) * ty)
    };
    for y in 0..n {
        for x in 0..n {
            let mut sum = [0.0f32; 4];
            for j in 0..taps {
                for i in 0..taps {
                    let (u, v) = ((i as f32 + 0.5) / taps as f32, (j as f32 + 0.5) / taps as f32);
                    let s = sample(
                        left + (x as f32 + u) * step + (u - 0.5) * spread * 2.0,
                        top + (y as f32 + v) * step + (v - 0.5) * spread * 2.0,
                    );
                    for c in 0..4 {
                        sum[c] += s[c];
                    }
                }
            }
            for c in 0..4 {
                out[(y * n + x) * 4 + c] = (sum[c] / (taps * taps) as f32).round().min(255.0) as u8;
            }
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helpers_are_filtered_out() {
        assert!(is_program("Microsoft.WindowsTerminal_8wekyb3d8bbwe!App", "Terminal", None));
        assert!(is_program("x", "Paint", Some("c:\\windows\\paint.exe")));
        assert!(!is_program("x", "Uninstall Foo", Some("c:\\foo\\unins.exe")));
        assert!(!is_program("x", "Read me", Some("c:\\foo\\readme.txt")));
        assert!(!is_program("https://example.org", "Website", None));
    }

    #[test]
    fn index_finds_by_id_and_path() {
        let a = |id: &str, name: &str, t: Option<&str>| InstalledApp {
            id: id.into(),
            name: name.into(),
            target: t.map(Into::into),
            args: String::new(),
        };
        let i = Index::new(vec![
            a("Chrome", "Chrome Safe Mode", Some("c:\\c.exe")),
            a("Chrome2", "Chrome", Some("c:\\c.exe")),
        ]);
        assert_eq!(i.by_target("C:\\C.EXE").unwrap().name, "Chrome");
        assert_eq!(i.by_id("CHROME").unwrap().name, "Chrome Safe Mode");
        assert!(i.by_id("nope").is_none());

        let web = InstalledApp { args: "--app=chat".into(), ..a("W", "Chat", Some("c:\\b\\browser.exe")) };
        let steam = a("S", "Steam", Some("c:\\p\\steam\\steam.exe"));
        let i = Index::new(vec![web, a("B", "Browser", Some("c:\\b\\browser.exe")), steam]);
        assert_eq!(i.by_target("c:\\b\\browser.exe").unwrap().id, "B");
        assert_eq!(i.by_folder("C:\\P\\Steam\\bin\\cef\\helper.exe").unwrap().id, "S");
        assert!(i.by_folder("c:\\other\\tool\\x.exe").is_none());
    }

    #[test]
    fn small_icons_are_cropped_and_enlarged() {
        let (w, h) = (64, 64);
        let mut px = vec![0u8; w * h * 4];
        for y in 24..40 {
            for x in 24..40 {
                px[(y * w + x) * 4..][..4].copy_from_slice(&[200, 100, 50, 255]);
            }
        }
        let out = normalise(w, h, &px).unwrap();
        let mid = (64 * SIZE as usize + 64) * 4;
        assert_eq!(&out[mid..mid + 4], &[200, 100, 50, 255]);
        // A frame around the whole changes nothing.
        for i in 0..w {
            for (x, y) in [(i, 0), (i, h - 1), (0, i), (w - 1, i)] {
                px[(y * w + x) * 4..][..4].copy_from_slice(&[90, 90, 90, 255]);
            }
        }
        assert!(normalise(w, h, &px).unwrap() == out);
        assert!(normalise(4, 4, &[0; 64]).is_none());
    }
}
