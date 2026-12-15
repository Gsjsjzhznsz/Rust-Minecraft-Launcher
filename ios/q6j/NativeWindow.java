package quartz.ios;

// Loaded with QuartzProbe by the owner of libQuartzProbe.
public final class NativeWindow {
    private NativeWindow() {}
    public static native long current();
    public static native boolean bind(long token);
    public static native long size(long token);
    public static native boolean interval(int value);
    public static native long[] pollEvents(long token);
    public static native boolean swapBuffers(long token);
}
