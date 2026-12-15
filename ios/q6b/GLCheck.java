import org.lwjgl.system.JNI;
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
        System.err.println("Q6e GLFWMouseButtonCallbackI action=" + action);
    };

    public static void draw(long color,long clear,long arrays,int taps) {
        while (consumed < taps) button.invoke(0L, 0, (++consumed)&1, 0);
        JNI.callV(0.04f,pressed ? 0.52f : 0.08f,0.20f,1.0f,color);
        JNI.callV(0x4000,clear);
        JNI.callV(4,0,3,arrays);
    }
}
