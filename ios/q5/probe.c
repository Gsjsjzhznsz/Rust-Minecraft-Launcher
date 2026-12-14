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
static void check_gl(void *context, void *get_string) {
    struct JavaCall *call = context;
    (*call->env)->CallStaticVoidMethod(call->env, call->type, call->method, (jlong)(uintptr_t)get_string);
}

JNIEXPORT jint JNICALL Java_QuartzProbe_render(JNIEnv *env, jclass type) {
    int (*draw)(void (*)(void *,void *),void *) = dlsym(RTLD_DEFAULT, "quartz_q6_render");
    struct JavaCall call = {env,type,(*env)->GetStaticMethodID(env,type,"checkGL","(J)V")};
    if (!call.method) return -16;
    return draw ? draw(check_gl,&call) : -10;
}
