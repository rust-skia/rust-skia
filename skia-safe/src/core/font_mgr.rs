//! Provides access to the available font families and matches typefaces by family name, style,
//! and character (fallback).

use skia_bindings::{self as sb, SkFontMgr, SkFontStyleSet, SkRefCntBase};
use std::{ffi::CString, fmt, mem, os::raw::c_char, ptr};

use crate::{
    Data, FontStyle, Typeface, Unichar, font_arguments,
    interop::{self, DynamicMemoryWStream},
    prelude::*,
};

pub mod request {
    //! Helpers for matching fonts by character and variation model, used for font fallback.
    use skia_bindings::{self as sb, SkFontMgr_Request_CMapEntry};

    use crate::{FontStyle, Unichar, font_arguments, prelude::*};

    #[derive(Copy, Clone, PartialEq, Eq, Default, Debug)]
    #[repr(C)]
    pub struct CMapEntry {
        pub character: Unichar,
        /// Zero for default variation.
        pub variation: Unichar,
    }

    native_transmutable!(SkFontMgr_Request_CMapEntry, CMapEntry);

    pub fn font_style_from_model(
        model: &[font_arguments::variation_position::Coordinate],
    ) -> FontStyle {
        FontStyle::construct(|font_style| unsafe {
            sb::C_SkFontMgr_Request_fontStyleFromModel(
                model.native().as_ptr(),
                model.len(),
                font_style,
            )
        })
    }

    pub fn model_from_font_style(
        font_style: FontStyle,
    ) -> [font_arguments::variation_position::Coordinate; 4] {
        let mut model = [font_arguments::variation_position::Coordinate::default(); 4];
        unsafe {
            sb::C_SkFontMgr_Request_SetModel(font_style.native(), model.native_mut().as_mut_ptr())
        }
        model
    }
}

#[derive(Clone, Debug, Default)]
pub struct Request<'a> {
    pub cmap_entries: &'a [request::CMapEntry],
    /// `bcp_47[0]` is the least significant fallback, `bcp_47[bcp_47.len() - 1]` is the most
    /// significant. If no specified `bcp_47` codes match any font with the requested character will
    /// be matched.
    pub bcp_47: &'a [&'a str],
    pub family_name: Option<&'a str>,
    pub model: &'a [font_arguments::variation_position::Coordinate],
    pub synthetic_bold: Option<bool>,
    pub synthetic_oblique: Option<bool>,
}

pub type FontStyleSet = RCHandle<SkFontStyleSet>;

impl NativeBase<SkRefCntBase> for SkFontStyleSet {}

impl NativeRefCountedBase for SkFontStyleSet {
    type Base = SkRefCntBase;
}

impl Default for FontStyleSet {
    fn default() -> Self {
        FontStyleSet::new_empty()
    }
}

impl fmt::Debug for FontStyleSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FontStyleSet").finish()
    }
}

impl FontStyleSet {
    pub fn count(&self) -> usize {
        unsafe {
            sb::C_SkFontStyleSet_count(self.native_mut_force())
                .try_into()
                .unwrap()
        }
    }

    /// Returns the style at `index` and its name, or `None` for the name if the font has none.
    ///
    /// # Panics
    ///
    /// Panics if `index` is not less than [`Self::count()`].
    pub fn style(&self, index: usize) -> (FontStyle, Option<String>) {
        assert!(index < self.count());

        let mut font_style = FontStyle::default();
        let mut style = interop::String::default();
        unsafe {
            sb::C_SkFontStyleSet_getStyle(
                self.native_mut_force(),
                index.try_into().unwrap(),
                font_style.native_mut(),
                style.native_mut(),
            )
        }

        let style = style.as_str();
        // Note: Android's FontMgr returns empty style names.
        let name = (!style.is_empty()).then(|| style.into());

        (font_style, name)
    }

    /// Returns the typeface at `index`, or `None` if it can't be created.
    ///
    /// # Panics
    ///
    /// Panics if `index` is not less than [`Self::count()`].
    pub fn new_typeface(&self, index: usize) -> Option<Typeface> {
        assert!(index < self.count());

        Typeface::from_ptr(unsafe {
            sb::C_SkFontStyleSet_createTypeface(self.native_mut_force(), index.try_into().unwrap())
        })
    }

