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
