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
    if(availableMiB && availableMiB<6656)
        cap=availableMiB>5888 ? (uint32_t)(availableMiB-4352) : 1536;
    return requested<cap ? requested : cap;
}
