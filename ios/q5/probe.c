#include <jni.h>
#include <dlfcn.h>

// Match QuartzRuntimeProbe.m bit order. Lookup only, never call an unverified ABI.
JNIEXPORT jint JNICALL Java_QuartzProbe_bridgeMask(JNIEnv *env, jclass type) {
    const char *names[] = {"pojavInit","pojavCreateContext","pojavGetCurrentContext",
        "pojavMakeCurrent","pojavTerminate","pojavSetWindowHint","pojavSwapBuffers",
        "pojavSwapInterval","pojavPumpEvents","pojavRewindEvents"};
    jint mask = 0;
    for (int i = 0; i < 10; ++i)
        if (dlsym(RTLD_DEFAULT, names[i])) mask |= 1 << i;
    return mask;
}

#include <stdint.h>
struct JavaCall { JNIEnv *env; jclass type; jmethodID method; };
#include "../../apps/shell-tauri/src-tauri/gen/apple/Sources/QuartzIosBridge/QuartzFrame.h"

static _Thread_local QuartzFrame *active;
static int check_gl(void *context, QuartzFrame *f) {
    struct JavaCall *call=context;
    JNIEnv *env=call->env;
    if(active) return 0;
    active=f;
    jboolean ok=(*env)->CallStaticBooleanMethod(env,call->type,call->method,
        (jlong)(uintptr_t)f->getString,(jlong)(uintptr_t)f->color,(jlong)(uintptr_t)f->clear,
        (jlong)(uintptr_t)f->draw,(jlong)(uintptr_t)f->ctx);
    active=NULL;
    return !(*env)->ExceptionCheck(env) && ok;
}

JNIEXPORT jlongArray JNICALL Java_quartz_ios_NativeWindow_pollEvents(JNIEnv *env,jclass type,jlong token) {
    const uint64_t *events=NULL;
    if(!active || token!=(jlong)(uintptr_t)active->ctx) return NULL;
    int count=active->poll(active,&events);
    if(count<0) return NULL;
    jlongArray batch=(*env)->NewLongArray(env,count);
    if(batch && count) (*env)->SetLongArrayRegion(env,batch,0,count,(const jlong *)events);
    return batch;
}

JNIEXPORT jboolean JNICALL Java_quartz_ios_NativeWindow_swapBuffers(JNIEnv *env,jclass type,jlong token) {
    return active && token==(jlong)(uintptr_t)active->ctx && active->present(active);
}

JNIEXPORT jint JNICALL Java_QuartzProbe_render(JNIEnv *env, jclass type) {
    int (*draw)(QuartzGLCheck,void *) = dlsym(RTLD_DEFAULT, "quartz_q6_render");
    struct JavaCall call = {env,type,(*env)->GetStaticMethodID(env,type,"checkGL","(JJJJJ)Z")};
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
