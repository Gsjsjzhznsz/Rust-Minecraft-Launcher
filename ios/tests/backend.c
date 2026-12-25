#include "QuartzContact.h"
#include "QuartzEvents.h"
#include "QuartzFiles.h"
#include "QuartzMemory.h"
#include "QuartzInput.h"
#include <assert.h>
#include <math.h>
static int reserve(int mb) { return mb<=1200; }
static int accept(int mb) { return mb!=2048; }
static int reject(int mb) { return -1; }
int main(void) {
    double cpu=quartzProcessSeconds();
    assert(cpu>=0 && quartzProcessSeconds()>=cpu);
    assert(quartzZinkHeap(4096,6656)==1792);
    assert(quartzZinkHeap(4096,7168)==2304);
    assert(quartzShouldTrim(30,0,1500,1));
    assert(!quartzShouldTrim(31,30,500,1));
    assert(quartzShouldTrim(45,30,900,0));
    assert(!quartzShouldTrim(45,30,0,0));
    assert(quartzZinkHeap(4096,0)==2304);
    assert(quartzZinkHeap(4096,6400)==1536);
    assert(quartzZinkHeap(4096,5100)==1536);
    assert(quartzZinkHeap(1024,7000)==1024);
    assert(quartzHeap(0,4096,0,0,0,0,reserve,reject)==1024);
    assert(quartzHeap(1400,4096,0,0,0,0,reserve,reject)==1024);
    assert(quartzHeap(0,4096,896,800,1,0,reserve,reject)==512);
    assert(quartzHeap(0,4096,896,800,1,0,reserve,accept)==1024);
    assert(quartzHeap(0,4096,32,0,0,1,reserve,reject)==256);
    assert(quartzHeap(768,4096,4096,640,0,1,reserve,reject)==640);
    const uint64_t *events;
    quartzSurfaceActive(1);
    quartzPointer(NAN,0,1,1,1);
    quartzPointer(-1,999,100,100,1);
    quartzPointer(50,50,100,100,1);
    assert(quartz_input_snapshot(&events)==2);
    assert(events[0]==UINT64_C(0x10000ffff) && events[1]==UINT64_C(0x280008000));
    pojavRewindEvents();
    assert(quartzJnaModule("net/java/dev/jna/jna/5.19.1-mojang/jna-5.19.1-mojang.jar")==1);
    assert(quartzJnaModule("net/java/dev/jna/jna-platform/5.19.1-mojang/jna-platform-5.19.1-mojang.jar")==2);
    assert(!quartzJnaModule("net/java/dev/jna/jna/5.17.0/jna-5.17.0.jar"));
    assert(!quartzJnaModule(NULL));
    assert(quartzLibraryKind("org/lwjgl/a.jar",0)==QuartzDesktop);
    assert(quartzLibraryKind("../a.jar",0)==QuartzInvalid);
    assert(quartzLibraryKind("net/a.jar",1)==QuartzConditional);
    assert(quartzLibraryKind("net/a.jar",0)==QuartzPortable);
    assert(quartzAssetIndex("5") && !quartzAssetIndex("5/"));
    assert(quartzAssetHash("0123456789abcdef0123456789abcdef01234567"));
    assert(!quartzAssetHash("xyz"));
    QuartzEvent batch[QEventCapacity];
    QuartzContact c={0};
    // The first contact must not press a slider while waiting for a second.
    qcDirectContact(&c,10,20,100,100,0,1,0,0,0);
    qcDirectContact(&c,20,22,100,100,0.03,0,0,0,0);
    qcFinishContact(&c,100,100);
    qcListPan(0,40); qcListPan(0,-40);
    assert(!quartz_input_snapshot(&events));
    assert(quartzDrain(batch,0)==2 && batch[0].kind==QScroll && batch[0].b==1 && batch[1].b==-1);
    qcDirectContact(&c,10,20,100,100,1,1,0,0,0);
    qcDirectContact(&c,10,20,100,100,1.1,0,1,0,0);
    assert(quartzDrain(batch,0)==1 && batch[0].kind==QTap);
    qcDirectContact(&c,10,20,100,100,2,1,0,0,0);
    qcDirectContact(&c,35,20,100,100,2.2,0,0,0,0);
    qcFinishContact(&c,100,100);
    qcFinishContact(&c,100,100);
    assert(quartz_input_snapshot(&events)==3 && (events[2]>>32)%2==0);
    pojavRewindEvents();
    qcDirectContact(&c,10,20,100,100,3,1,0,0,0);
    qcDirectContact(&c,10,20,100,100,3.1,0,0,1,0);
    assert(!quartzDrain(batch,0) && !quartz_input_snapshot(&events));
    assert(quartzHID(4)==65 && quartzHID(41)==256 && quartzHID(79)==262);
    assert(quartzHID(225)==340 && quartzKeyLabel(-1,4)=='a');
    for(int i=0;i<200;i++) quartzCursor(i,0,400,200,0);
    quartzCursor(200,100,400,200,1);
    quartzCursor(300,150,400,200,0);
    assert(quartzDrain(batch,0)==3 && !quartzOverflow());
    assert(batch[0].kind==QHover && batch[1].kind==QTap && batch[2].kind==QHover);
    assert(batch[1].a==32768 && batch[1].b==32768 && batch[2].a==49152);
    assert(!quartz_input_snapshot(&events));
    quartzKey(4,1,1,'A');
    quartzKey(4,1,1,0);
    quartzKey(4,0,0,0);
    quartzScroll(40,80);
    quartzFocus(0);
    assert(quartzDrain(batch,0)==6);
    assert(batch[0].kind==QKey && batch[0].b==257 && batch[1].kind==QText);
    assert(batch[2].b==258 && batch[3].b==0 && batch[4].b==-2 && batch[5].kind==QFocus);
    assert(!quartzDrain(batch,0.001));
    qcMove(0,1); qcMove(1,1); qcMove(1,9); qcMove(9,8); qcMove(8,0);
    assert(quartzDrain(batch,0)==4);
    assert(batch[0].a==26 && batch[0].b==1 && batch[1].a==7 && batch[1].b==1);
    assert(batch[2].a==26 && batch[2].b==0 && batch[3].a==7 && batch[3].b==0);
    quartzMouse(1,1); quartzMouse(1,0); quartzMouse(3,1);
    quartzCommitText((uint16_t[]){0xd83d,0xde03,0xd800},3);
    assert(quartzDrain(batch,0)==3);
    assert(batch[0].kind==QMouse && batch[0].a==1 && batch[0].b==1);
    assert(batch[1].b==0 && batch[2].kind==QText && batch[2].a==0x1f603);
    quartzCommitText((uint16_t[]){0x5355,0x8eab,0x20,0xdc00,0x41},5);
    assert(quartzDrain(batch,0)==4);
    assert(batch[0].a==0x5355 && batch[1].a==0x8eab && batch[2].a==32 && batch[3].a==65);
    for(int i=0;i<=QEventCapacity;i++) quartzScroll(0,1);
    assert(quartzOverflow()==1 && quartzDrain(batch,0)==3);
    assert(batch[0].kind==QFocus && batch[0].a==0 && batch[1].a==1);
    quartzSurfaceActive(1);
    quartzSurfaceActive(0);
    quartzPointer(0,0,1,1,1);
    assert(!quartzSurfaceReady() && !quartzOverflow() && !quartz_input_snapshot(&events));
}
