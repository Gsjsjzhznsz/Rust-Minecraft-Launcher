#pragma once
#include <stdint.h>

// All values in MiB. Never increase a manual request except for the JVM minimum.
static inline int quartzHeap(uint32_t request,int physical,int available,int ceiling,
                             int privileged,int increased,int (*reserve)(int),int (*raiseLimit)(int)) {
    if(physical<1024) physical=1024;
    int divisor=(privileged || increased)?2:4;
    int heap=request ? (request>(uint32_t)physical ? physical : (int)request)
                     : (physical+divisor/2)/divisor;
    if(heap<256) heap=256;
    while(heap>1024 && !reserve(heap))
        heap=heap>1536 ? heap-512 : 1024;
    if(privileged && raiseLimit(heap+1024)==0) return heap;
    if(ceiling>0 && heap>ceiling) heap=ceiling;
    if(available>0) {
        int limit=available-384;
        if(limit>physical/2) limit=physical/2;
        if(limit>8192) limit=8192;
        if(heap>limit) heap=limit;
    }
    return heap<256 ? 256 : heap;
}

// A process budget also covers Mesa, Metal, chunk buffers and the VM itself.
// Leave room for non-heap allocations. Never raise a smaller user selection.
static inline uint32_t quartzZinkHeap(uint32_t requested, uint64_t availableMiB) {
    uint32_t cap=2304;
    // Allow 4 GiB outside the JVM plus 768 MiB for transient growth.
    if(availableMiB && availableMiB<7168)
        cap=availableMiB>6400 ? (uint32_t)(availableMiB-4864)&~127u : 1536;
    return requested<cap ? requested : cap;
}

// Run on the serial memory monitor only. Treat zero as unknown. A warning
// always takes priority, but avoid repeated allocator walks in a pressure loop.
static inline int quartzShouldTrim(uint64_t now,uint64_t last,uint64_t available,int warning) {
    return (warning || (available && available<1024)) &&
           (!last || (now>=last && now-last>=15));
}

#include <sys/resource.h>

// Aggregate CPU time across threads. A suspended process accrues no CPU time.
static inline double quartzProcessSeconds(void) {
    struct rusage r;
    if (getrusage(RUSAGE_SELF,&r)) return -1;
    return (double)r.ru_utime.tv_sec+r.ru_stime.tv_sec+
           (r.ru_utime.tv_usec+r.ru_stime.tv_usec)/1000000.0;
}
