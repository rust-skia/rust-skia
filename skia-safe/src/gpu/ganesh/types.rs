use std::error::Error;
use std::ffi::c_void;
use std::fmt;
use std::ptr;

use crate::gpu;
use crate::gpu::{GpuStats, GpuStatsFlags};
use crate::prelude::{NativeSliceAccess, assert_layout_compatible};
use skia_bindings as sb;

/// Possible 3D APIs that may be used by Ganesh.
pub use skia_bindings::GrBackendApi as BackendApi;
variant_name!(BackendApi::OpenGL);

#[deprecated(since = "0.80.0", note = "use BackendApi")]
pub use BackendApi as BackendAPI;

/// Legacy constant for [`BackendApi::Metal`].
pub const METAL_BACKEND: BackendApi = BackendApi::Metal;
/// Legacy constant for [`BackendApi::Vulkan`].
pub const VULKAN_BACKEND: BackendApi = BackendApi::Vulkan;
/// Legacy constant for [`BackendApi::Mock`].
pub const MOCK_BACKEND: BackendApi = BackendApi::Mock;

/// Is a texture renderable or not
pub use gpu::Renderable;

/// Is the data protected on the GPU or not.
pub use gpu::Protected;

/// GPU [`crate::Image`] and [`crate::Surface`]s can be stored such that (0, 0) in texture space
/// may correspond to either the top-left or bottom-left content pixel.
pub use skia_bindings::GrSurfaceOrigin as SurfaceOrigin;
variant_name!(SurfaceOrigin::BottomLeft);

// Note: BackendState is in gl/types.rs/

/// Called with the finished context when the GPU work of a flush has finished.
///
/// See [`FlushInfo::set_finished_proc()`].
pub type GpuFinishedProc = unsafe extern "C" fn(finished_context: *mut c_void);

/// Called with the finished context and the requested [`GpuStats`] when the GPU work of a flush
/// has finished.
///
/// See [`FlushInfo::set_finished_with_stats_proc()`].
pub type GpuFinishedWithStatsProc =
    unsafe extern "C" fn(finished_context: *mut c_void, stats: &GpuStats);

/// Called with the submitted context when the work of a flush has been submitted to the GPU.
/// `success` is `false` if the submission failed.
///
/// See [`FlushInfo::set_submitted_proc()`].
pub type GpuSubmittedProc = unsafe extern "C" fn(submitted_context: *mut c_void, success: bool);

/// Struct to supply options to flush calls.
///
/// After issuing all commands, the semaphores set via [`FlushInfo::set_signal_semaphores()`]
/// will be signaled by the gpu. The client passes in an array of
/// [`crate::gpu::BackendSemaphore`]s. In general these can be either initialized or not. If they
/// are initialized, the backend uses the passed in semaphore. If it is not initialized, a new
/// semaphore is created and the [`crate::gpu::BackendSemaphore`] object is initialized with
/// that semaphore. The semaphores are not sent to the GPU until the next submit call is made.
/// See [`crate::gpu::DirectContext::submit()`] for more information.
///
/// The client will own and be responsible for deleting the underlying semaphores that are
/// stored and returned in initialized [`crate::gpu::BackendSemaphore`] objects. The
/// [`crate::gpu::BackendSemaphore`] objects themselves can be deleted as soon as the flush
/// call returns.
///
/// If a finished proc is set with [`FlushInfo::set_finished_proc()`] or
/// [`FlushInfo::set_finished_with_stats_proc()`], it is called when all work submitted to the
/// GPU from this flush call and all previous flush calls has finished on the GPU. If the flush call
/// fails due to an error and nothing ends up getting sent to the GPU, the finished proc is called
/// immediately. If both kinds of finished proc are set, the one with stats is preferred.
///
/// When the finished proc with stats is called, the [`GpuStats`] passed to it contain valid
/// values for the stats requested with [`FlushInfo::set_gpu_stats_flags()`], assuming the stats
/// are supported by the underlying GPU backend and the GPU work completed successfully.
///
/// If a submitted proc is set with [`FlushInfo::set_submitted_proc()`], it is called when all
/// work from this flush call is submitted to the GPU. If the flush call fails due to an error and
/// nothing will get sent to the GPU, the submitted proc is called immediately. It is possible that
/// when work is finally submitted, the submission actually fails. In this case Skia does not
/// reattempt the submission, and notifies the client through the `success` argument of the
/// submitted proc. The submitted proc is useful to know when semaphores that were sent with the
/// flush have actually been submitted to the GPU so that they can be waited on (or deleted if the
/// submit fails).
///
/// [`crate::gpu::BackendSemaphore`]s are not supported for the GL backend and will be ignored if
/// set.
#[repr(C)]
#[allow(dead_code)]
#[derive(Debug)]
pub struct FlushInfo {
    num_semaphores: usize,
    gpu_stats_flags: GpuStatsFlags,
    signal_semaphores: *mut sb::GrBackendSemaphore,
    finished_proc: Option<GpuFinishedProc>,
    finished_with_stats_proc: Option<GpuFinishedWithStatsProc>,
    finished_context: *mut c_void,
    submitted_proc: Option<GpuSubmittedProc>,
    submitted_context: *mut c_void,
}

