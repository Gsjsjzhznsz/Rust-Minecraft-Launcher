import java.io.*;
import java.util.zip.ZipFile;

public final class QuartzProbe {
    private static PrintWriter output;
    private static String[] files;
    private static boolean checkGL(long address,long color,long clear,long draw,long token) {
        try {
            {
                net.kdt.pojavlaunch.PojavClassLoader loader =
                    (net.kdt.pojavlaunch.PojavClassLoader) ClassLoader.getSystemClassLoader();
                output.println("Q6b CLASSLOADER " + loader.getClass().getName());
                for (int i=4; i<=7; i++) loader.addURL(new File(files[i]).toURI().toURL());
                Class<?> check = loader.loadClass("GLCheck");
                if (check.getClassLoader()!=loader) throw new IllegalStateException("loader mismatch");
                output.println("Q6b LWJGL_BEGIN");
                String version = (String) check.getMethod("version", long.class).invoke(null, address);
                output.println("Q6b LWJGL_GL_VERSION=" + version);
                output.println("Q7A JAVA_LOOP_BEGIN thread="+Thread.currentThread().getName());
                int total=(Integer)check.getMethod("run",long.class,long.class,long.class,long.class)
                    .invoke(null,color,clear,draw,token);
                output.println("Q7A JAVA_LOOP_END swaps=150 events="+total);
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
    // Read only the class header. Do not load game classes into the probe JVM.
    private static void inspectClient(File dir,PrintWriter log) {
        File client=new File(dir,"versions/1.20.1/1.20.1.jar");
        if (!client.isFile()) { log.println("Q7A CLIENT missing"); return; }
        try (ZipFile zip=new ZipFile(client)) {
            var entry=zip.getEntry("net/minecraft/client/main/Main.class");
            if(entry==null) { log.println("Q7A CLIENT main_missing"); return; }
            try(DataInputStream in=new DataInputStream(zip.getInputStream(entry))) {
                if(in.readInt()!=0xcafebabe) throw new IOException("class header");
                in.readUnsignedShort();
                int major=in.readUnsignedShort();
                log.println("Q7A CLIENT main=true major="+major+" java17="+(major>=45 && major<=61));
            }
        } catch(IOException failure) {
            log.println("Q7A CLIENT unreadable="+failure.getClass().getSimpleName());
        }
    }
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
                if(args.length>8) inspectClient(new File(args[8]),log);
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
