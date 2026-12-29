#ifndef SKIA_BINDINGS_GANESH_H
#define SKIA_BINDINGS_GANESH_H

#include <algorithm>
#include "include/gpu/ganesh/GrContextOptions.h"

/// Returns the options to create a Ganesh context with, or Skia's default ones if `options` is null.
inline GrContextOptions usableOptions(const GrContextOptions* options) {
    GrContextOptions usable = options ? *options : GrContextOptions();
    // With a size below 1, the cache would delete the program that Skia is about to draw with.
    usable.fRuntimeProgramCacheSize = std::max(usable.fRuntimeProgramCacheSize, 1);
    return usable;
}

#endif //SKIA_BINDINGS_GANESH_H
