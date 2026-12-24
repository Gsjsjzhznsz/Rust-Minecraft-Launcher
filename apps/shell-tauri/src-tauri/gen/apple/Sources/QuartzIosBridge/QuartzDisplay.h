#pragma once
#include <math.h>

// Convert UIKit points once. Keep one scale for both axes and never upscale.
static inline int quartzDrawableSize(double width,double height,double scale,int *w,int *h) {
    if(!w || !h || !isfinite(width) || !isfinite(height) || !isfinite(scale) ||
       width<=0 || height<=0 || scale<=0) return 0;
    if(height>width) { double tmp=width; width=height; height=tmp; }
    double longest=width;
    if(scale>1280.0/longest) scale=1280.0/longest;
    *w=(int)(width*scale);
    *h=(int)(height*scale);
    return *w>=2 && *h>=2;
}

static inline int quartzFrameMilestone(int frame) {
    return frame>0 && (frame<=3 || frame==30 || frame==120 || frame%300==0);
}

// Display callbacks can arrive after a reporting boundary. Carry the last
// valid timestamp forward and never turn a zero or late sample into a stall.
typedef struct {
    double last, worst, at;
    unsigned shown, invalid, over50, over100, over180, missing;
} QuartzDisplayTrace;

static inline void quartzRecordDisplay(QuartzDisplayTrace *t,double seconds) {
    if(!isfinite(seconds) || seconds<=t->last) { t->invalid++; return; }
    if(t->last>0) {
        double ms=(seconds-t->last)*1000;
        if(ms>t->worst) { t->worst=ms; t->at=seconds; }
        t->over50+=ms>50;
        t->over100+=ms>100;
        t->over180+=ms>180;
    }
    t->last=seconds;
    t->shown++;
}
static inline QuartzDisplayTrace quartzTakeDisplay(QuartzDisplayTrace *t) {
    QuartzDisplayTrace sample=*t;
    *t=(QuartzDisplayTrace){.last=t->last};
    return sample;
}
