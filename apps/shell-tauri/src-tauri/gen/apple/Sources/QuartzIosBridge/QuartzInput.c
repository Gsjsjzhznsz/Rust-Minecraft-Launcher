#include "QuartzInput.h"
#include "QuartzInputBatch.h"
#include <stdatomic.h>
#include <math.h>

static QuartzInputBatch queue=QUARTZ_INPUT_INIT;
static atomic_int ready;

#include "QuartzEvents.h"
#include <sys/time.h>
static pthread_cond_t wake=PTHREAD_COND_INITIALIZER;
static QuartzEvent extra[QEventCapacity];
static int used;
static unsigned char held[256];

void quartzSurfaceActive(int active) {
    if(active) quartzInputReset(&queue);
    pthread_mutex_lock(&queue.lock);
    used=0;
    memset(held,0,sizeof held);
    atomic_store(&ready,active);
    pthread_cond_signal(&wake);
    pthread_mutex_unlock(&queue.lock);
}
int quartzSurfaceReady(void) { return atomic_load(&ready); }
static uint16_t normalize(double value,double extent) {
    if(value<=0) return 0;
    if(value>=extent) return 65535;
    return (uint16_t)(value/extent*65536);
}
void quartzPointer(double x,double y,double width,double height,int transition) {
    if(!quartzSurfaceReady() || !(width>0 && height>0) || !isfinite(x) || !isfinite(y)) return;
    quartzInputPush(&queue,normalize(x,width),normalize(y,height),transition,&wake);
}
int quartzOverflow(void) {
    pthread_mutex_lock(&queue.lock);
    int count=queue.overflow;
    pthread_mutex_unlock(&queue.lock);
    return count;
}
int quartz_input_snapshot(const uint64_t **events) {
    return quartzInputSnapshot(&queue,events);
}
__attribute__((visibility("default"),used))
void pojavRewindEvents(void) { quartzInputRewind(&queue); }

static void append(int kind,double a,double b) {
    if(used==QEventCapacity) {
        // Recover from overflow with an explicit release of all keys.
        queue.overflow++;
        used=0;
        memset(held,0,sizeof held);
        extra[used++]=(QuartzEvent){QFocus,0,0};
        extra[used++]=(QuartzEvent){QFocus,1,0};
    }
    extra[used++]=(QuartzEvent){kind,a,b};
    pthread_cond_signal(&wake);
}
// Trackpad motion never changes the direct-touch transition counter.
// Keep tap position and action together, even if the render thread lags.
void quartzCursor(double x,double y,double width,double height,int tap) {
    if(!quartzSurfaceReady() || !(width>0 && height>0) || !isfinite(x) || !isfinite(y)) return;
    pthread_mutex_lock(&queue.lock);
    if(!tap && used && extra[used-1].kind==QHover) --used;
    append(tap?QTap:QHover,normalize(x,width),normalize(y,height));
    pthread_mutex_unlock(&queue.lock);
}
void quartzKey(int hid,int down,int mods,uint32_t scalar) {
    if(hid<0 || hid>255 || !quartzSurfaceReady()) return;
    pthread_mutex_lock(&queue.lock);
    if(down || held[hid]) {
        int action=down ? (held[hid]?2:1) : 0;
        append(QKey,hid,(mods<<8)|action);
        held[hid]=down;
        if(down && scalar>=32 && scalar!=127 && scalar<=0x10ffff &&
           !(scalar>=0xd800 && scalar<=0xdfff) && !(scalar>=0xf700 && scalar<=0xf8ff))
            append(QText,scalar,mods);
    }
    pthread_mutex_unlock(&queue.lock);
}
void quartzScroll(double x,double y) {
    if(!quartzSurfaceReady() || (!x && !y)) return;
    pthread_mutex_lock(&queue.lock);
    append(QScroll,x/40.0,-y/40.0);
    pthread_mutex_unlock(&queue.lock);
}
void quartzFocus(int active) {
    pthread_mutex_lock(&queue.lock);
    if(!active) memset(held,0,sizeof held);
    if(quartzSurfaceReady()) append(QFocus,active,0);
    pthread_mutex_unlock(&queue.lock);
}
int quartzDrain(QuartzEvent *out,double timeout) {
    pthread_mutex_lock(&queue.lock);
    if(timeout>0 && !used && !queue.count) {
        struct timeval now;
        gettimeofday(&now,NULL);
        int64_t ns=(int64_t)now.tv_usec*1000+(int64_t)((timeout>86400?86400:timeout)*1e9);
        struct timespec deadline={now.tv_sec+ns/1000000000,ns%1000000000};
        while(!used && !queue.count && quartzSurfaceReady())
            if(pthread_cond_timedwait(&wake,&queue.lock,&deadline)) break;
    }
    int n=used;
    memcpy(out,extra,n*sizeof *out);
    used=0;
    pthread_mutex_unlock(&queue.lock);
    return n;
}

void quartzMouse(int index,int down) {
    if(index<0 || index>2 || !quartzSurfaceReady()) return;
    pthread_mutex_lock(&queue.lock);
    append(QMouse,index,!!down);
    pthread_mutex_unlock(&queue.lock);
}
// Replace a pending preview as a unit. Never evict keys for transient text.
void quartzCompose(const uint16_t *text,unsigned length) {
    if(!quartzSurfaceReady()) return;
    pthread_mutex_lock(&queue.lock);
    while(used && extra[used-1].kind==QCompose) --used;
    if(text && length && length<=96 && used+(int)length<QEventCapacity)
        for(unsigned i=0;i<length;i++) append(QCompose,text[i],0);
    append(QCompose,0,1);
    pthread_mutex_unlock(&queue.lock);
}

void quartzCommitText(const uint16_t *text,unsigned length) {
    if(!text || !length || !quartzSurfaceReady()) return;
    pthread_mutex_lock(&queue.lock);
    for(unsigned i=0;i<length;i++) {
        uint32_t value=text[i];
        if(value>=0xd800 && value<0xdc00 && i+1<length &&
           text[i+1]>=0xdc00 && text[i+1]<=0xdfff) {
            value=0x10000+((value-0xd800)<<10)+(text[++i]-0xdc00);
        }
        if(value>=32 && value!=127 && !(value>=0xd800 && value<=0xdfff))
            append(QText,value,0);
    }
    pthread_mutex_unlock(&queue.lock);
}

void qcMove(unsigned oldMask,unsigned mask) {
    static const int keys[]={26,4,22,7};
    for(int i=0;i<4;i++) if((oldMask^mask)&(1u<<i))
        quartzKey(keys[i],!!(mask&(1u<<i)),0,0);
}
