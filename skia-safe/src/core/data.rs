use std::ffi::{CStr, CString, c_void};
use std::ops::Deref;
use std::path::Path;
use std::{fmt, fs, io};

use skia_bindings::{self as sb, SkData};

use crate::{interop::RustStream, prelude::*};

pub type Data = RCHandle<SkData>;
unsafe_send_sync!(Data);
require_base_type!(SkData, sb::SkNVRefCnt);

impl NativeRefCounted for SkData {
    unsafe fn _ref(ptr: *const Self) {
        unsafe { sb::C_SkData_ref(ptr) }
    }

    unsafe fn _unref(ptr: *const Self) {
        unsafe { sb::C_SkData_unref(ptr) }
    }

    unsafe fn unique(ptr: *const Self) -> bool {
        unsafe { sb::C_SkData_unique(ptr) }
    }
}

impl Deref for Data {
    type Target = [u8];
    fn deref(&self) -> &Self::Target {
        self.as_bytes()
    }
}

impl AsRef<[u8]> for Data {
    fn as_ref(&self) -> &[u8] {
        self.deref()
    }
}

impl PartialEq for Data {
    // Although there is an implementation in SkData for equality testing, we
    // prefer to stay on the Rust side for that.
    fn eq(&self, other: &Self) -> bool {
        self.deref() == other.deref()
    }
}

impl fmt::Debug for Data {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Data").field("size", &self.size()).finish()
    }
}

impl Data {
    pub fn size(&self) -> usize {
        self.native().fSpan.fSize
    }

    pub fn is_empty(&self) -> bool {
        self.size() == 0
    }

    pub fn as_bytes(&self) -> &[u8] {
        unsafe { safer::from_raw_parts(self.native().fSpan.fPtr as _, self.size()) }
    }

    // TODO:
    // pub unsafe fn writable_data(&mut self) -> &mut [u8]

    pub fn copy_range(&self, offset: usize, buffer: &mut [u8]) -> &Self {
        buffer.copy_from_slice(&self.as_bytes()[offset..offset + buffer.len()]);
        self
    }

    /// Returns data that shares a subset of this data's storage without copying it.
    /// Returns `None` when `offset + length` exceeds this data's size.
    pub fn share_subset(&self, offset: usize, length: usize) -> Option<Self> {
        Self::from_ptr(unsafe { sb::C_SkData_shareSubset(self.native(), offset, length) })
    }

    // TODO: rename to copy_from() ? or from_bytes()?
    pub fn new_copy(data: &[u8]) -> Self {
        Data::from_ptr(unsafe { sb::C_SkData_MakeWithCopy(data.as_ptr() as _, data.len()) })
            .unwrap()
    }

    /// Constructs Data from a given byte slice without copying it.
    ///
    /// Users must make sure that the underlying slice will outlive the lifetime of the Data.
    #[allow(clippy::missing_safety_doc)]
    pub unsafe fn new_bytes(data: &[u8]) -> Self {
        unsafe {
            Data::from_ptr(sb::C_SkData_MakeWithoutCopy(data.as_ptr() as _, data.len())).unwrap()
        }
    }

    /// Constructs Data that references the bytes of `owner` without copying them.
    ///
    /// `owner` is moved to the heap and kept alive until the last reference to the returned
    /// Data (including references held internally by Skia) is released. It is then dropped,
    /// possibly on a different thread.
    pub fn new_with_owner<T: AsRef<[u8]> + Send + 'static>(owner: T) -> Self {
        unsafe extern "C" fn release<T>(_ptr: *const c_void, context: *mut c_void) {
            drop(unsafe { Box::from_raw(context as *mut T) });
        }

