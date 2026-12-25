#include "QuartzControls.h"
#include "QuartzDisplay.h"
#include "QuartzWindow.h"
#include <assert.h>
static int edges;
static int sink(void *user,int kind,double a,double b) {
    int *n=user;
    if(!kind) assert(a==30 && b==15);
    else if(kind==1) assert(a==((++*n)&1));
    else assert(kind==3 && a==((++edges)&1));
    return 1;
}
int main(void) {
    QuartzDisplayTrace d={0};
    quartzRecordDisplay(&d,10);
    quartzRecordDisplay(&d,10.016);
    quartzRecordDisplay(&d,0);
    quartzRecordDisplay(&d,9);
    quartzRecordDisplay(&d,NAN);
    QuartzDisplayTrace first=quartzTakeDisplay(&d);
    assert(first.shown==2 && first.invalid==3 && first.over50==0);
    quartzRecordDisplay(&d,10.216);
    assert(d.shown==1 && d.over180==1 && d.over100==1 && d.over50==1);
    assert(fabs(d.worst-200)<0.001 && d.at==10.216);

    assert(qcPointerAxis(20,5,100)==25 && qcPointerAxis(5,-12,100)==0);
    assert(qcPointerAxis(95,10,100)==99 && qcPointerAxis(600,0,400)==399);
    assert(!qcPointerAxis(NAN,0,100) && !qcPointerAxis(7,0,0));
    assert(quartzFramebufferEvent(UINT64_C(0x1ffffffff),440,956)==((UINT64_C(1)<<32)|(439<<16)|955));
    assert(quartzFramebufferEvent(0x80008000,956,440)==((478<<16)|220));
    assert(quartzFramebufferEvent(0,1,1)==0);
    int width,height;
    assert(quartzDrawableSize(800,400,3,&width,&height) && width==1280 && height==640);
    assert(quartzDrawableSize(200,400,2,&width,&height) && width==800 && height==400);
    assert(quartzDrawableSize(440,956,3,&width,&height) && width==1280 && height==589);
    assert(quartzDrawableSize(956,440,3,&width,&height) && width==1280 && height==589);
    QCTap tap={10,20,1,1};
    assert(qcTapUpdate(&tap,12,20,1.1,1));
    assert(!qcTapUpdate(&tap,10,30,1.2,1) && !qcTapUpdate(&tap,10,20,1.21,1));
    tap=(QCTap){10,20,1,1};
    assert(!qcTapUpdate(&tap,10,20,1.4,1));
    tap=(QCTap){10,20,1,1};
    assert(!qcTapUpdate(&tap,10,20,1.1,0));
    assert(!quartzDrawableSize(0,100,2,&width,&height));
    assert(!quartzDrawableSize(100,NAN,2,&width,&height));
    assert(quartzFrameMilestone(1) && quartzFrameMilestone(120) && !quartzFrameMilestone(0));
    QuartzWindow w={0};
    quartzDefaultHints(&w);
    assert(quartzHint(&w,0x22001,0x30001) && !quartzHint(&w,0x22001,0x30002));
    assert(quartzHint(&w,0x2200b,0x36001) && !quartzHint(&w,0x2200b,0));
    assert(quartzHint(&w,0x22006,1) && !quartzHint(&w,0x22006,2));
    assert(quartzHint(&w,0x22002,3) && quartzHint(&w,0x22003,2));
    assert(quartzHint(&w,0x22008,0x32001));
    QuartzWindow mg=w;
    assert(!quartzOpen(&mg,640,480,3,0,1));
    assert(quartzOpen(&mg,640,480,4,0,1));
    assert(!quartzOpen(&w,640,480,3,1,1));
    assert(!quartzOpen(&w,640,480,3,3,0));
    assert(quartzOpen(&w,640,480,3,3,1));
    assert(!quartzOpen(&w,640,480,3,3,1));
    assert(quartzSelectMonitor(&w,42,42,640,480));
    assert(!quartzSelectMonitor(&w,42,99,640,480));
    assert(!quartzSelectMonitor(&w,42,0,0,480) && w.monitor==42);
    assert(quartzSelectMonitor(&w,42,0,640,480) && w.monitor==0);
    assert(!quartzMode(&w,0x33005,1));
    assert(quartzMode(&w,0x33001,0x34003));
    w.virtualX=30; w.virtualY=15;
    int count=0;
    uint64_t event=((uint64_t)4<<32)|(30<<16)|15;
    assert(quartzDispatch(&w,event,sink,&count));
    assert(quartzDispatch(&w,event,sink,&count));
    assert(count==0 && edges==4 && w.transitions==4);
    assert(quartzMode(&w,0x33001,0x34001));
    assert(quartzButton(&w,-1,1,sink,&count));
    assert(quartzButton(&w,0,1,sink,&count));
    assert(quartzButton(&w,-1,0,sink,&count) && count==1);
    assert(quartzButton(&w,0,0,sink,&count) && count==2);
    assert(quartzButton(&w,2,1,sink,&count) && w.buttons==4);
    assert(quartzButton(&w,2,0,sink,&count) && !w.buttons);
    assert(quartzTrackpad(&w,30,15,0,sink,&count) && count==4);
    assert(quartzTrackpad(&w,30,15,1,sink,&count) && count==6 && !w.touchLeft);
    assert(quartzButton(&w,0,1,sink,&count));
    assert(quartzTrackpad(&w,30,15,1,sink,&count) && count==7 && w.buttons==1);
    assert(quartzButton(&w,0,0,sink,&count) && count==8);
    assert(quartzMode(&w,0x33001,0x34003));
    assert(quartzTrackpad(&w,99,88,1,sink,&count) && count==8 && w.virtualX==30);
    assert(qcScan(87)==26 && qcScan(65)==4 && qcScan(83)==22 && qcScan(68)==7);
    assert(qcScan(256)==41 && qcScan(32)==44 && qcScan(340)==225);
    assert(qcDirections(-1,0)==2 && qcDirections(1,0)==8 && qcDirections(0,1)==4);
    assert(qcDirections(-1,1)==6 && qcDirections(1,-1)==9 && !qcDirections(0,.34));
    assert(qcPosition(" 2 * (3 + 4) / 2 - 1")==6 && qcPosition("1/0")==0);
    assert(qcPosition("2+bad")==0 && qcPosition("1 + 2*3")==7);
    assert(!qcDirections(.1,.1) && qcDirections(0,-1)==1);
    assert(qcDirections(-1,-1)==3 && qcDirections(1,1)==12);
}
