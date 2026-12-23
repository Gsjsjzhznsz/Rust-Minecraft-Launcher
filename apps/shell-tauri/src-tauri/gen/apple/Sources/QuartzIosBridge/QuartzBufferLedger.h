#pragma once
#include <stddef.h>
#include <stdint.h>
#include <stdlib.h>

// Render-thread only. Bounded shadow of requested storage, not driver memory.
// Never query GL state or consume application errors. Report untracked writes.
enum { QBufferLimit=65536 };
typedef struct {
    uint64_t *sizes;
    uint64_t live,peak,unknownBytes;
    unsigned array,element,objects,misses;
} QBufferLedger;
static QBufferLedger qLedger;
static inline void qbReset(int active) {
    free(qLedger.sizes);
    qLedger=(QBufferLedger){0};
    if(active) qLedger.sizes=calloc(QBufferLimit,sizeof(uint64_t));
}
static inline void qbResize(unsigned id,ptrdiff_t bytes) {
    if(bytes<0) return;
    if(!id || id>=QBufferLimit || !qLedger.sizes) {
        qLedger.unknownBytes+=(uint64_t)bytes;
        qLedger.misses++;
        return;
    }
    uint64_t previous=qLedger.sizes[id];
    if(!previous && bytes) qLedger.objects++;
    if(previous && !bytes) qLedger.objects--;
    qLedger.sizes[id]=(uint64_t)bytes;
    qLedger.live=qLedger.live-previous+(uint64_t)bytes;
    if(qLedger.live>qLedger.peak) qLedger.peak=qLedger.live;
}
static inline void qbDelete(int n,const unsigned *ids) {
    for(int i=0;ids && i<n;i++) {
        unsigned id=ids[i];
        if(!id) continue;
        if(qLedger.array==id) qLedger.array=0;
        if(qLedger.element==id) qLedger.element=0;
        if(id<QBufferLimit && qLedger.sizes) qbResize(id,0);
    }
}

// A brief drop in submitted geometry is a lead, not proof of a visible defect.
typedef struct {
    uint64_t prev,totalBefore,mid,next,after;
    unsigned dips,frame;
} QDrawTrace;
static inline void qbObserve(QDrawTrace *d,uint64_t elements,unsigned frame) {
    if(d->prev>=10000 && d->after<d->prev*3/4 && d->after<elements*3/4) {
        ++d->dips;
        d->frame=frame-1;
        d->totalBefore=d->prev;
        d->mid=d->after;
        d->next=elements;
    }
    d->prev=d->after;
    d->after=elements;
}
