#pragma once

#ifdef __cplusplus
extern "C" {
#endif

// Enable dyld library-validation bypass for external Java runtimes.
// Returns 1 when the dyld fcntl/mmap hooks are installed, 0 otherwise.
// Requires a live JIT/debug session; never call without the JIT gate.
int quartzDyldBypassInstall(void);

#ifdef __cplusplus
}
#endif
