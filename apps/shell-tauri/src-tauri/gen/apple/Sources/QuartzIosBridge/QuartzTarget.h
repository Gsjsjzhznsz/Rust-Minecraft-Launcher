#pragma once
// The current allowlist has one vanilla client per Java major. Add an
// explicit version key before admitting two clients on the same runtime.
typedef struct {
    const char *version;
    const char *assetIndex;
    int lwjgl341;
} QuartzTarget;
static inline QuartzTarget quartzTarget(int major) {
    switch(major) {
        case 17: return (QuartzTarget){"1.20.1","5",0};
        case 21: return (QuartzTarget){"1.21.11","29",0};
        case 25: return (QuartzTarget){"26.2","32",1};
        default: return (QuartzTarget){0};
    }
}
