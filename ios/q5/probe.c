#include <stdio.h>
#include <time.h>
#include <jni.h>
#include <dlfcn.h>

// Match QuartzRuntimeProbe.m bit order. Lookup only, never call an unverified ABI.
JNIEXPORT jint JNICALL Java_quartz_ios_runtime_QuartzProbe_bridgeMask(JNIEnv *env, jclass type) {
    const char *names[] = {"quartz_q6_render","pojavRewindEvents"};
    jint mask = 0;
    for (int i = 0; i < 2; ++i)
        if (dlsym(RTLD_DEFAULT, names[i])) mask |= 1 << i;
    return mask;
}

#include <stdint.h>
struct JavaCall { JNIEnv *env; jclass type; jmethodID method; };
#include "../../apps/shell-tauri/src-tauri/gen/apple/Sources/QuartzIosBridge/QuartzFrame.h"

static _Thread_local QuartzFrame *active;
static _Thread_local struct timespec origin;
JNIEXPORT jdouble JNICALL Java_quartz_ios_NativeWindow_time(JNIEnv *env,jclass type) {
    struct timespec now;
    if(!active || clock_gettime(CLOCK_MONOTONIC,&now)) return 0;
    return (now.tv_sec-origin.tv_sec)+(now.tv_nsec-origin.tv_nsec)*1e-9;
}
JNIEXPORT jlong JNICALL Java_quartz_ios_NativeWindow_display(JNIEnv *env,jclass type) {
    return active ? (jlong)(uintptr_t)active->display : 0;
}
JNIEXPORT jint JNICALL Java_quartz_ios_NativeWindow_refresh(JNIEnv *env,jclass type) {
    return active ? active->refresh : 0;
}
static int check_gl(void *context, QuartzFrame *f) {
    struct JavaCall *call=context;
    JNIEnv *env=call->env;
    if(active) return 0;
    quartzDefaultHints(&f->window);
    clock_gettime(CLOCK_MONOTONIC,&origin);
    active=f;
    jint result=(*env)->CallStaticIntMethod(env,call->type,call->method,
        (jlong)(uintptr_t)f->getString,(jlong)(uintptr_t)f->color,(jlong)(uintptr_t)f->clear,
        (jlong)(uintptr_t)f->draw,(jlong)(uintptr_t)f->ctx);
    active=NULL;
    return (*env)->ExceptionCheck(env) ? -24 : result;
}

static QuartzFrame *lookup(jlong id) {
    return active && active->window.open && id==(jlong)(uintptr_t)active->ctx ? active : NULL;
}

JNIEXPORT jboolean JNICALL Java_quartz_ios_NativeWindow_hint(JNIEnv *env,jclass type,jint key,jint value) {
    if(!active) return JNI_FALSE;
    if(!key) { quartzDefaultHints(&active->window); return JNI_TRUE; }
    return quartzHint(&active->window,key,value);
}

JNIEXPORT jlong JNICALL Java_quartz_ios_NativeWindow_open(JNIEnv *env,jclass type,jint w,jint h,jlong monitor,jlong share) {
    QuartzFrame *f=active;
    if(!f || (monitor && monitor!=(jlong)(uintptr_t)f->display) || share || f->current()!=f->ctx) return 0;
    int major=0,minor=0,mask=0;
    f->integer(0x821B,&major); f->integer(0x821C,&minor); f->integer(0x9126,&mask);
    fprintf(stderr,"Q7G C_WINDOW request=%d.%d actual=%d.%d mask=%d\n",
        f->window.major,f->window.minor,major,minor,mask);
    return quartzOpen(&f->window,w,h,major,minor,mask) ? (jlong)(uintptr_t)f->ctx : 0;
}

JNIEXPORT jboolean JNICALL Java_quartz_ios_NativeWindow_closing(JNIEnv *env,jclass type,jlong token,jint update) {
    QuartzFrame *f=lookup(token);
    if(!f) return JNI_TRUE;
    if(update>=0) f->window.closing=update!=0;
    return f->window.closing;
}

JNIEXPORT jint JNICALL Java_quartz_ios_NativeWindow_mouse(JNIEnv *env,jclass type,jlong token) {
    QuartzFrame *f=lookup(token);
    return f ? f->window.transitions&1 : 0;
}

JNIEXPORT void JNICALL Java_quartz_ios_NativeWindow_destroy(JNIEnv *env,jclass type,jlong token) {
    QuartzFrame *f=lookup(token);
    if(f) f->window.open=0;
}

JNIEXPORT jboolean JNICALL Java_quartz_ios_NativeWindow_inputMode(JNIEnv *env,jclass type,jlong token,jint mode,jint value) {
    QuartzFrame *f=lookup(token);
    return f && quartzMode(&f->window,mode,value);
}
JNIEXPORT jboolean JNICALL Java_quartz_ios_NativeWindow_position(JNIEnv *env,jclass type,jlong token,jdouble x,jdouble y) {
    QuartzFrame *f=lookup(token);
    if(!f) return JNI_FALSE;
    f->window.virtualX=x;
    f->window.virtualY=y;
    return JNI_TRUE;
}

