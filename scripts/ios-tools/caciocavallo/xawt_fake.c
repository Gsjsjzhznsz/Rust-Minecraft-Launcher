/*
 * Minimal iOS AWT XToolkit stub (libawt_xawt.dylib) for Java 8 + Caciocavallo.
 * Ported from PojavLauncher / Prisma-Minecraft-iOS-Launcher2 Natives/awt_xawt/xawt_fake.m.
 *
 * When -Djava.awt.headless=false is enabled for Caciocavallo (e.g. Minecraft <= 1.5.2),
 * OpenJDK 8's libawt.dylib dynamically loads <jre>/lib/libawt_xawt.dylib instead of
 * libawt_headless.dylib. This library provides the no-op JNI initIDs/UNIXToolkit stubs
 * and links against @rpath/libawt_headless.dylib so Java2D native symbols remain loaded.
 */

#include <stdint.h>

#define JNIEXPORT __attribute__((visibility("default")))
#define JNICALL
#define JNI_FALSE ((uint8_t)0)

typedef void JNIEnv;
typedef void *jobject;
typedef jobject jclass;
typedef jobject jstring;
typedef uint8_t jboolean;
typedef int32_t jint;
typedef int64_t jlong;

// java.awt.*
JNIEXPORT void JNICALL Java_java_awt_AWTEvent_initIDs(JNIEnv *env, jclass cls) {
    (void)env; (void)cls;
}

JNIEXPORT void JNICALL Java_java_awt_Button_initIDs(JNIEnv *env, jclass cls) {
    (void)env; (void)cls;
}

JNIEXPORT void JNICALL Java_java_awt_Color_initIDs(JNIEnv *env, jclass clazz) {
    (void)env; (void)clazz;
}

JNIEXPORT void JNICALL Java_java_awt_Component_initIDs(JNIEnv *env, jclass cls) {
    (void)env; (void)cls;
}

JNIEXPORT void JNICALL Java_java_awt_Container_initIDs(JNIEnv *env, jclass cls) {
    (void)env; (void)cls;
}

JNIEXPORT void JNICALL Java_java_awt_Checkbox_initIDs(JNIEnv *env, jclass cls) {
    (void)env; (void)cls;
}

JNIEXPORT void JNICALL Java_java_awt_CheckboxMenuItem_initIDs(JNIEnv *env, jclass clazz) {
    (void)env; (void)clazz;
}

JNIEXPORT void JNICALL Java_java_awt_Choice_initIDs(JNIEnv *env, jclass clazz) {
    (void)env; (void)clazz;
}

JNIEXPORT void JNICALL Java_java_awt_Cursor_initIDs(JNIEnv *env, jclass cls) {
    (void)env; (void)cls;
}

JNIEXPORT void JNICALL Java_java_awt_Cursor_finalizeImpl(JNIEnv *env, jclass clazz, jlong pData) {
    (void)env; (void)clazz; (void)pData;
}

JNIEXPORT void JNICALL Java_java_awt_Dialog_initIDs(JNIEnv *env, jclass cls) {
    (void)env; (void)cls;
}

JNIEXPORT void JNICALL Java_java_awt_Dimension_initIDs(JNIEnv *env, jclass cls) {
    (void)env; (void)cls;
}

JNIEXPORT void JNICALL Java_java_awt_Event_initIDs(JNIEnv *env, jclass cls) {
    (void)env; (void)cls;
}

JNIEXPORT void JNICALL Java_java_awt_FileDialog_initIDs(JNIEnv *env, jclass cls) {
    (void)env; (void)cls;
}

JNIEXPORT void JNICALL Java_java_awt_FontMetrics_initIDs(JNIEnv *env, jclass clazz) {
    (void)env; (void)clazz;
}

JNIEXPORT void JNICALL Java_java_awt_Frame_initIDs(JNIEnv *env, jclass cls) {
    (void)env; (void)cls;
}

JNIEXPORT void JNICALL Java_java_awt_Insets_initIDs(JNIEnv *env, jclass cls) {
    (void)env; (void)cls;
}

JNIEXPORT void JNICALL Java_java_awt_KeyboardFocusManager_initIDs(JNIEnv *env, jclass cls) {
    (void)env; (void)cls;
}

JNIEXPORT void JNICALL Java_java_awt_Label_initIDs(JNIEnv *env, jclass clazz) {
    (void)env; (void)clazz;
}

JNIEXPORT void JNICALL Java_java_awt_Menu_initIDs(JNIEnv *env, jclass cls) {
    (void)env; (void)cls;
}

JNIEXPORT void JNICALL Java_java_awt_MenuBar_initIDs(JNIEnv *env, jclass clazz) {
    (void)env; (void)clazz;
}

JNIEXPORT void JNICALL Java_java_awt_MenuComponent_initIDs(JNIEnv *env, jclass cls) {
    (void)env; (void)cls;
}

