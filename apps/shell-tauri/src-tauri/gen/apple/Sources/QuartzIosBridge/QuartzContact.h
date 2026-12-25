#pragma once
#include "QuartzInput.h"
#include "QuartzEvents.h"

// Menu contacts are provisional. Never press on first contact, since a
// second finger may turn it into a scroll before UIKit recognizes the pan.
typedef struct { double x,y,time; int pending,down; } QuartzContact;
static inline void qcFinishContact(QuartzContact *c,double w,double h) {
    if(c->down) quartzPointer(c->x,c->y,w,h,1);
    *c=(QuartzContact){0};
}
static inline void qcDirectContact(QuartzContact *c,double x,double y,double w,double h,
                                   double time,int begin,int end,int cancel,int captured) {
    if(cancel) { qcFinishContact(c,w,h); return; }
    if(begin) {
        *c=(QuartzContact){x,y,time,!captured,captured};
        if(captured) quartzPointer(x,y,w,h,1);
        return;
    }
    if(c->pending) {
        double dx=x-c->x,dy=y-c->y;
        if(dx*dx+dy*dy<36 || time-c->time<0.08) {
            if(end) {
                if(dx*dx+dy*dy<36) quartzCursor(c->x,c->y,w,h,1);
                *c=(QuartzContact){0};
            }
            return;
        }
        quartzPointer(c->x,c->y,w,h,1);
        c->pending=0;
        c->down=1;
    }
    if(c->down) {
        c->x=x; c->y=y;
        if(end) qcFinishContact(c,w,h);
        else quartzPointer(x,y,w,h,0);
    }
}
// UIKit translation and GLFW wheel events have opposite Y conventions.
// quartzScroll already inverts wheel Y for the explicit up/down mappings.
static inline void qcListPan(double x,double y) { quartzScroll(x,-y); }
