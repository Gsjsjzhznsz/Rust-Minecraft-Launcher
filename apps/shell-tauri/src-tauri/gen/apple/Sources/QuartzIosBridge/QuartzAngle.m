#import "QuartzRuntimeProbe.h"
#import <UIKit/UIKit.h>
#import <QuartzCore/CAMetalLayer.h>
#include <dlfcn.h>
#include <unistd.h>

@interface QuartzAngleView : UIView
@end
@implementation QuartzAngleView
+ (Class)layerClass { return CAMetalLayer.class; }
@end

#define LOG(...) quartz_probe_event([NSString stringWithFormat:__VA_ARGS__])
#define LOAD(lib, ret, fn, ...) ret (*fn)(__VA_ARGS__) = (void *)dlsym(lib,#fn); \
    if (!fn) { LOG(@"ANGLE missing %s",#fn); return; }
#define E(...) LOAD(e,__VA_ARGS__)
#define G(...) LOAD(g,__VA_ARGS__)
#define CHECK(call) if (!(call)) { LOG(@"EGL fail %s error=%x",#call,eglGetError()); goto done; }

static void runAngle(CAMetalLayer *layer, BOOL desktop) {
    LOG(@"BEGIN %@ %@", desktop?@"GL32_CORE":@"ES3",layer?@"window":@"pbuffer");
    NSString *dir = NSBundle.mainBundle.privateFrameworksPath;
    // Retain image handles for process lifetime. Do not publish GL names globally.
    void *g = dlopen([[dir stringByAppendingPathComponent:@"libGLESv2.framework/libGLESv2"] fileSystemRepresentation], RTLD_NOW|RTLD_LOCAL);
    if (!g) { LOG(@"GLES load failed %s",dlerror()); return; }
    void *e = dlopen([[dir stringByAppendingPathComponent:@"libEGL.framework/libEGL"] fileSystemRepresentation], RTLD_NOW|RTLD_LOCAL);
    if (!e) { LOG(@"EGL load failed %s",dlerror()); return; }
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
    E(unsigned,eglSwapBuffers,void *,void *)
    E(unsigned,eglDestroyContext,void *,void *)
    E(unsigned,eglDestroySurface,void *,void *)
    E(unsigned,eglTerminate,void *)
    E(unsigned,eglReleaseThread,void)
    E(int,eglGetError,void)
    G(const unsigned char *,glGetString,unsigned)
    G(void,glGetIntegerv,unsigned,int *)
    G(void,glGenVertexArrays,int,unsigned *)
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
    int major=0,minor=0,n=0,w=0,h=0,ok=0,frames=0;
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
        "#version 300 es\nuniform float a;void main(){vec2 p=vec2[3](vec2(0,.85),vec2(-.74,-.43),vec2(.74,-.43))[gl_VertexID];float c=cos(a),s=sin(a);gl_Position=vec4(mat2(c,s,-s,c)*p,0,1);}",
        "#version 300 es\nprecision highp float;out vec4 color;void main(){color=vec4(0,1,1,1);}"};
    if(desktop){
        int mask=0;
        glGetIntegerv(0x9126,&mask);
        LOG(@"GL profile mask=%x",mask);
        if(!(mask&1)){LOG(@"Core profile unavailable");goto done;}
        src[0]="#version 150\nuniform float a;void main(){vec2 p=vec2[3](vec2(0,.85),vec2(-.74,-.43),vec2(.74,-.43))[gl_VertexID];float c=cos(a),s=sin(a);gl_Position=vec4(mat2(c,s,-s,c)*p,0,1);}";
        src[1]="#version 150\nout vec4 color;void main(){color=vec4(0,1,1,1);}";
    }
    unsigned vao=0;
    glGenVertexArrays(1,&vao);
    glBindVertexArray(vao);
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
    glLinkProgram(program);
    glGetProgramiv(program,0x8B82,&ok);
    if(!ok){glGetProgramInfoLog(program,sizeof info,NULL,info);LOG(@"link %s",info);goto done;}
    glUseProgram(program);
    int loc=glGetUniformLocation(program,"a");
    glViewport(0,0,w,h);
    glClearColor(.04f,.08f,.2f,1);
    for(;frames<(layer?150:2);frames++){
        glClear(0x4000);
        glUniform1f(loc,frames*.055f);
        glDrawArrays(4,0,3);
        if(frames==0||frames==(layer?149:1)){
            unsigned char p[4]={0},q[4]={0};
            glReadPixels(w/2,h/2,1,1,0x1908,0x1401,p);
            glReadPixels(1,1,1,1,0x1908,0x1401,q);
            LOG(@"DRAW %d center=%u,%u,%u corner=%u,%u,%u %@",frames,p[0],p[1],p[2],q[0],q[1],q[2],
                p[0]<10&&p[1]>245&&p[2]>245&&q[2]>35&&q[2]<70?@"OK":@"FAIL");
        }
        unsigned err=glGetError();
        if(err){LOG(@"GL error=%x",err);break;}
        if(!layer) continue;
        CHECK(eglSwapBuffers(d,surface))
        usleep(30000);
    }
done:
    if(layer) LOG(@"SWAP %d/150",frames);
    else LOG(@"PBUFFER frames=%d/2",frames);
    if(d){
        if(ctx) eglMakeCurrent(d,NULL,NULL,NULL);
        if(ctx) eglDestroyContext(d,ctx);
        if(surface) eglDestroySurface(d,surface);
        eglTerminate(d);
    }
    eglReleaseThread();
    LOG(@"ANGLE end");
}

static BOOL usableWindow(UIWindow *w) {
    return w && !w.hidden && w.alpha>0 && w.rootViewController &&
        !CGRectIsEmpty(w.bounds) && (!w.windowScene ||
        w.windowScene.activationState==UISceneActivationStateForegroundActive);
}

static UIWindow *probeWindow(void) {
    UIApplication *app=UIApplication.sharedApplication;
    UIWindow *fallback=nil;
    for(UIScene *scene in app.connectedScenes){
        if(![scene isKindOfClass:UIWindowScene.class]) continue;
        for(UIWindow *w in ((UIWindowScene *)scene).windows){
            if(!usableWindow(w)) continue;
            if(w.isKeyWindow){LOG(@"WINDOW scene key");return w;}
            if(w.windowLevel==UIWindowLevelNormal) fallback=w;
        }
    }
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
    if(usableWindow(app.keyWindow)){LOG(@"WINDOW legacy key");return app.keyWindow;}
    id<UIApplicationDelegate> delegate=app.delegate;
    if([delegate respondsToSelector:@selector(window)] && usableWindow(delegate.window)){
        LOG(@"WINDOW delegate");return delegate.window;
    }
    for(UIWindow *w in app.windows.reverseObjectEnumerator){
        if(usableWindow(w) && w.windowLevel==UIWindowLevelNormal){
            if(!fallback) fallback=w;
            break;
        }
    }
    LOG(@"WINDOW scenes=%lu windows=%lu fallback=%d",(unsigned long)app.connectedScenes.count,
        (unsigned long)app.windows.count,fallback!=nil);
#pragma clang diagnostic pop
    return fallback;
}

static void attachAngle(int attempt) {
    UIWindow *window=probeWindow();
    if(!window){
        if(attempt<12) dispatch_after(dispatch_time(DISPATCH_TIME_NOW,500*NSEC_PER_MSEC),
            dispatch_get_main_queue(),^{attachAngle(attempt+1);});
        else LOG(@"WINDOW timeout");
        return;
    }
    UIView *panel=[[UIView alloc] initWithFrame:CGRectMake(0,0,232,266)];
    panel.center=CGPointMake(CGRectGetMidX(window.bounds),CGRectGetMidY(window.bounds));
    panel.autoresizingMask=UIViewAutoresizingFlexibleLeftMargin|UIViewAutoresizingFlexibleRightMargin|
        UIViewAutoresizingFlexibleTopMargin|UIViewAutoresizingFlexibleBottomMargin;
    panel.userInteractionEnabled=NO;
    panel.backgroundColor=UIColor.systemOrangeColor;
    UILabel *title=[[UILabel alloc] initWithFrame:CGRectMake(0,0,232,34)];
    title.text=@"Quartz Q3 · ANGLE";
    title.textColor=UIColor.blackColor;
    title.textAlignment=NSTextAlignmentCenter;
    [panel addSubview:title];
    QuartzAngleView *view=[[QuartzAngleView alloc] initWithFrame:CGRectMake(6,34,220,220)];
    [panel addSubview:view];
    [window addSubview:panel];
    CAMetalLayer *layer=(CAMetalLayer *)view.layer;
    layer.contentsScale=window.screen.scale;
    layer.drawableSize=CGSizeMake(220*layer.contentsScale,220*layer.contentsScale);
    LOG(@"WINDOW attached=%d attempt=%d layer=%.0fx%.0f",view.window==window,attempt,
        layer.drawableSize.width,layer.drawableSize.height);
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW,300*NSEC_PER_MSEC),
        dispatch_get_global_queue(QOS_CLASS_USER_INITIATED,0),^{
        @autoreleasepool {runAngle(layer,NO);}
        dispatch_async(dispatch_get_main_queue(),^{
            title.text=@"Quartz Q3 · END";
            dispatch_after(dispatch_time(DISPATCH_TIME_NOW,NSEC_PER_SEC),dispatch_get_main_queue(),^{
                [panel removeFromSuperview];
                LOG(@"WINDOW removed");
            });
        });
    });
}

void quartz_angle_start(void) {
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED,0),^{
        @autoreleasepool {
            runAngle(nil,NO);
            runAngle(nil,YES);
        }
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW,NSEC_PER_SEC),
            dispatch_get_main_queue(),^{attachAngle(0);});
    });
}
