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
typedef int (*Frame)(void *,void *,void *,void *,void *,uint64_t);
static int check_gl(void *context, void *get_string, void *color, void *clear, void *draw, uint64_t pointer) {
    struct JavaCall *call = context;
    JNIEnv *env = call->env;
    jboolean ok = (*env)->CallStaticBooleanMethod(env,call->type,call->method,
        (jlong)(uintptr_t)get_string,(jlong)(uintptr_t)color,(jlong)(uintptr_t)clear,
        (jlong)(uintptr_t)draw,(jlong)pointer);
    return !(*env)->ExceptionCheck(env) && ok;
}

JNIEXPORT jint JNICALL Java_QuartzProbe_render(JNIEnv *env, jclass type) {
    int (*draw)(Frame,void *) = dlsym(RTLD_DEFAULT, "quartz_q6_render");
    struct JavaCall call = {env,type,(*env)->GetStaticMethodID(env,type,"checkGL","(JJJJJ)Z")};
    if (!call.method) return -16;
    return draw ? draw(check_gl,&call) : -10;
}
