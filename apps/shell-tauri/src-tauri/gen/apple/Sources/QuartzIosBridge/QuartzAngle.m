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

static void runAngle(CAMetalLayer *layer) {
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
                       0x3033,5,0x3040,64,0x3038}; // window + pbuffer, ES3
    const int version[]={0x3098,3,0x3038};
    LOG(@"ANGLE loaded");
    void *d=eglGetDisplay(NULL);
    CHECK(d)
    CHECK(eglInitialize(d,&major,&minor))
    LOG(@"EGL %d.%d",major,minor);
    CHECK(eglBindAPI(0x30A0))
    CHECK(eglChooseConfig(d,attrs,&cfg,1,&n) && n)
    LOG(@"EGL window begin");
    surface=eglCreateWindowSurface(d,cfg,(__bridge void *)layer,NULL);
    CHECK(surface)
    ctx=eglCreateContext(d,cfg,NULL,version);
    CHECK(ctx)
    CHECK(eglMakeCurrent(d,surface,surface,ctx))
    CHECK(eglQuerySurface(d,surface,0x3057,&w))
    CHECK(eglQuerySurface(d,surface,0x3056,&h))
    LOG(@"GL %dx%d vendor=%s renderer=%s version=%s",w,h,glGetString(0x1F00),glGetString(0x1F01),glGetString(0x1F02));
    const char *src[]={
        "#version 300 es\nuniform float a;void main(){vec2 p=vec2[3](vec2(0,.85),vec2(-.74,-.43),vec2(.74,-.43))[gl_VertexID];float c=cos(a),s=sin(a);gl_Position=vec4(mat2(c,s,-s,c)*p,0,1);}",
        "#version 300 es\nprecision highp float;out vec4 color;void main(){color=vec4(0,1,1,1);}"};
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
    for(;frames<90;frames++){
        glClear(0x4000);
        glUniform1f(loc,frames*.055f);
        glDrawArrays(4,0,3);
        if(frames==0||frames==89){
            unsigned char p[4]={0},q[4]={0};
            glReadPixels(w/2,h/2,1,1,0x1908,0x1401,p);
            glReadPixels(1,1,1,1,0x1908,0x1401,q);
            LOG(@"DRAW %d center=%u,%u,%u corner=%u,%u,%u %@",frames,p[0],p[1],p[2],q[0],q[1],q[2],
                p[0]<10&&p[1]>245&&p[2]>245&&q[2]>35&&q[2]<70?@"OK":@"FAIL");
        }
        unsigned err=glGetError();
        if(err){LOG(@"GL error=%x",err);break;}
        CHECK(eglSwapBuffers(d,surface))
        usleep(30000);
    }
done:
    LOG(@"SWAP %d/90",frames);
    if(d){
        if(ctx) eglMakeCurrent(d,NULL,NULL,NULL);
        if(ctx) eglDestroyContext(d,ctx);
        if(surface) eglDestroySurface(d,surface);
        eglTerminate(d);
    }
    eglReleaseThread();
    LOG(@"ANGLE end");
}

void quartz_angle_start(void) {
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 2*NSEC_PER_SEC),dispatch_get_main_queue(),^{
        UIWindow *window=nil;
        for(UIScene *scene in UIApplication.sharedApplication.connectedScenes){
            if(scene.activationState!=UISceneActivationStateForegroundActive ||
               ![scene isKindOfClass:UIWindowScene.class]) continue;
            for(UIWindow *candidate in ((UIWindowScene *)scene).windows)
                if(candidate.isKeyWindow) window=candidate;
        }
        if(!window){LOG(@"ANGLE no key window");return;}
        QuartzAngleView *view=[[QuartzAngleView alloc] initWithFrame:CGRectMake(0,0,180,180)];
        view.center=CGPointMake(CGRectGetMidX(window.bounds),CGRectGetMidY(window.bounds));
        view.userInteractionEnabled=NO;
        [window addSubview:view];
        CAMetalLayer *layer=(CAMetalLayer *)view.layer;
        layer.contentsScale=window.screen.scale;
        layer.drawableSize=CGSizeMake(180*layer.contentsScale,180*layer.contentsScale);
        LOG(@"ANGLE layer %.0fx%.0f",layer.drawableSize.width,layer.drawableSize.height);
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW,200*NSEC_PER_MSEC),dispatch_get_global_queue(QOS_CLASS_USER_INITIATED,0),^{
            @autoreleasepool { runAngle(layer); }
            dispatch_async(dispatch_get_main_queue(),^{[view removeFromSuperview];});
        });
    });
}
