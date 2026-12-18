// Host-only JNI fixture. The IPA builds probe.c directly without this entry point.
#include "../q5/probe.c"
JNIEXPORT void JNICALL Java_EntryTest_test(JNIEnv *env,jclass type,jint install){
    QuartzFrame f={.ctx=&f,.w=440,.h=956};
    active=&f;
    if(install) quartzInstallProfile("Test_01","1234567890abcdef1234567890abcdef",install==1?"0":"synthetic-session-for-test",install==1);
    Java_quartz_ios_runtime_QuartzProbe_runEntry(env,type,(*env)->FindClass(env,"EntryTest$Sink"),
        (*env)->NewStringUTF(env,"quartz-vanilla"),(*env)->NewStringUTF(env,"assets"),install==3?25:install==2?21:17);
    active=NULL;
}
