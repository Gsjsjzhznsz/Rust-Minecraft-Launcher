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
