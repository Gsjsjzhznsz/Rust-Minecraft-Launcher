#include <stdio.h>
#include <time.h>
#include <jni.h>
#include <dlfcn.h>

// Verify the two exported game hooks in the running process.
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
#include "../../apps/shell-tauri/src-tauri/gen/apple/Sources/QuartzIosBridge/QuartzTarget.h"

static _Thread_local QuartzFrame *active;
#include <pthread.h>
// GLFW time is process-wide. Only window and GL operations require the render thread.
static struct timespec origin;
static pthread_once_t clockOnce=PTHREAD_ONCE_INIT;
static void startClock(void) { clock_gettime(CLOCK_MONOTONIC,&origin); }
JNIEXPORT jdouble JNICALL Java_quartz_ios_NativeWindow_time(JNIEnv *env,jclass type) {
    struct timespec now;
    pthread_once(&clockOnce,startClock);
    if(clock_gettime(CLOCK_MONOTONIC,&now)) return 0;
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
    pthread_once(&clockOnce,startClock);
    active=f;
    jint result=(*env)->CallStaticIntMethod(env,call->type,call->method,
        (jlong)(uintptr_t)f->getString);
    active=NULL;
    return (*env)->ExceptionCheck(env) ? -24 : result;
}

static QuartzFrame *lookup(jlong id) {
    return active && active->window.open && id==(jlong)(uintptr_t)active->ctx ? active : NULL;
}

JNIEXPORT jboolean JNICALL Java_quartz_ios_NativeWindow_hint(JNIEnv *env,jclass type,jint key,jint value) {
    if(!active) return JNI_FALSE;
    fprintf(stderr,"Q14G WINDOW_HINT 0x%x=0x%x\n",key,value);
    if(!key) { quartzDefaultHints(&active->window); return JNI_TRUE; }
    return quartzHint(&active->window,key,value);
}

JNIEXPORT jlong JNICALL Java_quartz_ios_NativeWindow_open(JNIEnv *env,jclass type,jint w,jint h,jlong monitor,jlong share) {
    QuartzFrame *f=active;
    int badMonitor=f && monitor && monitor!=(jlong)(uintptr_t)f->display;
    int bound=f && f->current()==f->ctx;
    if(!bound || badMonitor || share) {
        fprintf(stderr,"Q14G C_WINDOW rejected active=%d bound=%d bad_monitor=%d share=%d\n",
                f!=NULL,bound,badMonitor,share!=0);
        return 0;
    }
    int major=0,minor=0,mask=0;
    f->integer(0x821B,&major); f->integer(0x821C,&minor); f->integer(0x9126,&mask);
    int wasOpen=f->window.open;
    int accepted=quartzOpen(&f->window,w,h,major,minor,mask);
    fprintf(stderr,"Q14G C_WINDOW request=%d.%d actual=%d.%d mask=%d profile=0x%x size=%dx%d was_open=%d accepted=%d\n",
        f->window.major,f->window.minor,major,minor,mask,f->window.profile,w,h,wasOpen,accepted);
    return accepted ? (jlong)(uintptr_t)f->ctx : 0;
}

JNIEXPORT jboolean JNICALL Java_quartz_ios_NativeWindow_closing(JNIEnv *env,jclass type,jlong token,jint update) {
    QuartzFrame *f=lookup(token);
    if(!f) return JNI_TRUE;
    if(update>=0) f->window.closing=update!=0;
    return f->window.closing;
}

JNIEXPORT jint JNICALL Java_quartz_ios_NativeWindow_mouse(JNIEnv *env,jclass type,jlong token) {
    QuartzFrame *f=lookup(token);
    return f ? (f->window.buttons|f->window.touchLeft) : 0;
}

JNIEXPORT void JNICALL Java_quartz_ios_NativeWindow_destroy(JNIEnv *env,jclass type,jlong token) {
    QuartzFrame *f=lookup(token);
    if(f) f->window.open=0;
}