    pub fn match_style(&self, pattern: FontStyle) -> Option<Typeface> {
        Typeface::from_ptr(unsafe {
            sb::C_SkFontStyleSet_matchStyle(self.native_mut_force(), pattern.native())
        })
    }

    pub fn new_empty() -> Self {
        FontStyleSet::from_ptr(unsafe { sb::C_SkFontStyleSet_CreateEmpty() }).unwrap()
    }
}

pub type FontMgr = RCHandle<SkFontMgr>;

impl NativeBase<SkRefCntBase> for SkFontMgr {}

impl NativeRefCountedBase for SkFontMgr {
    type Base = SkRefCntBase;
}

impl Default for FontMgr {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for FontMgr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names: Vec<_> = self.family_names().collect();
        f.debug_struct("FontMgr")
            .field("family_names", &names)
            .finish()
    }
}

impl FontMgr {
    // Deprecated by Skia, but we continue to support it. This returns a font manager with
    // system fonts for the current platform.
    pub fn new() -> Self {
        FontMgr::from_ptr(unsafe { sb::C_SkFontMgr_NewSystem() }).unwrap()
    }

    /// Returns an empty font manager without any typeface dependencies.
    pub fn empty() -> Self {
        FontMgr::from_ptr(unsafe { sb::C_SkFontMgr_RefEmpty() }).unwrap()
    }

    /// Returns a FreeType font manager without any fonts, which creates typefaces from font data
    /// with [`Self::new_from_data()`]. This avoids scanning system fonts when they are not
    /// required.
    ///
    /// Returns `None` on platforms where Skia is not compiled with FreeType: the Apple platforms
    /// and Windows, unless the feature `freetype-alongside-native` builds FreeType on macOS and
    /// Windows.
    pub fn custom_empty() -> Option<Self> {
        FontMgr::from_ptr(unsafe { sb::C_SkFontMgr_NewCustomEmpty() })
    }

    pub fn count_families(&self) -> usize {
        unsafe { self.native().countFamilies().try_into().unwrap() }
    }

    pub fn family_name(&self, index: usize) -> String {
        assert!(index < self.count_families());
        let mut family_name = interop::String::default();
        unsafe {
            self.native()
                .getFamilyName(index.try_into().unwrap(), family_name.native_mut())
        }
        family_name.as_str().into()
    }