        let owner = Box::into_raw(Box::new(owner));
        let bytes = unsafe { (*owner).as_ref() };
        Data::from_ptr(unsafe {
            sb::C_SkData_MakeWithProc(
                bytes.as_ptr() as _,
                bytes.len(),
                Some(release::<T>),
                owner as _,
            )
        })
        .unwrap()
    }

    #[allow(clippy::missing_safety_doc)]
    pub unsafe fn new_uninitialized(length: usize) -> Data {
        unsafe { Data::from_ptr(sb::C_SkData_MakeUninitialized(length)).unwrap() }
    }

    pub fn new_zero_initialized(length: usize) -> Data {
        Data::from_ptr(unsafe { sb::C_SkData_MakeZeroInitialized(length) }).unwrap()
    }

    // TODO: use Range as stand in for offset / length?
    pub fn new_subset(data: &Data, offset: usize, length: usize) -> Data {
        Data::from_ptr(unsafe { sb::C_SkData_MakeSubset(data.native(), offset, length) }).unwrap()
    }

    /// Constructs Data from a copy of a &str.
    ///
    /// Functions that use `Data` as a string container usually expect it to contain a c-string
    /// including the terminating 0 byte, so this function converts the Rust `str` to a `CString`
    /// and calls [`Self::new_cstr()`].
    pub fn new_str(str: impl AsRef<str>) -> Data {
        Self::new_cstr(&CString::new(str.as_ref()).unwrap())
    }

    /// Constructs Data from a &CStr by copying its contents.
    pub fn new_cstr(cstr: &CStr) -> Data {
        Data::from_ptr(unsafe { sb::C_SkData_MakeWithCString(cstr.as_ptr()) }).unwrap()
    }

    /// Creates a new `Data` with the contents of the file at the specified path, or returns `None`
    /// if the file cannot be read.
    #[deprecated(
        since = "0.160.0",
        note = "This reads the whole file into memory and no longer maps it. Use Data::read_file(), or the unsafe Data::from_mapped_file() to map the file"
    )]
    pub fn from_filename(path: impl AsRef<Path>) -> Option<Self> {
        Self::read_file(path).ok()
    }

    /// Reads the whole file at the specified path into memory.
    ///
    /// The returned `Data` doesn't change with the file. To use a large file without copying it into
    /// memory, see [`Self::from_mapped_file()`].
    pub fn read_file(path: impl AsRef<Path>) -> io::Result<Self> {
        fs::read(path).map(Self::new_with_owner)
    }

    /// Creates a new `Data` that maps the file at the specified path into memory, or returns `None`
    /// if the file can't be mapped, if it is empty, or if the path is not valid UTF-8.
    ///
    /// The operating system loads the parts of the file that are used. Prefer
    /// [`Self::read_file()`], unless the file is large and nothing else can write to it.
    ///
    /// # Safety
    ///
    /// Nothing, also no other process, may change or truncate the file while the returned `Data`, a
    /// clone, or something that Skia made from it lives. The bytes of the `Data` would change with
    /// the file, and reading a part that no longer exists can end the process.
    pub unsafe fn from_mapped_file(path: impl AsRef<Path>) -> Option<Self> {
        let path = CString::new(path.as_ref().to_str()?).ok()?;
        Data::from_ptr(unsafe { sb::C_SkData_MakeFromFileName(path.as_ptr()) })
    }

    // TODO: MakeFromFile (is there a way to wrap this safely?)

    /// Attempt to read size bytes into a [`Data`]. If the read succeeds, return the data,
    /// else return `None`. Either way the stream's cursor may have been changed as a result
    /// of calling read().
    pub fn from_stream(mut stream: impl io::Read, size: usize) -> Option<Self> {
        let mut stream = RustStream::new(&mut stream);
        Data::from_ptr(unsafe { sb::C_SkData_MakeFromStream(stream.stream_ptr(), size) })
    }

    pub fn new_empty() -> Self {
        Data::from_ptr(unsafe { sb::C_SkData_MakeEmpty() }).unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    impl RefCount for SkData {
        fn ref_cnt(&self) -> usize {
            self._base.ref_cnt()
        }
    }

    #[test]
    fn data_supports_equals() {
        let x: &[u8] = &[1u8, 2u8, 3u8];
        let d1 = Data::new_copy(x);
        let d2 = Data::new_copy(x);
        assert!(d1 == d2)
    }

    #[test]
    fn share_subset() {
        let data = Data::new_copy(&[1, 2, 3]);
        assert_eq!(data.share_subset(1, 2).unwrap().as_bytes(), &[2, 3]);
        assert!(data.share_subset(2, 2).is_none());
    }

    #[test]
    fn from_stream_empty() {
        let data = [];
        let cursor = io::Cursor::new(data);
        let data = Data::from_stream(cursor, 0).unwrap();
        assert_eq!(data.len(), 0);
    }

    #[test]
    fn from_stream() {
        let data = [1u8];
        let cursor = io::Cursor::new(data);
        let data = Data::from_stream(cursor, 1).unwrap();
        assert_eq!(data.len(), 1);
        assert_eq!(data[0], 1u8);
    }

    #[test]
    fn new_with_owner_shares_bytes_and_drops_owner() {
        use std::sync::Arc;

        let bytes: Arc<[u8]> = Arc::from(&[1u8, 2, 3][..]);
        let data = Data::new_with_owner(bytes.clone());
        assert_eq!(data.as_bytes(), &[1, 2, 3]);
        assert_eq!(data.as_bytes().as_ptr(), bytes.as_ptr());
        assert_eq!(Arc::strong_count(&bytes), 2);

        let data2 = data.clone();
        drop(data);
        assert_eq!(Arc::strong_count(&bytes), 2);
        assert_eq!(data2.as_bytes(), &[1, 2, 3]);

        drop(data2);
        assert_eq!(Arc::strong_count(&bytes), 1);
    }

    #[test]
    fn new_with_owner_empty() {
        let data = Data::new_with_owner(Vec::<u8>::new());
        assert!(data.is_empty());
    }

    #[test]
    fn data_deref_and_asref() {
        fn sample(_t: &[u8]) {}
        fn sample_asref(_t: &(impl AsRef<[u8]> + ?Sized)) {}
        fn sample_arc_asref(_t: std::sync::Arc<dyn AsRef<[u8]> + Sync + Send>) {}
        fn sample_rc_asref(_t: std::rc::Rc<dyn AsRef<[u8]>>) {}

        let data = Data::new_str("Test Case");

        // Explicitly calling as_bytes
        sample(data.as_bytes());
        sample_asref(data.as_bytes());

        // Passing a reference to the data itself - sample is deduced from Deref but AsRef is not
        sample(&data);
        sample_asref(&data);

        // Index access, from Deref
        let _x = data[0];
        let _y = &data[0..2];

        // Placing the Data into more common owners - other libraries expose these in their APIs
        let data_arc = std::sync::Arc::new(data.clone());
        sample(&data_arc);
        sample_asref(&*data_arc);
        sample_arc_asref(data_arc.clone());

        let data_rc = std::rc::Rc::new(data.clone());
        sample_rc_asref(data_rc.clone());

        // The primary goal of this test case is to ensure that it type checks
        // however, sanity check the conversions too
        assert_eq!(data.as_bytes(), &*data);

        let data_as_ref: &[u8] = data.as_ref();
        assert_eq!(data_as_ref, data.deref());

        let data_as_ref: &[u8] = &data;
        assert_eq!(data_as_ref, data.as_bytes());

        let data_as_ref: &[u8] = &data_arc;
        assert_eq!(data_as_ref, data.as_bytes());

        let data_as_ref: &[u8] = &data_rc;
        assert_eq!(data_as_ref, data.as_bytes());
    }
}
