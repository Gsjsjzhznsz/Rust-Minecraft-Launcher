#pragma once
#include "QuartzEvents.h"
#include <math.h>
#include <stdlib.h>
#include <ctype.h>
// Clamp the arrow tip (not its image center) inside the drawable.
static inline double qcPointerAxis(double position, double delta, double extent) {
    if (!isfinite(position+delta) || !isfinite(extent) || extent<=1) return 0;
    double next=position+delta;
    return next<0 ? 0 : next>extent-1 ? extent-1 : next;
}
// Once a drag leaves the tap radius it cannot turn back into a tap.
typedef struct { double x,y,start; int eligible; } QCTap;
static inline int qcTapUpdate(QCTap *tap,double x,double y,double now,int single) {
    double dx=x-tap->x,dy=y-tap->y;
    tap->eligible=tap->eligible && single && dx*dx+dy*dy<=36 &&
                  now>=tap->start && now-tap->start<=0.30;
    return tap->eligible;
}
// Direction bits W A S D. A zero component is valid for cardinal directions.
static inline unsigned qcDirections(double x,double y) {
    if(!isfinite(x)||!isfinite(y)||x*x+y*y<.35*.35) return 0;
    unsigned m=0;
    if(fabs(x)>fabs(y)*.41421356237) m|=x>0?8:2;
    if(fabs(y)>fabs(x)*.41421356237) m|=y>0?4:1;
    return m;
}
static inline int qcScan(int key) {
    if(key<1) return 0;
    for(int i=4;i<232;i++) if(quartzHID(i)==key) return i;
    return 0;
}
// After Amethyst variable and px/dp substitution, evaluate arithmetic only.
static inline double qcExpr(const char **p,int prec,int depth) {
    if(depth>48) return NAN;
    while(isspace((unsigned char)**p)) ++*p;
    double a;
    if(**p=='(') {
        ++*p; a=qcExpr(p,0,depth+1);
        if(**p!=')') return NAN;
        ++*p;
    } else if(**p=='-'||**p=='+') {
        char op=*(*p)++; a=qcExpr(p,3,depth+1); if(op=='-') a=-a;
    } else {
        char *end; a=strtod(*p,&end);
        if(end==*p) return NAN;
        *p=end;
    }
    for(;;) {
        while(isspace((unsigned char)**p)) ++*p;
        char op=**p;
        int rank=(op=='+'||op=='-')?1:(op=='*'||op=='/')?2:0;
        if(rank<=prec) return a;
        ++*p;
        double b=qcExpr(p,rank,depth+1);
        if(!isfinite(b)) return NAN;
        a=op=='+'?a+b:op=='-'?a-b:op=='*'?a*b:b==0?NAN:a/b;
    }
}
static inline double qcPosition(const char *s) {
    if(!s) return 0;
    double v=qcExpr(&s,0,0);
    return !*s && isfinite(v) && fabs(v)<100000?v:0;
}
