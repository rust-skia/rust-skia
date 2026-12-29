use skia_bindings as sb;

use super::BiDiRunIterator;

pub fn bidi_run_iterator(utf8: &str, bidi_level: u8) -> Option<BiDiRunIterator<'_>> {
    let bytes = utf8.as_bytes();
    unsafe {
        BiDiRunIterator::from_ptr(
            sb::C_SkShapers_unicode_BidiRunIterator(bytes.as_ptr() as _, bytes.len(), bidi_level),
            bytes.len(),
        )
    }
}