    pub fn family_names(&self) -> impl Iterator<Item = String> + use<'_> {
        (0..self.count_families()).map(move |i| self.family_name(i))
    }

    #[deprecated(since = "0.41.0", note = "Use new_style_set")]
    pub fn new_styleset(&self, index: usize) -> FontStyleSet {
        self.new_style_set(index)
    }

    pub fn new_style_set(&self, index: usize) -> FontStyleSet {
        assert!(index < self.count_families());
        FontStyleSet::from_ptr(unsafe {
            sb::C_SkFontMgr_createStyleSet(self.native(), index.try_into().unwrap())
        })
        .unwrap()
    }

    /// Will return an empty set if the name is not found.
    ///
    /// It is possible that this will return a style set not accessible from
    /// [`Self::new_style_set()`] due to hidden or auto-activated fonts.
    pub fn match_family(&self, family_name: impl AsRef<str>) -> FontStyleSet {
        let family_name = CString::new(family_name.as_ref()).unwrap();
        FontStyleSet::from_ptr(unsafe {
            sb::C_SkFontMgr_matchFamily(self.native(), family_name.as_ptr())
        })
        .unwrap()
    }

    /// Find the closest matching typeface to the specified family name and style and return a ref
    /// to it. Returns `None` if no 'good' match is found.
    ///
    /// It is possible that this will return a style set not accessible from
    /// [`Self::new_style_set()`] or [`Self::match_family()`] due to hidden or auto-activated fonts.
    pub fn match_family_style(
        &self,
        family_name: impl AsRef<str>,
        style: FontStyle,
    ) -> Option<Typeface> {
        let family_name = CString::new(family_name.as_ref()).unwrap();
        Typeface::from_ptr(unsafe {
            sb::C_SkFontMgr_matchFamilyStyle(self.native(), family_name.as_ptr(), style.native())
        })
    }

    // TODO: support IntoIterator / AsRef<str> for bcp_47?
    /// Use the system fallback to find a typeface for the given character.
    /// Note that `bcp_47` is a combination of ISO 639, 15924, and 3166-1 codes,
    /// so it is fine to just pass a ISO 639 here.
    ///
    /// Returns `None` if no family can be found for the character
    /// in the system fallback.
    ///
    /// `bcp_47[0]` is the least significant fallback, `bcp_47[bcp_47.len() - 1]` is the most
    /// significant. If no specified `bcp_47` codes match, any font with the requested character
    /// will be matched.
    pub fn match_family_style_character(
        &self,
        family_name: impl AsRef<str>,
        style: FontStyle,
        bcp_47: &[&str],
        character: Unichar,
    ) -> Option<Typeface> {
        let family_name = CString::new(family_name.as_ref()).unwrap();
        // Create backing store for the pointer array.
        let bcp_47: Vec<CString> = bcp_47.iter().map(|s| CString::new(*s).unwrap()).collect();
        // Note: mutability needed to comply to the C type "const char* bcp47[]".
        let mut bcp_47: Vec<*const c_char> = bcp_47.iter().map(|cs| cs.as_ptr()).collect();

        Typeface::from_ptr(unsafe {
            sb::C_SkFontMgr_matchFamilyStyleCharacter(
                self.native(),
                family_name.as_ptr(),
                style.native(),
                bcp_47.as_mut_ptr(),
                bcp_47.len().try_into().unwrap(),
                character,
            )
        })
    }

    /// The family name must strongly match, everything else is tie breakers.
    pub fn match_request(&self, request: &Request<'_>) -> Option<Typeface> {
        with_ffi_request(request, |ffi_request| {
            Typeface::from_ptr(unsafe { sb::C_SkFontMgr_match(self.native(), ffi_request) })
        })
    }

    /// The first cmap entry must match. Then matched by [`Request::bcp_47`], then
    /// [`Request::family_name`], then [`Request::model`] (italic, slant, width, weight), with
    /// synthetics allowed or not.
    pub fn fallback(&self, request: &Request<'_>) -> Option<Typeface> {
        with_ffi_request(request, |ffi_request| {
            Typeface::from_ptr(unsafe { sb::C_SkFontMgr_fallback(self.native(), ffi_request) })
        })
    }

    pub fn fallback_request(&self, request: &Request<'_>) -> Option<Typeface> {
        self.fallback(request)
    }

    #[deprecated(since = "0.35.0", note = "Removed without replacement")]
    pub fn match_face_style(&self, _typeface: impl AsRef<Typeface>, _style: FontStyle) -> ! {
        panic!("Removed without replacement")
    }

    /// Create a typeface for the specified data and TTC index (pass `None` for none), or `None`
    /// if the data is not recognized.
    pub fn new_from_data(&self, data: Data, ttc_index: impl Into<Option<u32>>) -> Option<Typeface> {
        Typeface::from_ptr(unsafe {
            sb::C_SkFontMgr_makeFromData(
                self.native(),
                data.into_ptr(),
                ttc_index.into().unwrap_or_default().try_into().unwrap(),
            )
        })
    }

    /// Create a typeface for the specified bytes and TTC index (pass `None` for none), or `None`
    /// if the bytes are not recognized.
    pub fn new_from_bytes(
        &self,
        bytes: &[u8],
        ttc_index: impl Into<Option<u32>>,
    ) -> Option<Typeface> {
        let mut stream = DynamicMemoryWStream::from_bytes(bytes);
        let mut stream = stream.detach_as_stream();
        Typeface::from_ptr(unsafe {
            let stream_ptr = stream.native_mut() as *mut _;
            // makeFromStream takes ownership of the stream, so don't drop it.
            mem::forget(stream);
            sb::C_SkFontMgr_makeFromStream(
                self.native(),
                stream_ptr,
                ttc_index.into().unwrap_or_default().try_into().unwrap(),
            )
        })
    }

    pub fn legacy_make_typeface<'a>(
        &self,
        family_name: impl Into<Option<&'a str>>,
        style: FontStyle,
    ) -> Option<Typeface> {
        let family_name: Option<CString> = family_name
            .into()
            .and_then(|family_name| CString::new(family_name).ok());

        Typeface::from_ptr(unsafe {
            sb::C_SkFontMgr_legacyMakeTypeface(
                self.native(),
                family_name
                    .as_ref()
                    .map(|n| n.as_ptr())
                    .unwrap_or(ptr::null()),
                style.into_native(),
            )
        })
    }

    // TODO: makeFromStream(.., ttcIndex).
}

