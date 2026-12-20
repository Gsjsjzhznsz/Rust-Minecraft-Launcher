// Host-only JNI fixture. The IPA builds probe.c directly without this entry point.
#include "../q5/probe.c"
JNIEXPORT void JNICALL Java_EntryTest_test(JNIEnv *env,jclass type,jint install){
    static const char *versions[]={"1.20.1","1.21.11","26.1","26.2","26.3"};
    QuartzFrame f={.ctx=&f,.w=440,.h=956};
    active=&f;
    if(install) quartzInstallProfile("Test_01","1234567890abcdef1234567890abcdef",install==1?"0":"synthetic-session-for-test",install==1);
    Java_quartz_ios_runtime_QuartzProbe_runEntry(env,type,(*env)->FindClass(env,"EntryTest$Sink"),
        (*env)->NewStringUTF(env,"quartz-vanilla"),(*env)->NewStringUTF(env,"assets"),install>=3?25:install==2?21:17,
        (*env)->NewStringUTF(env,install>0?versions[install-1]:"1.20.1"));
    active=NULL;
}
