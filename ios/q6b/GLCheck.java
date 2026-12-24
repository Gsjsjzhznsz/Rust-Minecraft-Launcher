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
            // RenderPearl reads SharedLibrary.getPath before comparing SDL and GL pointers.
            GL.create(new org.lwjgl.system.SharedLibrary.Delegate(library) {
                @Override public long getFunctionAddress(java.nio.ByteBuffer name) {
                    return quartz.ios.NativeWindow.resolve(MemoryUtil.memAddress(name),library.getFunctionAddress(name));
                }
            });
            GLCapabilities caps=GL.createCapabilities();
            String actual=GL11.glGetString(GL11.GL_VERSION);
            System.err.println("Q14C GL_CAPS GL32="+caps.OpenGL32+" GL33="+caps.OpenGL33+" timer_query="+caps.GL_ARB_timer_query+" indirect="+caps.GL_ARB_draw_indirect+" multi_indirect="+caps.GL_ARB_multi_draw_indirect+" arb_storage="+caps.GL_ARB_buffer_storage+" dsa="+caps.GL_ARB_direct_state_access+" version="+actual);
            String docs=System.getProperty("quartz.documents");
            if(docs!=null) try(var out=new java.io.PrintWriter(new java.io.BufferedWriter(
                    new java.io.FileWriter(new java.io.File(docs,"quartz-dependencies.log"),true)))) {
                out.println("GL version="+actual+" renderer="+GL11.glGetString(GL11.GL_RENDERER));
                out.println("GL capability flags and function addresses (availability only, not required calls)");
                int ready=0,missing=0;
                for(var f:GLCapabilities.class.getFields()) {
                    if(java.lang.reflect.Modifier.isStatic(f.getModifiers())) continue;
                    if(f.getType()==boolean.class) out.println("CAP "+f.getName()+"="+f.getBoolean(caps));
                    if(f.getType()==long.class && f.getName().startsWith("gl")) {
                        boolean found=f.getLong(caps)!=0;
                        if(found) ready++; else missing++;
                        out.println((found?"GL_AVAILABLE ":"GL_UNAVAILABLE ")+f.getName());
                    }
                }
                out.println("GL_SUMMARY available="+ready+" unavailable="+missing);
            } catch(Exception|LinkageError ignored) { System.err.println("Q14C GL inventory incomplete"); }
            if(!expected.equals(actual)) throw new IllegalStateException("GL version mismatch");

        } catch (LinkageError | RuntimeException problem) {
            System.err.println("Q14C GL_INIT_FAILED");
            throw problem;
        }
        return expected;
    }

}
