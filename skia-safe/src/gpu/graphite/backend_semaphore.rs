//! A backend semaphore for synchronizing Graphite work with the application.

use std::fmt;

use skia_bindings as sb;

use crate::gpu::BackendApi;
use crate::prelude::*;

/// Wraps a semaphore owned by the caller. Dropping this wrapper does not destroy the semaphore.
pub type BackendSemaphore = Handle<sb::skgpu_graphite_BackendSemaphore>;

impl NativeDrop for sb::skgpu_graphite_BackendSemaphore {
    fn drop(&mut self) {
        unsafe { sb::C_BackendSemaphore_destruct(self) }
    }
}

impl fmt::Debug for BackendSemaphore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BackendSemaphore")
            .field("is_valid", &self.is_valid())
            .field("backend", &self.backend())
            .finish()
    }
}

impl BackendSemaphore {
    pub fn is_valid(&self) -> bool {
        unsafe { sb::C_BackendSemaphore_isValid(self.native()) }
    }

    pub fn backend(&self) -> BackendApi {
        unsafe { sb::C_BackendSemaphore_backend(self.native()) }
    }
}