static int dispatch_event(void *opaque,int kind,double a,double b) {
    struct JavaCall *call=opaque;
    JNIEnv *env=call->env;
    (*env)->CallStaticVoidMethod(env,call->type,call->method,kind,a,b);
    return !(*env)->ExceptionCheck(env);
}

JNIEXPORT jint JNICALL Java_quartz_ios_NativeWindow_pollEvents(JNIEnv *env,jclass type,jlong token,jclass callbacks,jdouble timeout) {
    QuartzFrame *f=lookup(token);
    if(!f || !callbacks) return -1;
    const uint64_t *events=NULL;
    int w=f->w,h=f->h;
    QuartzEvent extra[QEventCapacity];
    int n=f->drain(extra,timeout);
    int count=f->poll(f,&events);
    if(count<0 || (!n && count==0 && w==f->w && h==f->h)) return count;
    struct JavaCall call={env,callbacks,(*env)->GetStaticMethodID(env,callbacks,"dispatch","(IDD)V")};
    if(!call.method) return -1;
    if((w!=f->w || h!=f->h) && !dispatch_event(&call,2,f->w,f->h)) return -1;
    for(int i=0;i<count;i++)
        if(!quartzDispatch(&f->window,quartzFramebufferEvent(events[i],f->w,f->h),dispatch_event,&call)) return -1;
    for(int i=0;i<n;i++) {
        QuartzEvent e=extra[i];
        if(e.kind==QKey) f->keys[(int)e.a]=((int)e.b&255)!=0;
        if(e.kind==QFocus && !e.a) {
            for(int h=0;h<256;h++) if(f->keys[h]) {
                f->keys[h]=0;
                if(!dispatch_event(&call,QKey,h,0)) return -1;
            }
        }
        if(!dispatch_event(&call,e.kind,e.a,e.b)) return -1;
    }
    return count+n;
}

JNIEXPORT jint JNICALL Java_quartz_ios_NativeWindow_key(JNIEnv *env,jclass type,jlong token,jint key) {
    QuartzFrame *f=lookup(token);
    if(f && key>=0) for(int h=0;h<256;h++) if(f->keys[h] && quartzHID(h)==key) return 1;
    return 0;
}
JNIEXPORT jint JNICALL Java_quartz_ios_NativeWindow_translate(JNIEnv *env,jclass type,jint scan) {
    return quartzHID(scan);
}
JNIEXPORT jint JNICALL Java_quartz_ios_NativeWindow_label(JNIEnv *env,jclass type,jint key,jint scan) {
    return quartzKeyLabel(key,scan);
}

JNIEXPORT jboolean JNICALL Java_quartz_ios_NativeWindow_swapBuffers(JNIEnv *env,jclass type,jlong token) {
    return lookup(token) && active->present(active);
}

JNIEXPORT jint JNICALL Java_quartz_ios_runtime_QuartzProbe_render(JNIEnv *env, jclass type) {
    int (*draw)(QuartzGLCheck,void *) = dlsym(RTLD_DEFAULT, "quartz_q6_render");
    struct JavaCall call = {env,type,(*env)->GetStaticMethodID(env,type,"checkGL","(JJJJJ)I")};
    if (!call.method) return -16;
    return draw ? draw(check_gl,&call) : -10;
}

JNIEXPORT jlong JNICALL Java_quartz_ios_NativeWindow_current(JNIEnv *env,jclass type) {
    return active ? (jlong)(uintptr_t)active->current() : 0;
}

JNIEXPORT jboolean JNICALL Java_quartz_ios_NativeWindow_bind(JNIEnv *env,jclass type,jlong token) {
    QuartzFrame *f=active;
    if(!f || f->pending || (token && token!=(jlong)(uintptr_t)f->ctx)) return JNI_FALSE;
    void *surface=token ? f->surface : NULL;
    return f->bind(f->display,surface,surface,token ? f->ctx : NULL)!=0;
}

JNIEXPORT jlong JNICALL Java_quartz_ios_NativeWindow_size(JNIEnv *env,jclass type,jlong token) {
    QuartzFrame *f=active;
    int w=0,h=0;
    if(!f || token!=(jlong)(uintptr_t)f->ctx ||
        !f->query(f->display,f->surface,0x3057,&w) ||
        !f->query(f->display,f->surface,0x3056,&h) || w<=0 || h<=0) return 0;
    return ((jlong)w<<32)|(uint32_t)h;
}

JNIEXPORT jboolean JNICALL Java_quartz_ios_NativeWindow_interval(JNIEnv *env,jclass type,jint value) {
    return active && active->current()==active->ctx && active->interval(active->display,value);
}
