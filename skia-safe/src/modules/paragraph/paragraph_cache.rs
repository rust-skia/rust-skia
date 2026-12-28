use std::fmt;
use std::marker::PhantomData;
use std::ptr::NonNull;

use skia_bindings::{self as sb, skia_textlayout_ParagraphCache};

use crate::textlayout::FontCollection;

/// The cache of laid out paragraphs that belongs to a [`FontCollection`].
///
/// Laying out a paragraph again takes the result from this cache if its text and styles did not
/// change.
pub struct ParagraphCache<'a> {
    // A pointer, because C++ changes the cache at any time.
    cache: NonNull<skia_textlayout_ParagraphCache>,
    collection: PhantomData<&'a mut FontCollection>,
}

impl fmt::Debug for ParagraphCache<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ParagraphCache").finish()
    }
}

impl ParagraphCache<'_> {
    /// Creates the value for the native cache at `cache`.
    ///
    /// # Safety
    ///
    /// `cache` must point to a live cache that stays valid and in place for the lifetime of the
    /// returned value.
    pub(crate) unsafe fn from_ptr(cache: *mut skia_textlayout_ParagraphCache) -> Self {
        Self {
            cache: NonNull::new(cache).expect("a FontCollection has a ParagraphCache"),
            collection: PhantomData,
        }
    }

    /// Removes all paragraphs from the cache, like [`Self::reset`].
    pub fn abandon(&mut self) {
        unsafe { sb::skia_textlayout_ParagraphCache_abandon(self.cache.as_ptr()) }
    }

    /// Removes all paragraphs from the cache and sets its statistics back to zero.
    pub fn reset(&mut self) {
        unsafe { sb::skia_textlayout_ParagraphCache_reset(self.cache.as_ptr()) }
    }

    /// Prints how often the cache was used to Skia's debug output.
    pub fn print_statistics(&mut self) {
        unsafe { sb::skia_textlayout_ParagraphCache_printStatistics(self.cache.as_ptr()) }
    }

    /// Enables the cache if `value` is `true`, and disables it otherwise.
    ///
    /// Disabling the cache keeps the paragraphs in it.
    pub fn turn_on(&mut self, value: bool) {
        unsafe { sb::C_ParagraphCache_turnOn(self.cache.as_ptr(), value) }
    }

    /// Returns the number of paragraphs in the cache.
    pub fn count(&mut self) -> i32 {
        unsafe { sb::C_ParagraphCache_count(self.cache.as_ptr()) }
    }
}
