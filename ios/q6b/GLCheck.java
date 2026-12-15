package quartz.ios.graphics;

import static org.lwjgl.glfw.GLFW.*;
import java.nio.IntBuffer;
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
            System.err.println("Q7G GL_CAPS GL32="+caps.OpenGL32+" GL33="+caps.OpenGL33+" version="+actual);
            if(!expected.equals(actual)) throw new IllegalStateException("GL version mismatch");
            standard=true;
        } catch (LinkageError | RuntimeException problem) {
            System.err.println("Q7G GL_INIT_FALLBACK");
            problem.printStackTrace();
        }
        return expected;
    }

    private static boolean pressed;
    private static final GLFWMouseButtonCallbackI button = (window, key, action, mods) -> {
        pressed = action == 1;
        System.err.println("Q7G GLFWMouseButtonCallbackI action=" + action);
    };

    private static int moves;
    private static double x=-1,y=-1,minX=Double.MAX_VALUE,maxX;
    private static final GLFWCursorPosCallbackI cursor = (window, px, py) -> {
        x=px; y=py; moves++;
        minX=Math.min(minX,px); maxX=Math.max(maxX,px);
    };

    public static int run(long color,long clear,long arrays,long token) {
        if(!glfwInit()) throw new IllegalStateException("glfwInit");
        if(!standard) throw new IllegalStateException("GL11 required for profile validation");
        glfwDefaultWindowHints();
        glfwWindowHint(GLFW_CONTEXT_VERSION_MAJOR,3);
        glfwWindowHint(GLFW_CONTEXT_VERSION_MINOR,2);
        glfwWindowHint(GLFW_OPENGL_PROFILE,GLFW_OPENGL_CORE_PROFILE);
        long win=glfwCreateWindow(854,480,"Quartz",0,0);
        int frame=0;
        try {
            if(win==0 || win!=token) throw new IllegalStateException("window");
            glfwMakeContextCurrent(0);
            if(glfwGetCurrentContext()!=0) throw new IllegalStateException("detach");
            glfwMakeContextCurrent(win);
            if(glfwGetCurrentContext()!=win) throw new IllegalStateException("rebind");
            glfwSwapInterval(1);
            IntBuffer w=IntBuffer.allocate(1), h=IntBuffer.allocate(1);
            glfwGetWindowSize(win,w,h);
            int width=w.get(0), height=h.get(0);
            long monitor=glfwGetPrimaryMonitor();
            var video=glfwGetVideoMode(monitor);
            int[] ax={0}, ay={0};
            glfwGetFramebufferSize(win,ax,ay);
            if(glfwGetMonitors().get(0)!=monitor || glfwGetVideoModes(monitor).remaining()!=1 ||
               video.width()!=ax[0] || video.height()!=ay[0]) throw new IllegalStateException("monitor");
            double start=glfwGetTime();
            System.err.println("Q7G DISPLAY "+video.width()+"x"+video.height()+" maxHz="+video.refreshRate());
            glfwSetWindowSizeCallback(win,(id,x,y)->System.err.println("Q7G RESIZE "+x+"x"+y));
            glfwSetFramebufferSizeCallback(win,(id,x,y)->System.err.println("Q7G BUFFER "+x+"x"+y));
            glfwGetFramebufferSize(win,w,h);
            if(width!=w.get(0) || height!=h.get(0)) throw new IllegalStateException("size");
            System.err.println("Q7G WINDOW_BOUND framebuffer="+width+"x"+height+" rebind=OK");
            glfwSetMouseButtonCallback(win,button);
            glfwSetCursorPosCallback(win,cursor);
            glfwSetCursorEnterCallback(win,(id,inside)->System.err.println("Q7G CURSOR_ENTER "+inside));
            glfwSetInputMode(win,0x33001,0x34003);
            glfwSetCursorPos(win,10.5,20.25);
            if(x!=10.5 || y!=20.25) throw new IllegalStateException("cursor precision");
            glfwSetInputMode(win,0x33001,0x34001);
            moves=0; x=y=-1; minX=Double.MAX_VALUE; maxX=0;
            System.err.println("Q7G CURSOR_MODE_OK");
            if(!"a".equals(glfwGetKeyName(-1,4)) || glfwGetKey(win,65)!=0)
                throw new IllegalStateException("keyboard mapping");
            glfwSetKeyCallback(win,(id,key,scan,action,mods)-> {
                if(key>=0 && glfwGetKey(id,key)!=(action==0?0:1)) throw new IllegalStateException("key state");
                System.err.println("Q7G KEY action="+action);
            });
            glfwSetCharModsCallback(win,(id,scalar,mods)->System.err.println("Q7G TEXT event"));
            glfwSetScrollCallback(win,(id,dx,dy)->System.err.println("Q7G SCROLL "+dx+" "+dy));
            glfwSetWindowFocusCallback(win,(id,focused)->System.err.println("Q7G FOCUS "+focused));
            System.err.println("Q7G INPUT_READY");
            while(!glfwWindowShouldClose(win)) {
                if(frame==0) glfwWaitEventsTimeout(0.01);
                glfwPollEvents();
                if(pressed!=(glfwGetMouseButton(win,0)==1)) throw new IllegalStateException("mouse");
                draw(color,clear,arrays);
                glfwSwapBuffers(win);
                if(++frame==150) glfwSetWindowShouldClose(win,true);
            }
            if(glfwGetTime()<=start) throw new IllegalStateException("clock");
            if(frame!=150) throw new IllegalStateException("closed early");
            return org.lwjgl.glfw.GLFW.received;
        } finally {
            boolean held=pressed;
            glfwTerminate();
            System.err.println("Q7G WINDOW_END frames="+frame+" DRAW_PATH="+(standard?"GL11":"JNI"));
            System.err.println("Q7G INPUT moves="+moves+" spanX="+(moves==0?0:maxX-minX)
                +" releaseOnExit="+held+" pressed="+pressed);
        }
    }

    private static void draw(long color,long clear,long arrays) {
        float red=pressed ? (float)(0.38+0.34*Math.sin(x/100.0)) : 0.04f;
        if (standard) {
            try {
                GL11.glClearColor(red,pressed ? 0.52f : 0.08f,0.20f,1.0f);
                GL11.glClear(GL11.GL_COLOR_BUFFER_BIT);
                GL11.glDrawArrays(GL11.GL_TRIANGLES,0,3);
                return;
            } catch (LinkageError | RuntimeException problem) {
                standard=false;
                System.err.println("Q7G GL_DRAW_FALLBACK");
                problem.printStackTrace();
            }
        }
        JNI.callV(red,pressed ? 0.52f : 0.08f,0.20f,1.0f,color);
        JNI.callV(0x4000,clear);
        JNI.callV(4,0,3,arrays);
    }
}
