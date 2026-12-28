use std::{ffi, mem, slice};

use skia_bindings::SkTextEncoding;

use crate::GlyphId;

#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug, Default)]
#[repr(i32)]
pub enum TextEncoding {
    /// Uses bytes to represent UTF-8 or ASCII.
    #[default]
    UTF8 = SkTextEncoding::kUTF8 as _,
    /// Uses two byte words to represent most of Unicode.
    UTF16 = SkTextEncoding::kUTF16 as _,
    /// Uses four byte words to represent all of Unicode.
    UTF32 = SkTextEncoding::kUTF32 as _,
    // TODO: enum rewriter: ID -> Id
    /// Uses two byte words to represent glyph indices.
    GlyphId = SkTextEncoding::kGlyphID as _,
}

native_transmutable!(SkTextEncoding, TextEncoding);

/// Text in one of the encodings that Skia reads, or a list of glyphs.
///
/// Functions that expect `EncodedText` may be passed `String`, `&String`, or `&str` representing
/// UTF-8 encoded text, and `&[char]` representing UTF-32 encoded text. In addition to that,
/// `&[u16]`, `[u16]`, or `&[GlyphId]`, `[GlyphId]`, are interpreted as `GlyphId` slices.
///
/// To use UTF16 or UTF32 encoded integers, use [`as_utf16_unchecked`] or [`as_utf32_unchecked`].
pub trait EncodedText {
    /// Returns the text together with its encoding.
    fn encoded(&self) -> EncodedTextRef<'_>;
}

/// Borrowed text and its encoding.
///
/// Skia reads text without a check, so each variant admits only valid text.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
#[non_exhaustive]
pub enum EncodedTextRef<'a> {
    Utf8(&'a str),
    Utf16(Utf16Text<'a>),
    Utf32(&'a [char]),
    GlyphIds(&'a [GlyphId]),
}

impl EncodedTextRef<'_> {
    /// Returns the address of the text, its size in bytes, and its encoding, as Skia expects them.
    pub(crate) fn as_raw(&self) -> (*const ffi::c_void, usize, TextEncoding) {
        fn raw<T>(slice: &[T]) -> (*const ffi::c_void, usize) {
            (slice.as_ptr().cast(), mem::size_of_val(slice))
        }

        let ((ptr, size), encoding) = match self {
            Self::Utf8(text) => (raw(text.as_bytes()), TextEncoding::UTF8),
            Self::Utf16(text) => (raw(text.0), TextEncoding::UTF16),
            Self::Utf32(text) => (raw(text), TextEncoding::UTF32),
            Self::GlyphIds(glyphs) => (raw(glyphs), TextEncoding::GlyphId),
        };
        (ptr, size, encoding)
    }
}

/// Text that is known to be valid UTF-16.
///
/// Rust has no such type, and a plain `&[u16]` stands for glyphs. Create one with
/// [`as_utf16_unchecked`].
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub struct Utf16Text<'a>(&'a [u16]);

/// Treat a `&[u16]` as UTF16 encoded text.
///
/// # Safety
///
/// The slice must be valid UTF16, because Skia reads past its end otherwise.
pub unsafe fn as_utf16_unchecked(slice: &[u16]) -> Utf16Text<'_> {
    Utf16Text(slice)
}

/// Treat a `&[u32]` as UTF32 encoded text.
///
/// # Safety
///
/// Every element must be a valid [`char`].
pub unsafe fn as_utf32_unchecked(slice: &[u32]) -> &[char] {
    unsafe { slice::from_raw_parts(slice.as_ptr().cast::<char>(), slice.len()) }
}

impl EncodedText for Utf16Text<'_> {
    fn encoded(&self) -> EncodedTextRef<'_> {
        EncodedTextRef::Utf16(*self)
    }
}

impl EncodedText for &[char] {
    fn encoded(&self) -> EncodedTextRef<'_> {
        EncodedTextRef::Utf32(self)
    }
}

impl EncodedText for String {
    fn encoded(&self) -> EncodedTextRef<'_> {
        EncodedTextRef::Utf8(self)
    }
}

impl EncodedText for &str {
    fn encoded(&self) -> EncodedTextRef<'_> {
        EncodedTextRef::Utf8(self)
    }
}

impl EncodedText for &[GlyphId] {
    fn encoded(&self) -> EncodedTextRef<'_> {
        EncodedTextRef::GlyphIds(self)
    }
}

impl<const N: usize> EncodedText for [GlyphId; N] {
    fn encoded(&self) -> EncodedTextRef<'_> {
        EncodedTextRef::GlyphIds(self)
    }
}

impl<T: EncodedText> EncodedText for &T {
    fn encoded(&self) -> EncodedTextRef<'_> {
        (**self).encoded()
    }
}

pub type FontHinting = skia_bindings::SkFontHinting;
variant_name!(FontHinting::Full);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_is_in_bytes() {
        let size_of = |text: &dyn EncodedText| text.encoded().as_raw().1;

        assert_eq!(size_of(&"\u{e4}"), 2);
        assert_eq!(size_of(&[0u16, 1u16]), 4);
        assert_eq!(size_of(&[0u16, 1u16].as_slice()), 4);
        assert_eq!(size_of(&unsafe { as_utf16_unchecked(&[0u16, 1u16]) }), 4);
        assert_eq!(size_of(&unsafe { as_utf32_unchecked(&[0u32, 1u32]) }), 8);
    }

    #[test]
    fn usage() {
        test("Hello");
        test("Hello".to_string());
        let x = &"Hello".to_string();
        test(x);
        test(unsafe { as_utf16_unchecked(&[1, 2]) });
        test(unsafe { as_utf32_unchecked(&[1, 2]) });
        test(['a', 'b'].as_slice());
        // glyph Ids
        test([10u16, 11u16]);
        let x = &[10u16, 11u16];
        test(x);
        test([10u16, 11u16].as_slice());

        fn test(_et: impl EncodedText) {}
    }
}
