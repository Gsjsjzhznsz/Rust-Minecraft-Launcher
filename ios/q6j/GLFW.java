package org.lwjgl.glfw;

import java.nio.IntBuffer;
import quartz.ios.NativeWindow;

// Quartz single-window adapter. UIKit owns the view and the lifetime of its EGL surface.
// No secondary or shared contexts. Window coordinates use framebuffer pixels.
public final class GLFW {
    private GLFW() {}
    private static long window;
    private static Thread owner;
    private static boolean closing;
    private static GLFWCursorPosCallbackI cursor;
    private static GLFWMouseButtonCallbackI button;
    private static int consumed,mouse;
    private static double x=-1,y=-1;
    public static int received;

    public static boolean glfwInit() {
        if(owner!=null) return Thread.currentThread()==owner;
        if(NativeWindow.current()==0) return false;
        owner=Thread.currentThread();
        return true;
    }
    private static void require(long id) {
        if(owner!=Thread.currentThread() || id==0 || id!=window)
            throw new IllegalStateException("inactive GLFW window");
    }
    public static long glfwCreateWindow(int w,int h,CharSequence title,long monitor,long share) {
        if(owner!=Thread.currentThread() || window!=0 || w<=0 || h<=0 || monitor!=0 || share!=0)
            return 0;
        long id=NativeWindow.current();
        if(id==0 || NativeWindow.size(id)==0) return 0;
        closing=false;
        received=consumed=mouse=0;
        x=y=-1;
        return window=id;
    }
    public static void glfwMakeContextCurrent(long id) {
        require(id==0 ? window : id);
        if(!NativeWindow.bind(id)) throw new IllegalStateException("eglMakeCurrent failed");
    }
    public static long glfwGetCurrentContext() { return NativeWindow.current(); }
    public static void glfwSwapInterval(int value) {
        require(window);
        if(!NativeWindow.interval(value)) throw new IllegalStateException("eglSwapInterval failed");
    }
    public static void glfwGetFramebufferSize(long id,IntBuffer width,IntBuffer height) {
        require(id);
        long size=NativeWindow.size(id);
        if(size==0) throw new IllegalStateException("eglQuerySurface failed");
        if(width!=null) width.put(width.position(),(int)(size>>>32));
        if(height!=null) height.put(height.position(),(int)size);
    }
    public static void glfwGetWindowSize(long id,IntBuffer width,IntBuffer height) {
        glfwGetFramebufferSize(id,width,height);
    }
    public static boolean glfwWindowShouldClose(long id) { require(id); return closing; }
    public static void glfwSetWindowShouldClose(long id,boolean flag) { require(id); closing=flag; }
    public static int glfwGetMouseButton(long id,int key) {
        require(id);
        return key==0 ? mouse : 0;
    }
    public static GLFWMouseButtonCallback glfwSetMouseButtonCallback(long id,GLFWMouseButtonCallbackI cb) {
        require(id);
        GLFWMouseButtonCallbackI old=button;
        button=cb;
        return old==null ? null : GLFWMouseButtonCallback.create(old);
    }
    public static GLFWCursorPosCallback glfwSetCursorPosCallback(long id,GLFWCursorPosCallbackI cb) {
        require(id);
        GLFWCursorPosCallbackI old=cursor;
        cursor=cb;
        return old==null ? null : GLFWCursorPosCallback.create(old);
    }
    public static void glfwPollEvents() {
        require(window);
        long[] events=NativeWindow.pollEvents(window);
        if(events==null) throw new IllegalStateException("poll failed");
        received+=events.length;
        for(long event:events) {
            int taps=(int)(event>>>32);
            int px=(int)(event>>>16)&65535, py=(int)event&65535;
            if(taps>0 && (x!=px || y!=py)) {
                x=px; y=py;
                if(cursor!=null) cursor.invoke(window,x,y);
            }
            while(consumed<taps) {
                mouse=(++consumed)&1;
                if(button!=null) button.invoke(window,0,mouse,0);
            }
        }
    }
    public static void glfwSwapBuffers(long id) {
        require(id);
        if(!NativeWindow.swapBuffers(id)) throw new IllegalStateException("present failed");
    }
    public static void glfwDestroyWindow(long id) {
        require(id);
        if(mouse!=0 && button!=null) button.invoke(id,0,0,0);
        cursor=null; button=null; window=0;
    }
    public static void glfwTerminate() {
        if(window!=0) glfwDestroyWindow(window);
        owner=null;
    }
}
