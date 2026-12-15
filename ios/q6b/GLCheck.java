import org.lwjgl.opengl.GL;
import org.lwjgl.opengl.GL11;
import org.lwjgl.opengl.GLCapabilities;
import org.lwjgl.system.Library;
import org.lwjgl.system.JNI;
import org.lwjgl.glfw.GLFWCursorPosCallbackI;
import org.lwjgl.glfw.GLFWMouseButtonCallbackI;
import org.lwjgl.system.MemoryUtil;

// Called synchronously on the Java render thread with its Core context current.
public final class GLCheck {
    private static boolean standard;
    public static String version(long getString) {
        if (getString == 0) throw new IllegalArgumentException("glGetString");
        long ptr = JNI.callP(0x1F02, getString);
        if (ptr == 0) throw new IllegalStateException("missing GL_VERSION");
        String expected = MemoryUtil.memASCII(ptr);
        try {
            GL.create(Library.loadNative(GLCheck.class,"org.lwjgl.opengl",System.getProperty("quartz.gl.path")));
            GLCapabilities caps=GL.createCapabilities();
            String actual=GL11.glGetString(GL11.GL_VERSION);
            System.err.println("Q6I GL_CAPS GL32="+caps.OpenGL32+" GL33="+caps.OpenGL33+" version="+actual);
            if(!expected.equals(actual)) throw new IllegalStateException("GL version mismatch");
            standard=true;
        } catch (LinkageError | RuntimeException problem) {
            System.err.println("Q6I GL_INIT_FALLBACK");
            problem.printStackTrace();
        }
        return expected;
    }

    private static int consumed;
    private static boolean pressed;
    // Test the Java GLFW callback contract without an actual GLFWwindow.
    private static final GLFWMouseButtonCallbackI button = (window, key, action, mods) -> {
        pressed = action == 1;
        System.err.println("Q6I GLFWMouseButtonCallbackI action=" + action);
    };

    private static int moves;
    private static double x=-1,y=-1,minX=Double.MAX_VALUE,maxX;
    private static final GLFWCursorPosCallbackI cursor = (window, px, py) -> {
        x=px; y=py; moves++;
        minX=Math.min(minX,px); maxX=Math.max(maxX,px);
    };

    public static void finish(long token) {
        System.err.println("Q6I DRAW_PATH="+(standard?"GL11":"JNI"));
        boolean held=pressed;
        if (held) button.invoke(token,0,0,0);
        System.err.println("Q6I INPUT moves="+moves+" spanX="+(moves==0?0:maxX-minX)
            +" releaseOnExit="+held+" pressed="+pressed);
    }

    private static void dispatch(long token,long pointer) {
        int taps=(int)(pointer>>>32);
        int px=(int)(pointer>>>16)&65535, py=(int)pointer&65535;
        if(taps>0 && (x!=px || y!=py)) cursor.invoke(token,px,py);
        while (consumed < taps) button.invoke(token, 0, (++consumed)&1, 0);
    }

    public static void draw(long color,long clear,long arrays,long[] events,long token) {
        if (events!=null) for(long event:events) dispatch(token,event);
        float red=pressed ? (float)(0.38+0.34*Math.sin(x/100.0)) : 0.04f;
        if (standard) {
            try {
                GL11.glClearColor(red,pressed ? 0.52f : 0.08f,0.20f,1.0f);
                GL11.glClear(GL11.GL_COLOR_BUFFER_BIT);
                GL11.glDrawArrays(GL11.GL_TRIANGLES,0,3);
                return;
            } catch (LinkageError | RuntimeException problem) {
                standard=false;
                System.err.println("Q6I GL_DRAW_FALLBACK");
                problem.printStackTrace();
            }
        }
        JNI.callV(red,pressed ? 0.52f : 0.08f,0.20f,1.0f,color);
        JNI.callV(0x4000,clear);
        JNI.callV(4,0,3,arrays);
    }
}
