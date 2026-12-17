package quartz.ios.graphics;

import org.lwjgl.opengl.GL;
import org.lwjgl.opengl.GL11;
import org.lwjgl.opengl.GLCapabilities;
import org.lwjgl.system.Library;
import org.lwjgl.system.JNI;
import org.lwjgl.system.MemoryUtil;

// Called synchronously on the Java render thread with its Core context current.
public final class GLCheck {

    public static String version(long getString) {
        if (getString == 0) throw new IllegalArgumentException("glGetString");
        long ptr = JNI.callP(0x1F02, getString);
        if (ptr == 0) throw new IllegalStateException("missing GL_VERSION");
        String expected = MemoryUtil.memASCII(ptr);
        try {
            var library=Library.loadNative(GLCheck.class,"org.lwjgl.opengl",System.getProperty("quartz.gl.path"));
            GL.create((org.lwjgl.system.FunctionProvider) name ->
                quartz.ios.NativeWindow.resolve(MemoryUtil.memAddress(name),library.getFunctionAddress(name)));
            GLCapabilities caps=GL.createCapabilities();
            String actual=GL11.glGetString(GL11.GL_VERSION);
            System.err.println("Q10A GL_CAPS GL32="+caps.OpenGL32+" GL33="+caps.OpenGL33+" version="+actual);
            if(!expected.equals(actual)) throw new IllegalStateException("GL version mismatch");

        } catch (LinkageError | RuntimeException problem) {
            System.err.println("Q10A GL_INIT_FAILED");
            throw problem;
        }
        return expected;
    }

}