require_type_equality!(sb::GrGpuFinishedProc, Option<GpuFinishedProc>);
const _: () =
    assert_layout_compatible::<sb::GrGpuFinishedWithStatsProc, Option<GpuFinishedWithStatsProc>>();
require_type_equality!(sb::GrGpuSubmittedProc, Option<GpuSubmittedProc>);

impl Default for FlushInfo {
    fn default() -> Self {
        Self {
            num_semaphores: 0,
            gpu_stats_flags: GpuStatsFlags::NONE,
            signal_semaphores: ptr::null_mut(),
            finished_proc: None,
            finished_with_stats_proc: None,
            finished_context: ptr::null_mut(),
            submitted_proc: None,
            submitted_context: ptr::null_mut(),
        }
    }
}

native_transmutable!(sb::GrFlushInfo, FlushInfo);

impl FlushInfo {
    /// Sets the signal-semaphore array Skia will signal when work
    /// submitted by the next flush call has executed on the GPU. Each
    /// entry is treated as in/out by Skia: initialized semaphores are
    /// signaled directly, uninitialized entries are filled with a
    /// freshly-created semaphore.
    ///
    /// # Safety
    /// `semaphores` must outlive any flush call that consumes this
    /// [`FlushInfo`]. The flush operation may write back into the slice,
    /// so the caller must keep it borrowed mutably until the flush
    /// returns.
    pub unsafe fn set_signal_semaphores(
        &mut self,
        semaphores: &mut [gpu::BackendSemaphore],
    ) -> &mut Self {
        self.num_semaphores = semaphores.len();
        self.signal_semaphores = semaphores.native_mut().as_mut_ptr();
        self
    }

    /// Returns the GPU stats that are requested for the finished proc with stats.
    pub fn gpu_stats_flags(&self) -> GpuStatsFlags {
        self.gpu_stats_flags
    }

    /// Requests the GPU stats that are passed to the finished proc set with
    /// [`Self::set_finished_with_stats_proc()`].
    ///
    /// Use [`crate::gpu::DirectContext::supported_gpu_stats()`] to find out which stats the
    /// backend supports.
    pub fn set_gpu_stats_flags(&mut self, flags: GpuStatsFlags) -> &mut Self {
        self.gpu_stats_flags = flags;
        self
    }

    /// Sets the proc Skia calls with `context` when all work submitted to the GPU from the flush
    /// call that consumes this [`FlushInfo`] and all previous flush calls has finished on the GPU.
    /// `None` removes the proc.
    ///
    /// The finished proc shares `context` with the proc set by
    /// [`Self::set_finished_with_stats_proc()`], so setting a proc here replaces its context
    /// too. Removing the proc with `None` keeps the shared context while the proc set by
    /// [`Self::set_finished_with_stats_proc()`] is still set, and sets it to `context` only if
    /// that proc is not set either.
    ///
    /// # Safety
    ///
    /// Skia calls `proc` with `context` at most once for every flush call this [`FlushInfo`] is
    /// passed to. It does not call it if the flushed image or surface is not GPU-backed, or if a
    /// finished proc with stats is set, which it then calls instead. The call can happen during
    /// the flush call, or later during another call on the [`crate::gpu::DirectContext`], such
    /// as a submit or [`crate::gpu::DirectContext::check_async_work_completion()`], or when the
    /// [`crate::gpu::DirectContext`] is dropped.
    ///
    /// Until that call, `context` must stay valid for `proc`, however long this [`FlushInfo`]
    /// lives. If `proc` releases a resource that `context` owns, the [`FlushInfo`] must be passed
    /// to exactly one flush call, and the resource leaks if `proc` is never called.
    pub unsafe fn set_finished_proc(
        &mut self,
        proc: Option<GpuFinishedProc>,
        context: *mut c_void,
    ) -> &mut Self {
        self.finished_proc = proc;
        if proc.is_some() || self.finished_with_stats_proc.is_none() {
            self.finished_context = context;
        }
        self
    }

