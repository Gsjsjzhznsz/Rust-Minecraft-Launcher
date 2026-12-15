import java.io.*;
import java.util.zip.ZipFile;

public final class QuartzProbe {
    private static PrintWriter output;
    private static String[] files;
    private static java.lang.reflect.Method drawFrame;
    private static native long[] pollEvents(long token);
    private static native boolean swapBuffers(long token);
    private static boolean checkGL(long address,long color,long clear,long draw,long token) {
        try {
            if (drawFrame == null) {
                net.kdt.pojavlaunch.PojavClassLoader loader =
                    (net.kdt.pojavlaunch.PojavClassLoader) ClassLoader.getSystemClassLoader();
                output.println("Q6b CLASSLOADER " + loader.getClass().getName());
                for (int i=4; i<=7; i++) loader.addURL(new File(files[i]).toURI().toURL());
                Class<?> check = loader.loadClass("GLCheck");
                if (check.getClassLoader()!=loader) throw new IllegalStateException("loader mismatch");
                output.println("Q6b LWJGL_BEGIN");
                String version = (String) check.getMethod("version", long.class).invoke(null, address);
                output.println("Q6b LWJGL_GL_VERSION=" + version);
                drawFrame = check.getMethod("draw",long.class,long.class,long.class,long[].class,long.class);
            }
            int total=0;
            output.println("Q6I JAVA_LOOP_BEGIN thread="+Thread.currentThread().getName());
            try {
                for(int frame=0;frame<150;frame++) {
                    long[] events=pollEvents(token);
                    if(events==null) throw new IllegalStateException("poll failed frame="+frame);
                    total+=events.length;
                    drawFrame.invoke(null,color,clear,draw,events,token);
                    if(!swapBuffers(token)) throw new IllegalStateException("present failed frame="+frame);
                }
                output.println("Q6I JAVA_LOOP_END swaps=150 events="+total);
            } finally {
                drawFrame.getDeclaringClass().getMethod("finish",long.class).invoke(null,token);
            }
            return true;
        } catch (Throwable failure) {
            output.println("Q6b LWJGL_FAIL");
            failure.printStackTrace(output);
            return false;
        }
    }
    private static native int bridgeMask();
    private static native int render();
    public static void main(String[] args) throws Exception {
        try (PrintWriter log = new PrintWriter(new FileOutputStream(args[0], true), true)) {
            log.println("Q5 JAVA_MAIN version=" + System.getProperty("java.version")
                    + " vm=" + System.getProperty("java.vm.name") + " arch=" + System.getProperty("os.arch"));
            Runtime.getRuntime().addShutdownHook(new Thread(() -> {
                try (PrintWriter end = new PrintWriter(new FileOutputStream(args[0], true), true)) {
                    end.println("Q6 JAVA_SHUTDOWN");
                } catch (IOException ignored) {}
            }));
            try {
                if (Runtime.version().feature() != 17) throw new IllegalStateException("expected Java 17");
                try (ZipFile jar = new ZipFile(args[1])) {
                    if (jar.getEntry("QuartzProbe.class") == null) throw new IOException("classpath");
                }
                Thread worker = new Thread(() -> log.println("Q5 JAVA_THREAD_OK"));
                worker.start();
                worker.join();
                log.println("Q5 JAVA_ZIP_OK JNI_LOAD_BEGIN");
                System.load(args[2]);
                int mask = bridgeMask();
                log.println("Q5 JNI_OK mask=0x" + Integer.toHexString(mask));
                log.println("Q5 JAVA_DONE");
                if (args.length > 3 && args[3].equals("ios")) {
                    output = log;
                    files = args;
                    log.println("Q6 JNI_RENDER_BEGIN");
                    java.util.concurrent.FutureTask<Integer> task = new java.util.concurrent.FutureTask<>(QuartzProbe::render);
                    new Thread(task, "Quartz-Render").start();
                    int result = task.get();
                    log.println("Q6 JNI_RENDER_RETURN=" + result);
                    if (result == 150) log.println("Q6 GRAPHICS_OK");
                    Thread.sleep(2500);
                }
                log.println("Q6 MAIN_RETURN");
            } catch (Throwable problem) {
                problem.printStackTrace(log);
                throw problem;
            }
        }
    }
}