JNIEXPORT void JNICALL Java_java_awt_MenuItem_initIDs(JNIEnv *env, jclass cls) {
    (void)env; (void)cls;
}

JNIEXPORT void JNICALL Java_java_awt_Rectangle_initIDs(JNIEnv *env, jclass clazz) {
    (void)env; (void)clazz;
}

JNIEXPORT void JNICALL Java_java_awt_Scrollbar_initIDs(JNIEnv *env, jclass cls) {
    (void)env; (void)cls;
}

JNIEXPORT void JNICALL Java_java_awt_ScrollPane_initIDs(JNIEnv *env, jclass cls) {
    (void)env; (void)cls;
}

JNIEXPORT void JNICALL Java_java_awt_ScrollPaneAdjustable_initIDs(JNIEnv *env, jclass clazz) {
    (void)env; (void)clazz;
}

JNIEXPORT void JNICALL Java_java_awt_TextArea_initIDs(JNIEnv *env, jclass cls) {
    (void)env; (void)cls;
}

JNIEXPORT void JNICALL Java_java_awt_TextField_initIDs(JNIEnv *env, jclass cls) {
    (void)env; (void)cls;
}

JNIEXPORT void JNICALL Java_java_awt_Toolkit_initIDs(JNIEnv *env, jclass cls) {
    (void)env; (void)cls;
}

JNIEXPORT void JNICALL Java_java_awt_TrayIcon_initIDs(JNIEnv *env, jclass clazz) {
    (void)env; (void)clazz;
}

JNIEXPORT void JNICALL Java_java_awt_Window_initIDs(JNIEnv *env, jclass cls) {
    (void)env; (void)cls;
}

// java.awt.event.*
JNIEXPORT void JNICALL Java_java_awt_AWTEvent_nativeSetSource(
    JNIEnv *env, jobject self, jobject newSource) {
    (void)env; (void)self; (void)newSource;
}

JNIEXPORT void JNICALL Java_java_awt_event_InputEvent_initIDs(JNIEnv *env, jclass cls) {
    (void)env; (void)cls;
}

JNIEXPORT void JNICALL Java_java_awt_event_KeyEvent_initIDs(JNIEnv *env, jclass cls) {
    (void)env; (void)cls;
}

JNIEXPORT void JNICALL Java_java_awt_event_MouseEvent_initIDs(JNIEnv *env, jclass clazz) {
    (void)env; (void)clazz;
}

// sun.awt.SunToolkit
JNIEXPORT void JNICALL Java_sun_awt_SunToolkit_closeSplashScreen(JNIEnv *env, jclass cls) {
    (void)env; (void)cls;
}

// sun.awt.UNIXToolkit
JNIEXPORT jboolean JNICALL Java_sun_awt_UNIXToolkit_check_1gtk(
    JNIEnv *env, jclass klass, jint version) {
    (void)env; (void)klass; (void)version;
    return JNI_FALSE;
}

JNIEXPORT jint JNICALL Java_sun_awt_UNIXToolkit_get_1gtk_1version(JNIEnv *env, jclass klass) {
    (void)env; (void)klass;
    return (jint)1;
}

JNIEXPORT jboolean JNICALL Java_sun_awt_UNIXToolkit_gtkCheckVersionImpl(
    JNIEnv *env, jobject self, jint major, jint minor, jint micro) {
    (void)env; (void)self; (void)major; (void)minor; (void)micro;
    return JNI_FALSE;
}

JNIEXPORT jboolean JNICALL Java_sun_awt_UNIXToolkit_load_1gtk(
    JNIEnv *env, jclass klass, jint version, jboolean verbose) {
    (void)env; (void)klass; (void)version; (void)verbose;
    return JNI_FALSE;
}

JNIEXPORT jboolean JNICALL Java_sun_awt_UNIXToolkit_load_1gtk_1icon(
    JNIEnv *env, jobject self, jstring filename) {
    (void)env; (void)self; (void)filename;
    return JNI_FALSE;
}

JNIEXPORT jboolean JNICALL Java_sun_awt_UNIXToolkit_load_1stock_1icon(
    JNIEnv *env, jobject self, jint widget_type, jstring stock_id,
    jint icon_size, jint text_direction, jstring detail) {
    (void)env; (void)self; (void)widget_type; (void)stock_id;
    (void)icon_size; (void)text_direction; (void)detail;
    return JNI_FALSE;
}

JNIEXPORT void JNICALL Java_sun_awt_UNIXToolkit_nativeSync(JNIEnv *env, jobject self) {
    (void)env; (void)self;
}

JNIEXPORT jboolean JNICALL Java_sun_awt_UNIXToolkit_unload_1gtk(JNIEnv *env, jclass klass) {
    (void)env; (void)klass;
    return JNI_FALSE;
}
