#pragma once
#include <math.h>
// Functional layout adapted from AngelAuraMC/Amethyst-iOS f98c413
// Natives/customcontrols/CustomControlsUtils.m (v8). Coordinates in safe-area units.
// Negative offsets anchor to the trailing/bottom edge. Codes 256..258 are mouse buttons.
enum { QCMenu=1, QCWorld=2, QCBoth=3, QCDrawer=4, QCBar=5 };
enum { QCMore=0, QCHide=-1, QCRuntime=-2, QCKeyboard=-3, QCMouseMode=-4, QCStick=-5 };
typedef struct { const char *name; int code,zone,x,y,w,h,toggle; } QuartzControl;
static const QuartzControl qcLayout[]={
    {"Runtime",QCRuntime,QCBoth,4,4,82,40,0},
    {"More",QCMore,QCBoth,90,4,70,40,0},
    {"Hide GUI",QCHide,QCBoth,-82,4,78,40,0},
    {"Pause",41,QCWorld,-168,4,82,40,0},
    {"Exit Menu",41,QCMenu,-168,4,82,40,0},
    {"Inventory",8,QCWorld,-256,4,84,40,0},
    {"Shift",225,QCBoth,4,-240,64,58,1},
    {"Sprint",224,QCWorld,72,-240,64,58,1},
    {"Left\nClick",256,QCBoth,-142,-154,66,66,0},
    {"Right\nClick",257,QCBoth,-72,-154,66,66,0},
    {"Middle\nClick",258,QCBoth,-72,-224,66,66,0},
    {"Jump",44,QCWorld,-72,-84,66,66,0},
    {"",QCStick,QCWorld,4,-178,172,172,0},
    {"Third person",62,QCDrawer,4,48,100,40,0},
    {"Debug Menu",60,QCDrawer,108,48,100,40,0},
    {"Mouse Toggle",QCMouseMode,QCDrawer,212,48,100,40,1},
    {"Chat",23,QCDrawer,316,48,80,40,0},
    {"Keyboard",QCKeyboard,QCDrawer,400,48,92,40,0},
    {"Player List",43,QCDrawer,496,48,90,40,1},
    {"1",30,QCBar,4,48,44,40,0},{"2",31,QCBar,52,48,44,40,0},
    {"3",32,QCBar,100,48,44,40,0},{"4",33,QCBar,148,48,44,40,0},
    {"5",34,QCBar,196,48,44,40,0},{"6",35,QCBar,244,48,44,40,0},
    {"7",36,QCBar,292,48,44,40,0},{"8",37,QCBar,340,48,44,40,0},
    {"9",38,QCBar,388,48,44,40,0},{"Drop",20,QCBar,436,48,64,40,0},
    {"Swap",9,QCBar,504,48,66,40,0}
};
enum { QCCount=sizeof(qcLayout)/sizeof(*qcLayout) };
static inline unsigned qcDirections(double x,double y) {
    if(x*x+y*y<0.0324) return 0;
    unsigned m=0;
    if(fabs(x)>fabs(y)*0.41421356) m|=x>0?8:2;
    if(fabs(y)>fabs(x)*0.41421356) m|=y>0?4:1;
    return m;
}
static inline double qcScale(double w,double h) {
    return fmin(1.3,fmin(w/600,h/340));
}
