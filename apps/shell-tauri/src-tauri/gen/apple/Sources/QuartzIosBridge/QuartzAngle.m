#import "QuartzRuntimeProbe.h"
#import <UIKit/UIKit.h>
#import <QuartzCore/CAMetalLayer.h>
#include <dlfcn.h>
#include <unistd.h>

#import "QuartzIosBridge.h"
extern CAMetalLayer *quartz_probe_game_begin(void);
extern void quartz_probe_result(int result);
extern void quartz_probe_game_end(CAMetalLayer *layer);

#define LOG(...) quartz_probe_event([NSString stringWithFormat:__VA_ARGS__])
#define LOAD(lib, ret, fn, ...) ret (*fn)(__VA_ARGS__) = (void *)dlsym(lib,#fn); \
    if (!fn) { LOG(@"ANGLE missing %s",#fn); return -1; }
#define E(...) LOAD(e,__VA_ARGS__)
#define G(...) LOAD(g,__VA_ARGS__)
#define CHECK(call) if (!(call)) { LOG(@"EGL fail %s error=%x",#call,eglGetError()); goto done; }

extern int quartz_input_snapshot(const uint64_t **events);
extern void pojavRewindEvents(void);
#include "QuartzFrame.h"

static int boundFrame(QuartzFrame *f) {
    return f->current()==f->ctx && f->currentSurface(0x3059)==f->surface; // EGL_DRAW
}

static int pollFrame(QuartzFrame *f,const uint64_t **events) {
    if(f->pending || !boundFrame(f)) return -1;
    int count=quartz_input_snapshot(events);
    if(count>0) f->taps=(int)((*events)[count-1]>>32);
    f->received+=count;
    if(count>f->peak) f->peak=count;
    f->uniform(f->loc,f->frames*.055f);
    f->pending=1;
    return count;
}

static int presentFrame(QuartzFrame *f) {
    if(!f->pending || !boundFrame(f)) return 0;
    int edge=f->frames==0 || f->frames==149;
    if(edge || f->taps!=f->lastTouch){
        unsigned char p[4]={0},q[4]={0};
        f->readPixels(f->w/2,f->h/2,1,1,0x1908,0x1401,p);
        f->readPixels(1,1,1,1,0x1908,0x1401,q);
        int valid=p[0]>245&&p[1]<10&&p[2]>245&&q[2]>35&&q[2]<70&&
            ((f->taps&1)?q[1]>105:q[1]<35);
        LOG(@"DRAW %d transitions=%d center=%u,%u,%u corner=%u,%u,%u %@",
            f->frames,f->taps,p[0],p[1],p[2],q[0],q[1],q[2],valid?@"OK":@"FAIL");
        if(!valid) return 0;
        if(edge) f->verified++;
        f->lastTouch=f->taps;
    }
    unsigned err=f->error();
    if(err){LOG(@"GL error=%x",err);return 0;}
    if(!f->swap(f->display,f->surface)){LOG(@"EGL swap failed");return 0;}
    pojavRewindEvents();
    f->frames++;
    f->pending=0;
    usleep(30000);
    return 1;
}
static int runAngle(CAMetalLayer *layer, BOOL desktop, QuartzGLCheck check, void *user) {
    LOG(@"BEGIN %@ %@", desktop?@"GL32_CORE":@"ES3",layer?@"window":@"pbuffer");
    NSString *dir = NSBundle.mainBundle.privateFrameworksPath;
    // Retain image handles for process lifetime. Do not publish GL names globally.
    void *g = dlopen([[dir stringByAppendingPathComponent:@"libGLESv2.framework/libGLESv2"] fileSystemRepresentation], RTLD_NOW|RTLD_LOCAL);
    if (!g) { LOG(@"GLES load failed %s",dlerror()); return -1; }
    void *e = dlopen([[dir stringByAppendingPathComponent:@"libEGL.framework/libEGL"] fileSystemRepresentation], RTLD_NOW|RTLD_LOCAL);
    if (!e) { LOG(@"EGL load failed %s",dlerror()); return -1; }
    E(void *,eglGetDisplay,void *)
    E(unsigned,eglInitialize,void *,int *,int *)
    E(unsigned,eglBindAPI,unsigned)
    E(unsigned,eglChooseConfig,void *,const int *,void **,int,int *)
    E(void *,eglCreatePbufferSurface,void *,void *,const int *)
    E(const char *,eglQueryString,void *,int)
    E(void *,eglCreateWindowSurface,void *,void *,void *,const int *)
    E(void *,eglCreateContext,void *,void *,void *,const int *)
    E(unsigned,eglMakeCurrent,void *,void *,void *,void *)
    E(unsigned,eglQuerySurface,void *,void *,int,int *)
    E(void *,eglGetCurrentContext,void)
    E(void *,eglGetCurrentSurface,int)
    E(unsigned,eglSwapInterval,void *,int)
    E(unsigned,eglSwapBuffers,void *,void *)
    E(unsigned,eglDestroyContext,void *,void *)
    E(unsigned,eglDestroySurface,void *,void *)
    E(unsigned,eglTerminate,void *)
    E(unsigned,eglReleaseThread,void)
    E(int,eglGetError,void)
    G(const unsigned char *,glGetString,unsigned)
    G(void,glGetIntegerv,unsigned,int *)
    G(void,glGenVertexArrays,int,unsigned *)
    G(void,glGenBuffers,int,unsigned *)
    G(void,glBindBuffer,unsigned,unsigned)
    G(void,glBufferData,unsigned,ptrdiff_t,const void *,unsigned)
    G(void,glEnableVertexAttribArray,unsigned)
    G(void,glVertexAttribPointer,unsigned,int,unsigned,unsigned char,int,const void *)
    G(void,glBindAttribLocation,unsigned,unsigned,const char *)
    G(void,glBindVertexArray,unsigned)
    G(unsigned,glGetError,void)
    G(unsigned,glCreateShader,unsigned)
    G(void,glShaderSource,unsigned,int,const char *const *,const int *)
    G(void,glCompileShader,unsigned)
    G(void,glGetShaderiv,unsigned,unsigned,int *)
    G(void,glGetShaderInfoLog,unsigned,int,int *,char *)
    G(unsigned,glCreateProgram,void)
    G(void,glAttachShader,unsigned,unsigned)
    G(void,glLinkProgram,unsigned)
    G(void,glGetProgramiv,unsigned,unsigned,int *)
    G(void,glGetProgramInfoLog,unsigned,int,int *,char *)
    G(void,glUseProgram,unsigned)
    G(void,glViewport,int,int,int,int)
    G(void,glClearColor,float,float,float,float)
    G(void,glClear,unsigned)
    G(void,glDrawArrays,unsigned,int,int)
    G(void,glReadPixels,int,int,int,int,unsigned,unsigned,void *)
    G(int,glGetUniformLocation,unsigned,const char *)
    G(void,glUniform1f,int,float)
    int received=0,peak=0;
    int major=0,minor=0,n=0,w=0,h=0,ok=0,frames=0,verified=0;
    void *cfg=NULL,*surface=NULL,*ctx=NULL;
    const int attrs[]={0x3024,8,0x3023,8,0x3022,8,0x3021,8,0x3025,24,
                       0x3033,layer?4:1,0x3040,desktop?8:64,0x3038};
    const int core[]={0x3098,3,0x30FB,2,0x30FD,1,0x3038};
    const int size[]={0x3057,64,0x3056,64,0x3038};
    const int version[]={0x3098,3,0x3038};
    LOG(@"ANGLE loaded");
    void *d=eglGetDisplay(NULL);
    CHECK(d)
    CHECK(eglInitialize(d,&major,&minor))
    LOG(@"EGL %d.%d",major,minor);
    LOG(@"EGL APIs=%s",eglQueryString(d,0x308D) ?: "unknown");
    CHECK(eglBindAPI(desktop?0x30A2:0x30A0))
    CHECK(eglChooseConfig(d,attrs,&cfg,1,&n) && n)
    if(layer) LOG(@"EGL window begin");
    surface=layer ? eglCreateWindowSurface(d,cfg,(__bridge void *)layer,NULL)
                  : eglCreatePbufferSurface(d,cfg,size);
    CHECK(surface)
    ctx=eglCreateContext(d,cfg,NULL,desktop?core:version);
    CHECK(ctx)
    CHECK(eglMakeCurrent(d,surface,surface,ctx))
    CHECK(eglQuerySurface(d,surface,0x3057,&w))
    CHECK(eglQuerySurface(d,surface,0x3056,&h))
    LOG(@"GL %dx%d vendor=%s renderer=%s version=%s",w,h,glGetString(0x1F00),glGetString(0x1F01),glGetString(0x1F02));
    const char *src[]={
        "#version 300 es\nin vec2 p;uniform float a;void main(){float c=cos(a),s=sin(a);gl_Position=vec4(mat2(c,s,-s,c)*p,0,1);}",
        "#version 300 es\nprecision highp float;out vec4 color;void main(){color=vec4(0,1,1,1);}"};
    if(desktop){
        int mask=0;
        glGetIntegerv(0x9126,&mask);
        LOG(@"GL profile mask=%x",mask);
        if(!(mask&1)){LOG(@"Core profile unavailable");goto done;}
        src[0]="#version 150\nin vec2 p;uniform float a;void main(){float c=cos(a),s=sin(a);gl_Position=vec4(mat2(c,s,-s,c)*p,0,1);}";
        src[1]="#version 150\nout vec4 color;void main(){color=vec4(1.0,0.0,1.0,1.0);}";
    }
    unsigned vao=0;
    glGenVertexArrays(1,&vao);
    glBindVertexArray(vao);
    const float vertices[]={0,.85f,-.74f,-.43f,.74f,-.43f};
    unsigned vbo=0;
    glGenBuffers(1,&vbo);
    glBindBuffer(0x8892,vbo);
    glBufferData(0x8892,sizeof vertices,vertices,0x88E4);
    glVertexAttribPointer(0,2,0x1406,0,0,NULL);
    glEnableVertexAttribArray(0);
    char info[512]={0};
    unsigned program=glCreateProgram();
    for(int i=0;i<2;i++){
        unsigned shader=glCreateShader(i?0x8B30:0x8B31);
        glShaderSource(shader,1,&src[i],NULL);
        glCompileShader(shader);
        glGetShaderiv(shader,0x8B81,&ok);
        if(!ok){glGetShaderInfoLog(shader,sizeof info,NULL,info);LOG(@"compile %d %s",i,info);goto done;}
        glAttachShader(program,shader);
    }
    glBindAttribLocation(program,0,"p");
    glLinkProgram(program);
    glGetProgramiv(program,0x8B82,&ok);
    if(!ok){glGetProgramInfoLog(program,sizeof info,NULL,info);LOG(@"link %s",info);goto done;}
    glUseProgram(program);
    int loc=glGetUniformLocation(program,"a");
    glViewport(0,0,w,h);
    glClearColor(.04f,.08f,.2f,1);
    QuartzFrame state={
        .ctx=ctx,.display=d,.surface=surface,.w=w,.h=h,.loc=loc,.lastTouch=-1,
        .getString=(void *)glGetString,.color=(void *)glClearColor,
        .clear=(void *)glClear,.draw=(void *)glDrawArrays,
        .current=eglGetCurrentContext,.currentSurface=eglGetCurrentSurface,
        .bind=eglMakeCurrent,.query=eglQuerySurface,.interval=eglSwapInterval,
        .swap=eglSwapBuffers,.uniform=glUniform1f,.readPixels=glReadPixels,.error=glGetError,
        .poll=pollFrame,.present=presentFrame
    };
    if(check && check(user,&state)) verified=state.verified;
    if(state.pending) pojavRewindEvents();
    frames=state.frames;
    received=state.received;
    peak=state.peak;
done:
    if(layer) LOG(@"Q6J input received=%d peak=%d",received,peak);
    if(layer) LOG(@"SWAP %d/150",frames);

    if(d){
        if(ctx) eglMakeCurrent(d,NULL,NULL,NULL);
        if(ctx) eglDestroyContext(d,ctx);
        if(surface) eglDestroySurface(d,surface);
        eglTerminate(d);
    }
    eglReleaseThread();
    LOG(@"ANGLE end");
    return verified==2 ? frames : -2;
}


// JNI calls from a Java worker. Only UIKit operations go to the main queue.
__attribute__((visibility("default"),used))
int quartz_q6_render(QuartzGLCheck check, void *user) {
    @autoreleasepool {
        if (NSThread.isMainThread) return -11;
        LOG(@"Q6 Java thread requesting surface");
        dispatch_semaphore_t ready=dispatch_semaphore_create(0);
        __block CAMetalLayer *layer=nil;
        dispatch_async(dispatch_get_main_queue(), ^{
            layer=quartz_probe_game_begin();
            dispatch_semaphore_signal(ready);
        });
        if(dispatch_semaphore_wait(ready,dispatch_time(DISPATCH_TIME_NOW,5*NSEC_PER_SEC))){
            dispatch_async(dispatch_get_main_queue(), ^{quartz_probe_game_end(layer);});
            LOG(@"Q6 UIKit timeout");
            return -12;
        }
        if(!layer) return -13;
        usleep(250000);
        int result=runAngle(layer,YES,check,user);
        dispatch_semaphore_t finished=dispatch_semaphore_create(0);
        dispatch_async(dispatch_get_main_queue(), ^{
            quartz_probe_result(result);
            quartz_probe_game_end(layer);
            LOG(@"Q6 disposed ready=%d",quartz_ios_surface_ready());
            dispatch_semaphore_signal(finished);
        });
        if(dispatch_semaphore_wait(finished,dispatch_time(DISPATCH_TIME_NOW,5*NSEC_PER_SEC))) return -14;
        return quartz_ios_surface_ready() ? -15 : result;
    }
}