JNIEXPORT jboolean JNICALL Java_quartz_ios_NativeWindow_inputMode(JNIEnv *env,jclass type,jlong token,jint mode,jint value) {
    QuartzFrame *f=lookup(token);
    if(!f || !quartzMode(&f->window,mode,value)) return JNI_FALSE;
    if(f->capture) f->capture(value==0x34003);
    fprintf(stderr,"Q14G CURSOR captured=%d\n",value==0x34003);
    return JNI_TRUE;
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

static int drainWindow(QuartzFrame *f,double timeout,QuartzEventSink send,void *user) {
    const uint64_t *events=NULL;
    int w=f->w,h=f->h;
    QuartzEvent extra[QEventCapacity];
    int n=f->drain(extra,timeout);
    int count=f->poll(f,&events);
    if(count<0 || (!n && count==0 && w==f->w && h==f->h)) return count;
    if((w!=f->w || h!=f->h) && !send(user,2,f->w,f->h)) return -1;
    for(int i=0;i<count;i++)
        if(!quartzDispatch(&f->window,quartzFramebufferEvent(events[i],f->w,f->h),send,user)) return -1;
    for(int i=0;i<n;i++) {
        QuartzEvent e=extra[i];
        if(e.kind==QHover || e.kind==QTap) {
            uint64_t point=quartzFramebufferEvent(((uint64_t)e.a<<16)|(uint64_t)e.b,f->w,f->h);
            if(!quartzTrackpad(&f->window,point>>16,point&65535,e.kind==QTap,send,user)) return -1;
            continue;
        }
        if(e.kind==QMouse) {
            if(!quartzButton(&f->window,e.a,e.b,send,user)) return -1;
            continue;
        }
        if(e.kind==QKey && (e.a==26 || e.a==4 || e.a==22 || e.a==7)) {
            static unsigned traces;
            if(traces++<64) fprintf(stderr,"Q14G INPUT glfw=%d action=%d\n",quartzHID((int)e.a),(int)e.b&255);
        }
        if(e.kind==QKey) f->keys[(int)e.a]=((int)e.b&255)!=0;
        if(e.kind==QFocus && !e.a) {
            for(int b=-1;b<3;b++) if(!quartzButton(&f->window,b,0,send,user)) return -1;
            for(int h=0;h<256;h++) if(f->keys[h]) {
                f->keys[h]=0;
                if(!send(user,QKey,h,0)) return -1;
            }
        }
        if(!send(user,e.kind,e.a,e.b)) return -1;
    }
    return count+n;
}
JNIEXPORT jint JNICALL Java_quartz_ios_NativeWindow_pollEvents(JNIEnv *env,jclass type,jlong token,jclass callbacks,jdouble timeout) {
    QuartzFrame *f=lookup(token);
    if(!f || !callbacks) return -1;
    struct JavaCall call={env,callbacks,(*env)->GetStaticMethodID(env,callbacks,"dispatch","(IDD)V")};
    if(!call.method) return -1;
    return drainWindow(f,timeout,dispatch_event,&call);
}
// The world monitor runs off-thread. Publish a snapshot, never access its
// render thread's context through the monitor thread's TLS.
#include <stdatomic.h>
static atomic_int displayed;
static int presentWindow(QuartzFrame *frame) {
    if(!frame->present(frame)) return 0;
    atomic_store_explicit(&displayed,frame->frames,memory_order_relaxed);
    return 1;
}
JNIEXPORT jint JNICALL Java_quartz_ios_NativeWindow_presentedFrames(JNIEnv *env,jclass type) {
    return atomic_load_explicit(&displayed,memory_order_relaxed);
}
#include "../q12/SDLWindow.h"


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
    return lookup(token) && presentWindow(active);
}