    /// Sets the proc Skia calls with `context` and the GPU stats requested with
    /// [`Self::set_gpu_stats_flags()`] when all work submitted to the GPU from the flush call that
    /// consumes this [`FlushInfo`] and all previous flush calls has finished on the GPU. `None`
    /// removes the proc.
    ///
    /// If both this proc and the one set by [`Self::set_finished_proc()`] are set, Skia calls
    /// this one. They share `context`, so setting a proc here replaces the context of the other
    /// proc too. Removing the proc with `None` keeps the shared context while the proc set by
    /// [`Self::set_finished_proc()`] is still set, and sets it to `context` only if that proc
    /// is not set either.
    ///
    /// # Safety
    ///
    /// The requirements of [`Self::set_finished_proc()`] apply. In addition, Skia skips this
    /// proc on some paths where it calls only the one set by [`Self::set_finished_proc()`], for
    /// example when a flush fails early because the context was abandoned. If `proc` releases a
    /// resource that `context` owns, set both procs to release it, so that it is released on
    /// these paths too.
    pub unsafe fn set_finished_with_stats_proc(
        &mut self,
        proc: Option<GpuFinishedWithStatsProc>,
        context: *mut c_void,
    ) -> &mut Self {
        self.finished_with_stats_proc = proc;
        if proc.is_some() || self.finished_proc.is_none() {
            self.finished_context = context;
        }
        self
    }

    /// Sets the proc Skia calls with `context` when all work from the flush call that consumes this
    /// [`FlushInfo`] has been submitted to the GPU. The `success` argument tells whether the
    /// submission succeeded. `None` removes the proc.
    ///
    /// # Safety
    ///
    /// Skia calls `proc` with `context` at most once for every flush call this [`FlushInfo`] is
    /// passed to. It does not call it if the flushed image or surface is not GPU-backed. The call
    /// can happen during the flush call, or later during another call on the
    /// [`crate::gpu::DirectContext`], such as a submit, or when the
    /// [`crate::gpu::DirectContext`] is dropped.
    ///
    /// Until that call, `context` must stay valid for `proc`, however long this [`FlushInfo`]
    /// lives. If `proc` releases a resource that `context` owns, the [`FlushInfo`] must be passed
    /// to exactly one flush call, and the resource leaks if `proc` is never called.
    pub unsafe fn set_submitted_proc(
        &mut self,
        proc: Option<GpuSubmittedProc>,
        context: *mut c_void,
    ) -> &mut Self {
        self.submitted_proc = proc;
        self.submitted_context = context;
        self
    }
}

/// Enum used as return value when flush is called with semaphores so the client knows whether
/// the valid semaphores will be submitted on the next [`crate::gpu::DirectContext::submit()`]
/// call.
pub use sb::GrSemaphoresSubmitted as SemaphoresSubmitted;
variant_name!(SemaphoresSubmitted::Yes);

/// Result of a Ganesh flush call. A flush can be successful with or without
/// any semaphores being flushed. In some circumstances an unsuccessful flush
/// can still have flushed the semaphores, but the rendering results should be
/// discarded.
#[repr(C)]
#[must_use]
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub(crate) struct FlushResult {
    /// Did the flush succeed.
    pub success: bool,
    /// Whether any semaphores were submitted during the flush process.
    /// Will be [`SemaphoresSubmitted::No`] if no semaphores were specified.
    pub submitted: SemaphoresSubmitted,
}

native_transmutable!(sb::GrDirectContext_FlushResult, FlushResult);

