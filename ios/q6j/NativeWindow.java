package quartz.ios;

// Loaded with QuartzProbe by the owner of libQuartzProbe.
public final class NativeWindow {
    public static native int presentedFrames();
    private NativeWindow() {}
    public static native long resolve(long name,long original);
    public static native long resolveSDL(long symbol,long original,long handle);
    public static native long error(int code);
    public static native int consumeError();
    public static native long monitor(long token,long monitor,int width,int height);
    public static native void title(long token,String title);
    public static native byte[] clipboard(long token,byte[] input);
    public static native double time();
    public static native long display();
    public static native int refresh();
    public static native long current();
    public static native boolean bind(long token);
    public static native long size(long token);
    public static native boolean interval(int value);
    public static native int pollEvents(long token,Class<?> callbacks,double timeout);
    public static native int key(long token,int key);
    public static native int translate(int scan);
    public static native int label(int key,int scan);
    public static native boolean hint(int key,int value);
    public static native long open(int width,int height,long monitor,long share);
    public static native boolean closing(long token,int update);
    public static native boolean inputMode(long token,int mode,int value);
    public static native boolean position(long token,double x,double y);
    public static native int mouse(long token);
    public static native void destroy(long token);
    public static native boolean swapBuffers(long token);
}