JNIEXPORT jint JNICALL Java_quartz_ios_runtime_QuartzProbe_render(JNIEnv *env, jclass type) {
    int (*draw)(QuartzGLCheck,void *) = dlsym(RTLD_DEFAULT, "quartz_q6_render");
    struct JavaCall call = {env,type,(*env)->GetStaticMethodID(env,type,"checkGL","(J)I")};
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

#include "QuartzProfile.h"
JNIEXPORT void JNICALL Java_quartz_ios_runtime_QuartzProbe_runEntry(JNIEnv *env,jclass type,jclass main,jstring root,jstring assets,jint javaMajor,jstring version,jstring assetIndex) {
    QuartzFrame *f=active;
    QuartzProfile profile;
    const char *id=(*env)->GetStringUTFChars(env,version,NULL);
    if(!id) return;
    QuartzTarget target=quartzTarget(id,javaMajor);
    (*env)->ReleaseStringUTFChars(env,version,id);
    if(!target.java || !assetIndex || !f || !f->ctx || !quartzTakeProfile(&profile)) {
        jclass error=(*env)->FindClass(env,"java/lang/IllegalStateException");
        if(error) (*env)->ThrowNew(env,error,"Missing session or game context");
        return;
    }
    char width[16],height[16];
    snprintf(width,sizeof width,"%d",f->w);
    snprintf(height,sizeof height,"%d",f->h);
    const char *values[]={"--version",NULL,"--gameDir",NULL,"--assetsDir",NULL,
                          "--assetIndex",NULL,"--width",width,"--height",height,
                          "--username",profile.name,"--uuid",profile.uuid,
                          "--accessToken",profile.token,"--userType",profile.offline?"legacy":"msa"};
    jclass string=(*env)->FindClass(env,"java/lang/String");
    int count=(int)(sizeof values/sizeof *values);
    jobjectArray args=string?(*env)->NewObjectArray(env,count,string,NULL):NULL;
    if(args) for(int i=0;i<count;i++) {
        jstring value=values[i]?(*env)->NewStringUTF(env,values[i]):(i==1?version:i==3?root:i==5?assets:assetIndex);
        if(!value) { args=NULL; break; }
        (*env)->SetObjectArrayElement(env,args,i,value);
        if((*env)->ExceptionCheck(env)) { args=NULL; break; }
    }
    quartzWipe(&profile);
    if(!args) return;
    jmethodID method=(*env)->GetStaticMethodID(env,main,"main","([Ljava/lang/String;)V");
    if(method) (*env)->CallStaticVoidMethod(env,main,method,args);
}

#include <stdlib.h>
#include <string.h>
static _Thread_local int lastError;
static _Thread_local const char *description;
JNIEXPORT jlong JNICALL Java_quartz_ios_NativeWindow_error(JNIEnv *env,jclass type,jint code) {
    if(code) {
        lastError=code;
        description=code==0x10003?"Unsupported input mode or hint":
                    code==0x10004?"Invalid window or display parameters":
                    code==0x10009?"Clipboard format unavailable":"Window operation failed";
    }
    return (jlong)(uintptr_t)description;
}
JNIEXPORT jint JNICALL Java_quartz_ios_NativeWindow_consumeError(JNIEnv *env,jclass type) {
    int code=lastError;
    lastError=0;
    description=NULL;
    return code;
}
JNIEXPORT jlong JNICALL Java_quartz_ios_NativeWindow_monitor(JNIEnv *env,jclass type,jlong token,jlong monitor,jint w,jint h) {
    QuartzFrame *f=lookup(token);
    if(!f) return -1;
    if(monitor!=-1 && !quartzSelectMonitor(&f->window,(uintptr_t)f->display,monitor,w,h)) return -1;
    return (jlong)f->window.monitor;
}
JNIEXPORT void JNICALL Java_quartz_ios_NativeWindow_title(JNIEnv *env,jclass type,jlong token,jstring title) {
    QuartzFrame *f=lookup(token);
    if(!f || !f->title || !title) return;
    const jchar *chars=(*env)->GetStringChars(env,title,NULL);
    if(chars) {
        f->title(chars,(*env)->GetStringLength(env,title));
        (*env)->ReleaseStringChars(env,title,chars);
    }
}
JNIEXPORT jbyteArray JNICALL Java_quartz_ios_NativeWindow_clipboard(JNIEnv *env,jclass type,jlong token,jbyteArray input) {
    QuartzFrame *f=lookup(token);
    if(!f || !f->paste) return NULL;
    if(input) {
        jsize length=(*env)->GetArrayLength(env,input);
        char *data=calloc((size_t)length+1,1);
        if(!data) return NULL;
        (*env)->GetByteArrayRegion(env,input,0,length,(jbyte *)data);
        int ok=!(*env)->ExceptionCheck(env) && f->paste(data,NULL);
        free(data);
        return ok?input:NULL;
    }
    char *text=NULL;
    if(!f->paste(NULL,&text) || !text) return NULL;
    size_t length=strlen(text);
    jbyteArray result=length<=INT32_MAX?(*env)->NewByteArray(env,(jsize)length):NULL;
    if(result) (*env)->SetByteArrayRegion(env,result,0,(jsize)length,(const jbyte *)text);
    free(text);
    return result;
}

// LWJGL supplies a NUL-terminated ASCII name valid for this synchronous lookup.
JNIEXPORT jlong JNICALL Java_quartz_ios_NativeWindow_resolve(JNIEnv *env,jclass type,jlong name,jlong original) {
    if(!active || !active->resolve || !name) return original;
    return (jlong)(uintptr_t)active->resolve((const char *)(uintptr_t)name,(void *)(uintptr_t)original);
}

// 3.4.1 uses glDeleteSync rather than the older nglDeleteSync export.
static void JNICALL quartzDeleteSync(JNIEnv *env,jclass type,jlong handle) {
    (void)type;
    if(!active || !active->deleteSync || active->current()!=active->ctx) {
        (*env)->ThrowNew(env,(*env)->FindClass(env,"java/lang/IllegalStateException"),"No current GL context for sync deletion");
        return;
    }
    active->deleteSync((void *)(uintptr_t)handle);
}
JNIEXPORT void JNICALL Java_quartz_ios_runtime_QuartzProbe_bindSync(JNIEnv *env,jclass type,jclass gl32) {
    (void)type;
    JNINativeMethod method={"glDeleteSync","(J)V",(void *)quartzDeleteSync};
    if((*env)->RegisterNatives(env,gl32,&method,1)==JNI_OK)
        fprintf(stderr,"Q14G GL32C.glDeleteSync(J)V registered\n");
    else if(!(*env)->ExceptionCheck(env))
        (*env)->ThrowNew(env,(*env)->FindClass(env,"java/lang/UnsatisfiedLinkError"),"GL32C.glDeleteSync");
}
