//! Which fonts the interface uses. San Francisco is the first choice but may only be used where the
//! user has installed it, so it is looked up and never shipped. Next comes Inter, which is part of the
//! program under the SIL Open Font License, then the font of Windows itself.

use crate::config::settings::Typeface;
use crate::renderer::text::Family;
use windows::Win32::Graphics::DirectWrite::*;
use windows::core::{HSTRING, Interface, PCWSTR, Result};

static INTER: &[u8] = include_bytes!("../../assets/fonts/InterVariable.ttf");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Design {
    SanFrancisco,
    Inter,
    Segoe,
}

pub struct Typefaces {
    pub design: Design,
    text: HSTRING,
    display: HSTRING,
    /// Only San Francisco has drawn rounded letters. For the others the corners are rounded later.
    rounded: Option<HSTRING>,
    collection: Option<IDWriteFontCollection2>,
    // Unregistered by its own release, has to outlive the collection.
    _loader: Option<IDWriteInMemoryFontFileLoader>,
}

fn installed(factory: &IDWriteFactory6, name: &str) -> Option<HSTRING> {
    let wide = HSTRING::from(name);
    unsafe {
        let all = factory.GetSystemFontCollection(false, DWRITE_FONT_FAMILY_MODEL_WEIGHT_STRETCH_STYLE).ok()?;
        let (mut index, mut exists) = (0, false.into());
        all.FindFamilyName(PCWSTR(wide.as_ptr()), &mut index, &mut exists).ok()?;
        exists.as_bool().then_some(wide)
    }
}

impl Typefaces {
    pub fn new(factory: &IDWriteFactory6, wish: Typeface) -> Self {
        if wish == Typeface::Auto {
            let text = installed(factory, "SF Pro Text").or_else(|| installed(factory, "SF Pro"));
            let display = installed(factory, "SF Pro Display").or_else(|| installed(factory, "SF Pro"));
            if let (Some(text), Some(display)) = (text.clone().or(display.clone()), display.or(text)) {
                let rounded = installed(factory, "SF Pro Rounded");
                return Self { design: Design::SanFrancisco, text, display, rounded, collection: None, _loader: None };
            }
        }
        if wish != Typeface::Windows {
            match Self::inter(factory) {
                Ok(t) => return t,
                Err(e) => crate::utils::log::warn(format!("the built-in font cannot be used: {}", e.message())),
            }
        }
        Self {
            design: Design::Segoe,
            text: "Segoe UI Variable Text".into(),
            display: "Segoe UI Variable Display".into(),
            rounded: None,
            collection: None,
            _loader: None,
        }
    }

    fn inter(factory: &IDWriteFactory6) -> Result<Self> {
        unsafe {
            let loader = factory.CreateInMemoryFontFileLoader()?;
            factory.RegisterFontFileLoader(&loader)?;
            // With an owner the data is used in place instead of being copied.
            let file =
                loader.CreateInMemoryFontFileReference(factory, INTER.as_ptr() as _, INTER.len() as u32, &loader)?;
            let builder: IDWriteFontSetBuilder1 = factory.CreateFontSetBuilder()?.cast()?;
            builder.AddFontFile(&file)?;
            let set = builder.CreateFontSet()?;
            let collection = factory.CreateFontCollectionFromFontSet(&set, DWRITE_FONT_FAMILY_MODEL_TYPOGRAPHIC)?;
            let names = collection.GetFontFamily(0)?.GetFamilyNames()?;
            let mut name = vec![0u16; names.GetStringLength(0)? as usize + 1];
            names.GetString(0, &mut name)?;
            let name = HSTRING::from(crate::utils::from_wide(&name));
            Ok(Self {
                design: Design::Inter,
                text: name.clone(),
                display: name,
                rounded: None,
                collection: Some(collection),
                _loader: Some(loader),
            })
        }
    }

    pub fn describe(&self) -> &'static str {
        match self.design {
            Design::SanFrancisco => "San Francisco, as installed",
            Design::Inter => "Inter",
            Design::Segoe => "Segoe UI Variable",
        }
    }

    /// Letters of this family have to get their round corners while they are drawn.
    pub fn softens(&self, family: Family) -> bool {
        family == Family::Rounded && self.rounded.is_none()
    }

    /// `size` in logical pixels, `px` in physical ones.
    pub fn format(
        &self,
        factory: &IDWriteFactory6,
        family: Family,
        weight: i32,
        size: f32,
        px: f32,
    ) -> Result<IDWriteTextFormat> {
        let locale = windows::core::w!("en-GB");
        let symbols = HSTRING::from("Segoe Fluent Icons");
        let name = match family {
            Family::Symbols => &symbols,
            Family::Display => &self.display,
            Family::Text => &self.text,
            Family::Rounded => self.rounded.as_ref().unwrap_or(if size >= 19.0 { &self.display } else { &self.text }),
        };
        unsafe {
            if let (Some(c), true) = (&self.collection, family != Family::Symbols) {
                // The optical size keeps small text open and large text tight.
                let axes = [
                    DWRITE_FONT_AXIS_VALUE { axisTag: DWRITE_FONT_AXIS_TAG_WEIGHT, value: weight as f32 },
                    DWRITE_FONT_AXIS_VALUE {
                        axisTag: DWRITE_FONT_AXIS_TAG_OPTICAL_SIZE,
                        value: size.clamp(14.0, 32.0),
                    },
                ];
                return factory.CreateTextFormat(name, c, &axes, px, locale)?.cast();
            }
            let f: &IDWriteFactory = factory;
            f.CreateTextFormat(
                name,
                None,
                DWRITE_FONT_WEIGHT(weight),
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                px,
                locale,
            )
        }
    }

    /// Extra space after each letter, in logical pixels.
    pub fn tracking(&self, family: Family, size: f32) -> f32 {
        if family == Family::Symbols {
            return 0.0;
        }
        match self.design {
            // The values Apple publishes for the two cuts.
            Design::SanFrancisco if family == Family::Text => {
                const T: [(f32, f32); 9] = [
                    (9.0, 0.16),
                    (10.0, 0.12),
                    (11.0, 0.06),
                    (12.0, 0.0),
                    (13.0, -0.08),
                    (14.0, -0.15),
                    (15.0, -0.23),
                    (16.0, -0.31),
                    (17.0, -0.43),
                ];
                T.windows(2).find(|w| size <= w[1].0).map_or(-0.43, |w| {
                    let t = ((size - w[0].0) / (w[1].0 - w[0].0)).clamp(0.0, 1.0);
                    w[0].1 + (w[1].1 - w[0].1) * t
                })
            }
            Design::SanFrancisco => 0.36,
            // Inter runs a little wider than San Francisco. This closes the gap size by size.
            Design::Inter => (-0.0223 + 0.185 * (-0.1745 * size).exp()) * size,
            Design::Segoe => 0.0,
        }
    }

    /// San Francisco and Inter have weights between the usual steps; the interface uses Apple's.
    pub fn weight(&self, w: i32) -> i32 {
        match (self.design, w) {
            (Design::Inter, 600) => 590,
            (Design::Inter, 500) => 510,
            (Design::Inter, 700) => 680,
            _ => w,
        }
    }
}