/// A Ganesh flush failed.
///
/// This type is not part of Skia's C++ API. The native `GrDirectContext::FlushResult` reports
/// whether the flush succeeded and whether semaphores were submitted as two independent fields,
/// which makes a failure easy to overlook: inspecting it reads like an ordinary status check, and
/// nothing draws attention to the flush having failed. The Rust flush methods therefore map a
/// failed flush to [`Err`] so that the failure has to be handled explicitly, and this type carries
/// the one piece of information that still has to be acted on.
///
/// A flush fails in the following situations:
///
/// - The context was abandoned, for example after a device loss or a call to
///   [`crate::gpu::DirectContext::abandon()`].
/// - The flush is reentrant: it was issued from an on-flush callback or a finished proc while
///   another flush was still in progress.
/// - The flushed [`crate::Image`] or [`crate::Surface`] is not backed by this context, is not
///   GPU-backed (a CPU-backed surface has no effect), or is null.
/// - An on-flush callback's `preFlush` failed, in which case the render tasks were never executed.
/// - Uploading pending data to the GPU failed, for example because a vertex, index or draw-indirect
///   buffer could not be unmapped.
/// - A GPU resource could not be allocated or instantiated, for example when the device ran out of
///   memory.
/// - A render task failed, for example because a stencil buffer could not be attached, a render
///   pass could not be created, or a pixel transfer failed.
/// - An intermediate submit issued while flushing failed.
/// - For the `flush_and_submit*` methods, the submit that follows the flush failed.
///
/// Handling a failure is not optional:
///
/// - The rendering results of a failed flush are undefined and must be discarded. Presenting them
///   or reading them back yields undefined output.
/// - The semaphores reported by [`Self::submitted`] may still have been submitted to the GPU, so
///   the client must still keep them alive and wait on them (or perform an equivalent global
///   synchronization) before deleting them. Ignoring them leads to a use-after-free or a hang.
#[non_exhaustive]
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct FlushError {
    /// Whether any semaphores were submitted during the flush process.
    ///
    /// Will be [`SemaphoresSubmitted::No`] if no semaphores were specified. If it is
    /// [`SemaphoresSubmitted::Yes`], the semaphores were submitted even though the flush failed,
    /// so they must be waited on before they are deleted.
    pub submitted: SemaphoresSubmitted,
}

impl fmt::Display for FlushError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.submitted {
            SemaphoresSubmitted::Yes => f.write_str(
                "flush failed; the rendering results must be discarded, but the semaphores were \
                 submitted and must be waited on before deletion",
            ),
            SemaphoresSubmitted::No => {
                f.write_str("flush failed; the rendering results must be discarded")
            }
        }
    }
}

impl Error for FlushError {}

pub use sb::GrPurgeResourceOptions as PurgeResourceOptions;
variant_name!(PurgeResourceOptions::AllResources);

pub use sb::GrSyncCpu as SyncCpu;
variant_name!(SyncCpu::Yes);

pub use sb::GrMarkFrameBoundary as MarkFrameBoundary;
variant_name!(MarkFrameBoundary::Yes);

/// Options passed to [`crate::gpu::DirectContext::submit()`].
#[repr(C)]
#[derive(Copy, Clone, Debug)]
pub struct SubmitInfo {
    /// If [`SyncCpu::Yes`], submit will return once the gpu has finished with all submitted
    /// work.
    pub sync: SyncCpu,
    /// If [`MarkFrameBoundary::Yes`] and the GPU supports a way to be notified about frame
    /// boundaries, the GPU will be notified about the frame boundary during/after the
    /// submission of work.
    pub mark_boundary: MarkFrameBoundary,
    /// A frame ID that is passed to the GPU when marking a boundary. Ideally this value should
    /// be unique for each frame.
    pub frame_id: u64,
}
native_transmutable!(sb::GrSubmitInfo, SubmitInfo);

impl Default for SubmitInfo {
    fn default() -> Self {
        Self {
            sync: SyncCpu::No,
            mark_boundary: MarkFrameBoundary::No,
            frame_id: 0,
        }
    }
}

impl From<SyncCpu> for SubmitInfo {
    fn from(sync: SyncCpu) -> Self {
        Self {
            sync,
            ..Self::default()
        }
    }
}

