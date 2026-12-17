#pragma once
#include <pthread.h>
#include <stdint.h>
#include <string.h>

// One UIKit producer, one render consumer. Only the consumer owns the snapshot.
enum { QuartzMaxInput = 256 };
typedef struct {
    pthread_mutex_t lock;
    uint64_t pending[QuartzMaxInput], snapshot[QuartzMaxInput];
    int count, size, overflow;
    uint32_t sequence;
} QuartzInputBatch;
#define QUARTZ_INPUT_INIT { .lock = PTHREAD_MUTEX_INITIALIZER }

static inline void quartzInputReset(QuartzInputBatch *q) {
    pthread_mutex_lock(&q->lock);
    q->count=q->size=q->overflow=0;
    q->sequence=0;
    pthread_mutex_unlock(&q->lock);
}
static inline void quartzInputPush(QuartzInputBatch *q, uint16_t x, uint16_t y, int transition, pthread_cond_t *wake) {
    pthread_mutex_lock(&q->lock);
    if(transition) ++q->sequence;
    uint64_t value=((uint64_t)q->sequence<<32)|((uint64_t)x<<16)|y;
    if(q->count==QuartzMaxInput) {
        // Keep the latest position and transition count even under overload.
        q->pending[q->count-1]=value;
        ++q->overflow;
    } else q->pending[q->count++]=value;
    if(wake) pthread_cond_signal(wake);
    pthread_mutex_unlock(&q->lock);
}
static inline int quartzInputSnapshot(QuartzInputBatch *q, const uint64_t **events) {
    pthread_mutex_lock(&q->lock);
    if(!q->size) {
        q->size=q->count;
        memcpy(q->snapshot,q->pending,q->size*sizeof(uint64_t));
        q->count=0;
    }
    *events=q->snapshot;
    pthread_mutex_unlock(&q->lock);
    return q->size;
}
static inline void quartzInputRewind(QuartzInputBatch *q) {
    pthread_mutex_lock(&q->lock);
    q->size=0;
    pthread_mutex_unlock(&q->lock);
}
