import org.lwjgl.system.JNI;
import org.lwjgl.glfw.GLFWCursorPosCallbackI;
import org.lwjgl.glfw.GLFWMouseButtonCallbackI;
import org.lwjgl.system.MemoryUtil;

// Called synchronously on the Java render thread with its Core context current.
public final class GLCheck {
    public static String version(long getString) {
        if (getString == 0) throw new IllegalArgumentException("glGetString");
        long ptr = JNI.callP(0x1F02, getString);
        if (ptr == 0) throw new IllegalStateException("missing GL_VERSION");
        return MemoryUtil.memASCII(ptr);
    }

    private static int consumed;
    private static boolean pressed;
    // Test the Java GLFW callback contract without an actual GLFWwindow.
    private static final GLFWMouseButtonCallbackI button = (window, key, action, mods) -> {
        pressed = action == 1;
        System.err.println("Q6f GLFWMouseButtonCallbackI action=" + action);
    };

    private static int moves;
    private static double x=-1,y=-1,minX=Double.MAX_VALUE,maxX;
    private static final GLFWCursorPosCallbackI cursor = (window, px, py) -> {
        x=px; y=py; moves++;
        minX=Math.min(minX,px); maxX=Math.max(maxX,px);
    };

    public static void finish() {
        boolean held=pressed;
        if (held) button.invoke(0L,0,0,0);
        System.err.println("Q6f INPUT moves="+moves+" spanX="+(moves==0?0:maxX-minX)
            +" releaseOnExit="+held+" pressed="+pressed);
    }

    public static void draw(long color,long clear,long arrays,long pointer) {
        int taps=(int)(pointer>>>32);
        int px=(int)(pointer>>>16)&65535, py=(int)pointer&65535;
        if(taps>0 && (x!=px || y!=py)) cursor.invoke(0L,px,py);
        while (consumed < taps) button.invoke(0L, 0, (++consumed)&1, 0);
        float red=pressed ? (float)(0.38+0.34*Math.sin(x/100.0)) : 0.04f;
        JNI.callV(red,pressed ? 0.52f : 0.08f,0.20f,1.0f,color);
        JNI.callV(0x4000,clear);
        JNI.callV(4,0,3,arrays);
    }
}
