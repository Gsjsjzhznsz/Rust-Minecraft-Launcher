// Host-only JNI fixture. The IPA builds probe.c directly without this entry point.
#include "../q5/probe.c"
JNIEXPORT void JNICALL Java_EntryTest_test(JNIEnv *env,jclass type,jint install){
    static const char *versions[]={"1.20.1","1.21.11","26.1","26.2","26.3","26.4","26.4.1"};
    static const char *indexes[]={"5","29","30","32","34","36","36"};
    if(!quartzTarget("26.4.1",25).sdl || quartzTarget("26.1.2",25).sdl || !quartzTarget("26.5",25).sdl || quartzTarget("26.4",21).java || quartzTarget("26../",25).java) {
        (*env)->ThrowNew(env,(*env)->FindClass(env,"java/lang/AssertionError"),"release routing"); return;
    }
    QuartzFrame f={.ctx=&f,.w=440,.h=956};
    active=&f;
    if(install) quartzInstallProfile("Test_01","1234567890abcdef1234567890abcdef",install==1?"0":"synthetic-session-for-test",install==1);
    Java_quartz_ios_runtime_QuartzProbe_runEntry(env,type,(*env)->FindClass(env,"EntryTest$Sink"),
        (*env)->NewStringUTF(env,"quartz-vanilla"),(*env)->NewStringUTF(env,"assets"),install>=3?25:install==2?21:17,
        (*env)->NewStringUTF(env,install>0?versions[install-1]:"1.20.1"),
        (*env)->NewStringUTF(env,install>0?indexes[install-1]:"5"));
    active=NULL;
}