fn with_ffi_request<T>(request: &Request<'_>, f: impl FnOnce(&sb::C_SkFontMgr_Request) -> T) -> T {
    let family_name = request
        .family_name
        .and_then(|family_name| CString::new(family_name).ok());
    let bcp_47: Vec<CString> = request
        .bcp_47
        .iter()
        .map(|s| CString::new(*s).unwrap())
        .collect();
    let mut bcp_47_ptrs: Vec<*const c_char> = bcp_47.iter().map(|cs| cs.as_ptr()).collect();
    let bcp_47_ptr = if bcp_47_ptrs.is_empty() {
        ptr::null_mut()
    } else {
        bcp_47_ptrs.as_mut_ptr()
    };

    let ffi_request = sb::C_SkFontMgr_Request {
        cmapEntries: request.cmap_entries.native().as_ptr(),
        cmapEntryCount: request.cmap_entries.len(),
        bcp47: bcp_47_ptr,
        bcp47Count: bcp_47_ptrs.len(),
        familyName: family_name
            .as_ref()
            .map(|n| n.as_ptr())
            .unwrap_or(ptr::null()),
        model: request.model.native().as_ptr(),
        modelCount: request.model.len(),
        syntheticBold: option_bool_to_ffi(request.synthetic_bold),
        syntheticOblique: option_bool_to_ffi(request.synthetic_oblique),
    };

    f(&ffi_request)
}

fn option_bool_to_ffi(value: Option<bool>) -> i32 {
    match value {
        Some(true) => 1,
        Some(false) => 0,
        None => -1,
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        FontMgr, FontStyle,
        font_mgr::{Request, request},
    };

    #[test]
    #[serial_test::serial]
    fn create_all_typefaces() {
        let font_mgr = FontMgr::default();
        let families = font_mgr.count_families();
        println!("FontMgr families: {families}");
        // This test requires that the default system font manager returns at least one family for now.
        assert!(families > 0);
        // Print all family names and styles
        for i in 0..families {
            let name = font_mgr.family_name(i);
            println!("font_family: {name}");
            let style_set = font_mgr.new_style_set(i);
            for style_index in 0..style_set.count() {
                let (_, style_name) = style_set.style(style_index);
                if let Some(style_name) = style_name {
                    println!("  style: {style_name}");
                }
                let face = style_set.new_typeface(style_index);
                drop(face);
            }
        }
    }

    #[test]
    fn request_apis_accept_default_request() {
        let font_mgr = FontMgr::empty();
        let request = Request::default();

        let _ = font_mgr.match_request(&request);
        let _ = font_mgr.fallback(&request);

        let _ = request::font_style_from_model(&[]);
        let _ = request::model_from_font_style(FontStyle::default());
    }

    #[test]
    fn new_typeface_from_data_using_default() {
        let font_mgr = FontMgr::default();
        let default_typeface = font_mgr
            .legacy_make_typeface(None, FontStyle::normal())
            .unwrap();

        // If the underlying platform can provide the existing font data as Data
        // test that it round trips
        if let Some((data, ttc_index)) = default_typeface.to_existing_font_data() {
            let duplicate_face = font_mgr.new_from_data(data, ttc_index);
            assert!(duplicate_face.is_some());
        } else {
            println!("On this platform the default font does not supply existing font data.");
        }
    }
}