impl From<Option<SyncCpu>> for SubmitInfo {
    fn from(sync_cpu: Option<SyncCpu>) -> Self {
        match sync_cpu {
            Some(sync_cpu) => sync_cpu.into(),
            None => Self::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::c_void;
    use std::mem;
    use std::ptr;

    use skia_bindings as sb;

    use super::{FlushInfo, GpuStats, GpuStatsFlags};
    use crate::prelude::NativeTransmutable;

    unsafe extern "C" fn finished(_: *mut c_void) {}
    unsafe extern "C" fn finished_with_stats(_: *mut c_void, _: &GpuStats) {}
    unsafe extern "C" fn submitted(_: *mut c_void, _: bool) {}

    #[test]
    fn clearing_one_finished_proc_keeps_the_shared_context() {
        let mut value = 0u8;
        let context = ptr::from_mut(&mut value).cast::<c_void>();

        let mut info = FlushInfo::default();
        unsafe {
            info.set_finished_proc(Some(finished), context)
                .set_finished_with_stats_proc(Some(finished_with_stats), context)
                .set_finished_proc(None, ptr::null_mut());
        }
        assert!(info.finished_proc.is_none());
        assert!(info.finished_with_stats_proc.is_some());
        assert_eq!(info.finished_context, context);

        unsafe {
            info.set_finished_proc(Some(finished), context)
                .set_finished_with_stats_proc(None, ptr::null_mut());
        }
        assert!(info.finished_proc.is_some());
        assert!(info.finished_with_stats_proc.is_none());
        assert_eq!(info.finished_context, context);

        unsafe {
            info.set_finished_proc(None, ptr::null_mut());
        }
        assert!(info.finished_proc.is_none());
        assert!(info.finished_with_stats_proc.is_none());
        assert!(info.finished_context.is_null());
    }

    #[test]
    fn field_offsets_match_native() {
        assert_eq!(
            mem::offset_of!(FlushInfo, num_semaphores),
            mem::offset_of!(sb::GrFlushInfo, fNumSemaphores)
        );
        assert_eq!(
            mem::offset_of!(FlushInfo, gpu_stats_flags),
            mem::offset_of!(sb::GrFlushInfo, fGpuStatsFlags)
        );
        assert_eq!(
            mem::offset_of!(FlushInfo, signal_semaphores),
            mem::offset_of!(sb::GrFlushInfo, fSignalSemaphores)
        );
        assert_eq!(
            mem::offset_of!(FlushInfo, finished_proc),
            mem::offset_of!(sb::GrFlushInfo, fFinishedProc)
        );
        assert_eq!(
            mem::offset_of!(FlushInfo, finished_with_stats_proc),
            mem::offset_of!(sb::GrFlushInfo, fFinishedWithStatsProc)
        );
        assert_eq!(
            mem::offset_of!(FlushInfo, finished_context),
            mem::offset_of!(sb::GrFlushInfo, fFinishedContext)
        );
        assert_eq!(
            mem::offset_of!(FlushInfo, submitted_proc),
            mem::offset_of!(sb::GrFlushInfo, fSubmittedProc)
        );
        assert_eq!(
            mem::offset_of!(FlushInfo, submitted_context),
            mem::offset_of!(sb::GrFlushInfo, fSubmittedContext)
        );
    }

    #[test]
    fn default_sets_nothing() {
        let info = FlushInfo::default();
        assert_eq!(info.num_semaphores, 0);
        assert_eq!(info.gpu_stats_flags(), GpuStatsFlags::NONE);
        assert!(info.signal_semaphores.is_null());
        assert!(info.finished_proc.is_none());
        assert!(info.finished_with_stats_proc.is_none());
        assert!(info.finished_context.is_null());
        assert!(info.submitted_proc.is_none());
        assert!(info.submitted_context.is_null());
    }

    #[test]
    fn setters_write_the_native_fields() {
        let mut finished_context = 0u8;
        let mut submitted_context = 0u8;
        let finished_context = ptr::from_mut(&mut finished_context).cast::<c_void>();
        let submitted_context = ptr::from_mut(&mut submitted_context).cast::<c_void>();

        let mut info = FlushInfo::default();
        info.set_gpu_stats_flags(GpuStatsFlags::ELAPSED_TIME);
        unsafe {
            info.set_finished_proc(Some(finished), finished_context)
                .set_finished_with_stats_proc(Some(finished_with_stats), finished_context)
                .set_submitted_proc(Some(submitted), submitted_context);
        }

        assert_eq!(info.gpu_stats_flags(), GpuStatsFlags::ELAPSED_TIME);
        let native: &sb::GrFlushInfo = info.native();
        assert_eq!(native.fGpuStatsFlags, sb::skgpu_GpuStatsFlags_kElapsedTime);
        assert_eq!(
            native.fFinishedProc.map(|f| f as *const ()),
            Some(finished as *const ())
        );
        assert_eq!(
            native.fFinishedWithStatsProc.map(|f| f as *const ()),
            Some(finished_with_stats as *const ())
        );
        assert_eq!(native.fFinishedContext, finished_context);
        assert_eq!(
            native.fSubmittedProc.map(|f| f as *const ()),
            Some(submitted as *const ())
        );
        assert_eq!(native.fSubmittedContext, submitted_context);

        unsafe {
            info.set_finished_proc(None, ptr::null_mut())
                .set_finished_with_stats_proc(None, ptr::null_mut())
                .set_submitted_proc(None, ptr::null_mut());
        }
        let native = info.native();
        assert!(native.fFinishedProc.is_none());
        assert!(native.fFinishedWithStatsProc.is_none());
        assert!(native.fFinishedContext.is_null());
        assert!(native.fSubmittedProc.is_none());
        assert!(native.fSubmittedContext.is_null());
    }
}
