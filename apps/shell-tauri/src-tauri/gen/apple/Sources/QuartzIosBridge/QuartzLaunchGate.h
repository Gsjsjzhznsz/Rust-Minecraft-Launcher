#pragma once

// Only the OS major version selects the bundled JRE startup mode.
static inline int quartzUsesMirror(long osMajor) { return osMajor >= 26; }

// A prior JIT grant alone does not establish a live JVM debugging session.
typedef enum { QWait, QReady, QDisconnected, QUnknown } QuartzGate;
static inline QuartzGate quartz_gate(int needsSession, int jit, int attached) {
    if (!jit) return QWait;
    if (needsSession && attached < 0) return QUnknown;
    if (needsSession && !attached) return QDisconnected;
    return jit ? QReady : QWait;
}
