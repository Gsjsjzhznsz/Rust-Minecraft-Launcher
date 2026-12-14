import java.io.*;
import java.util.zip.ZipFile;

public final class QuartzProbe {
    private static native int bridgeMask();
    public static void main(String[] args) throws Exception {
        try (PrintWriter log = new PrintWriter(new FileOutputStream(args[0], true), true)) {
            log.println("Q5 JAVA_MAIN version=" + System.getProperty("java.version")
                    + " vm=" + System.getProperty("java.vm.name") + " arch=" + System.getProperty("os.arch"));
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
            } catch (Throwable problem) {
                problem.printStackTrace(log);
                throw problem;
            }
        }
    }
}
