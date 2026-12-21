package quartz.ios;

import java.io.ByteArrayInputStream;
import java.io.ByteArrayOutputStream;
import java.io.DataInputStream;
import java.io.DataOutputStream;
import java.io.IOException;
import java.io.File;
import java.io.FileInputStream;
import java.io.PrintStream;
import java.lang.instrument.ClassFileTransformer;
import java.lang.instrument.Instrumentation;
import java.nio.charset.StandardCharsets;
import java.security.Permission;
import java.security.ProtectionDomain;
import java.util.Map;
import java.util.logging.Handler;
import java.util.logging.Level;
import java.util.logging.LogRecord;
import java.util.logging.Logger;

/**
 * Lightweight zero-dependency iOS compatibility Java agent.
 *
 * On iOS, OpenJDK reports os.name="Mac OS X", causing Minecraft 26.3+'s
 * com.mojang.blaze3d.platform.MacosUtil to invoke macOS AppKit APIs via
 * ca.weblite.objc (which attempts to unpack macOS libjcocoa.dylib and query
 * NSApplication.sharedApplication, crashing on iOS/UIKit).
 *
 * This transformer rewrites every static void/primitive method (other than
 * &lt;clinit&gt;) in com/mojang/blaze3d/platform/MacosUtil into a safe no-op
 * return without touching class/package ownership (fully compatible with
 * Vanilla, Fabric, Forge, and NeoForge).
 */
public final class QuartzIosCompatAgent implements ClassFileTransformer {
    private static final String TARGET = "com/mojang/blaze3d/platform/MacosUtil";
    private static final int ACC_STATIC = 0x0008;

    private static volatile PrintStream ORIG_ERR;
    private static volatile long START_MS;

    public static void premain(String agentArgs, Instrumentation inst) {
        ORIG_ERR = System.err;
        START_MS = System.currentTimeMillis();
        installExitDiagnostics();
        inst.addTransformer(new QuartzIosCompatAgent());
    }

    private static void logDiag(String msg) {
        PrintStream out = ORIG_ERR;
        if (out != null) {
            try {
                out.println(msg);
                out.flush();
            } catch (Throwable ignored) {
            }
        }
    }

    private static void logDiagThrowable(String header, Throwable t) {
        PrintStream out = ORIG_ERR;
        if (out != null) {
            try {
                out.println(header);
                t.printStackTrace(out);
                out.flush();
            } catch (Throwable ignored) {
            }
        }
    }

    private static void dumpRecentCrashReports() {
        String userHome = System.getProperty("user.home", "");
        String userDir = System.getProperty("user.dir", "");
        String[] dirs = new String[] {
            userDir + "/crash-reports",
            userHome + "/crash-reports",
            userHome + "/Library/Application Support/minecraft/crash-reports"
        };
        for (int i = 0; i < dirs.length; i++) {
            File d = new File(dirs[i]);
            if (!d.isDirectory()) continue;
            File[] files = d.listFiles();
            if (files == null) continue;
            File newest = null;
            for (int j = 0; j < files.length; j++) {
                File f = files[j];
                if (f.isFile() && f.lastModified() >= START_MS - 3000L) {
                    if (newest == null || f.lastModified() > newest.lastModified()) {
                        newest = f;
                    }
                }
            }
            if (newest != null) {
                logDiag("[quartz-ios-agent] === crash report: " + newest.getAbsolutePath() + " ===");
                try (FileInputStream fis = new FileInputStream(newest)) {
                    byte[] buf = new byte[4096];
                    int n = fis.read(buf);
                    if (n > 0) {
                        logDiag(new String(buf, 0, n, StandardCharsets.UTF_8));
                    }
                } catch (Throwable ignored) {
                }
            }
        }
    }

    private static void installExitDiagnostics() {
        final Thread.UncaughtExceptionHandler prev = Thread.getDefaultUncaughtExceptionHandler();
        Thread.setDefaultUncaughtExceptionHandler(new Thread.UncaughtExceptionHandler() {
            @Override
            public void uncaughtException(Thread t, Throwable e) {
                logDiagThrowable("[quartz-ios-agent] UNCAUGHT on thread '" + t.getName() + "':", e);
                if (prev != null) {
                    prev.uncaughtException(t, e);
                }
            }
        });

        Runtime.getRuntime().addShutdownHook(new Thread(new Runnable() {
            @Override
            public void run() {
                long elapsed = System.currentTimeMillis() - START_MS;
                if (elapsed < 20000L) {
                    logDiag("[quartz-ios-agent] JVM shutdown hook triggered after " + elapsed + "ms");
                    try {
                        for (Map.Entry<Thread, StackTraceElement[]> entry : Thread.getAllStackTraces().entrySet()) {
                            Thread th = entry.getKey();
                            if (th == Thread.currentThread()) continue;
                            logDiag("[quartz-ios-agent] thread '" + th.getName() + "' daemon=" + th.isDaemon() + " state=" + th.getState());
                            for (StackTraceElement ste : entry.getValue()) {
                                logDiag("    at " + ste);
                            }
                        }
                        dumpRecentCrashReports();
                    } catch (Throwable ignored) {
                    }
                }
            }
        }, "quartz-exit-diag"));

        // Java 8 only (e.g. MC 1.5.2 Forge): log exact System.exit(status) caller stack
        // before FML's buffered LoggingOutputStream swallows stderr.
        String javaSpec = System.getProperty("java.specification.version", "");
        if ("1.8".equals(javaSpec) && System.getSecurityManager() == null) {
            try {
                System.setSecurityManager(new SecurityManager() {
                    @Override
                    public void checkExit(int status) {
                        logDiagThrowable(
                                "[quartz-ios-agent] System.exit(" + status + ") called on thread '"
                                        + Thread.currentThread().getName() + "'",
                                new Exception("exit caller trace"));
                    }

                    @Override
                    public void checkPermission(Permission perm) {
                        // Allow all permissions; diagnostic logging only.
                    }

                    @Override
                    public void checkPermission(Permission perm, Object context) {
                        // Allow all permissions; diagnostic logging only.
                    }
                });
            } catch (Throwable t) {
                logDiag("[quartz-ios-agent] exit tracer skipped: " + t);
            }
            // Tee JUL STDERR/ForgeModLoader severe records & throwables directly to ORIG_ERR
            // before FML 1.5.2's daemon ConsoleLogThread gets killed on early JVM exit.
            try {
                Handler diagHandler = new Handler() {
                    @Override
                    public void publish(LogRecord record) {
                        if (record == null) return;
                        String msg = record.getMessage();
                        Throwable thrown = record.getThrown();
                        String ln = record.getLoggerName();
                        boolean interesting = thrown != null
                                || (record.getLevel() != null && record.getLevel().intValue() >= Level.WARNING.intValue())
                                || "STDERR".equals(ln)
                                || (msg != null && (msg.contains("Exception") || msg.contains("Error") || msg.contains("	at ")));
                        if (!interesting) return;
                        if (msg != null) {
                            logDiag("[quartz-jul:" + (ln != null ? ln : "") + "] " + msg);
                        }
                        if (thrown != null) {
                            logDiagThrowable("[quartz-jul-ex:" + (ln != null ? ln : "") + "]", thrown);
                        }
                    }
                    @Override public void flush() {}
                    @Override public void close() {}
                };
                Logger.getLogger("").addHandler(diagHandler);
                Logger.getLogger("STDERR").addHandler(diagHandler);
                Logger.getLogger("ForgeModLoader").addHandler(diagHandler);
            } catch (Throwable ignored) {
            }
        }
    }

    @Override
    public byte[] transform(
            ClassLoader loader,
            String className,
            Class<?> classBeingRedefined,
            ProtectionDomain protectionDomain,
            byte[] classfileBuffer) {
        if (!TARGET.equals(className) || classfileBuffer == null) {
            return null;
        }
        try {
            byte[] patched = stubStaticMethods(classfileBuffer);
            logDiag("[quartz-ios-agent] neutralized " + className + " for iOS");
            return patched;
        } catch (Throwable t) {
            logDiag("[quartz-ios-agent] failed to transform " + className + ": " + t);
            return null;
        }
    }

    static byte[] stubStaticMethods(byte[] raw) throws IOException {
        DataInputStream in = new DataInputStream(new ByteArrayInputStream(raw));
        ByteArrayOutputStream baos = new ByteArrayOutputStream(raw.length);
        DataOutputStream out = new DataOutputStream(baos);

        int magic = in.readInt();
        int minor = in.readUnsignedShort();
        int major = in.readUnsignedShort();
        out.writeInt(magic);
        out.writeShort(minor);
        out.writeShort(major);

        int cpCount = in.readUnsignedShort();
        out.writeShort(cpCount);
        String[] utf8 = new String[cpCount];
        for (int i = 1; i < cpCount; i++) {
            int tag = in.readUnsignedByte();
            out.writeByte(tag);
            switch (tag) {
                case 1: { // CONSTANT_Utf8
                    int len = in.readUnsignedShort();
                    byte[] bytes = readExact(in, len);
                    utf8[i] = new String(bytes, StandardCharsets.UTF_8);
                    out.writeShort(len);
                    out.write(bytes);
                    break;
                }
                case 3: // Integer
                case 4: // Float
                case 9: // Fieldref
                case 10: // Methodref
                case 11: // InterfaceMethodref
                case 12: // NameAndType
                case 17: // Dynamic
                case 18: // InvokeDynamic
                    out.write(readExact(in, 4));
                    break;
                case 5: // Long
                case 6: // Double
                    out.write(readExact(in, 8));
                    i++; // occupies two constant pool slots
                    break;
                case 7: // Class
                case 8: // String
                case 16: // MethodType
                case 19: // Module
                case 20: // Package
                    out.write(readExact(in, 2));
                    break;
                case 15: // MethodHandle
                    out.write(readExact(in, 3));
                    break;
                default:
                    throw new IOException("Unsupported constant pool tag: " + tag);
            }
        }

        // access_flags, this_class, super_class
        out.write(readExact(in, 6));

        // interfaces
        int ifCount = in.readUnsignedShort();
        out.writeShort(ifCount);
        out.write(readExact(in, ifCount * 2));

        // fields
        int fieldCount = in.readUnsignedShort();
        out.writeShort(fieldCount);
        for (int i = 0; i < fieldCount; i++) {
            out.write(readExact(in, 6)); // access, name, desc
            copyAttributes(in, out);
        }

        // methods
        int methodCount = in.readUnsignedShort();
        out.writeShort(methodCount);
        for (int i = 0; i < methodCount; i++) {
            int access = in.readUnsignedShort();
            int nameIdx = in.readUnsignedShort();
            int descIdx = in.readUnsignedShort();
            out.writeShort(access);
            out.writeShort(nameIdx);
            out.writeShort(descIdx);

            String name = (nameIdx > 0 && nameIdx < cpCount) ? utf8[nameIdx] : null;
            String desc = (descIdx > 0 && descIdx < cpCount) ? utf8[descIdx] : null;
            byte[] stub = ((access & ACC_STATIC) != 0
                    && name != null
                    && !"<clinit>".equals(name)
                    && !"<init>".equals(name)
                    && desc != null)
                    ? stubCodeForDescriptor(desc)
                    : null;

            int attrCount = in.readUnsignedShort();
            out.writeShort(attrCount);
            for (int a = 0; a < attrCount; a++) {
                int attrNameIdx = in.readUnsignedShort();
                int attrLen = in.readInt();
                byte[] attrData = readExact(in, attrLen);
                String attrName = (attrNameIdx > 0 && attrNameIdx < cpCount) ? utf8[attrNameIdx] : null;
                out.writeShort(attrNameIdx);
                if (stub != null && "Code".equals(attrName)) {
                    int maxLocals = paramSlots(desc);
                    ByteArrayOutputStream codeBuf = new ByteArrayOutputStream();
                    DataOutputStream codeOut = new DataOutputStream(codeBuf);
                    codeOut.writeShort(2); // max_stack
                    codeOut.writeShort(maxLocals); // max_locals
                    codeOut.writeInt(stub.length);
                    codeOut.write(stub);
                    codeOut.writeShort(0); // exception_table_length
                    codeOut.writeShort(0); // attributes_count (no StackMapTable needed without jumps)
                    byte[] newAttr = codeBuf.toByteArray();
                    out.writeInt(newAttr.length);
                    out.write(newAttr);
                } else {
                    out.writeInt(attrLen);
                    out.write(attrData);
                }
            }
        }

        // class attributes
        copyAttributes(in, out);
        return baos.toByteArray();
    }

    private static void copyAttributes(DataInputStream in, DataOutputStream out) throws IOException {
        int attrCount = in.readUnsignedShort();
        out.writeShort(attrCount);
        for (int i = 0; i < attrCount; i++) {
            int nameIdx = in.readUnsignedShort();
            int len = in.readInt();
            out.writeShort(nameIdx);
            out.writeInt(len);
            out.write(readExact(in, len));
        }
    }

    private static byte[] readExact(DataInputStream in, int len) throws IOException {
        byte[] buf = new byte[len];
        in.readFully(buf);
        return buf;
    }

    private static byte[] stubCodeForDescriptor(String desc) {
        int rp = desc.indexOf(')');
        if (rp < 0 || rp + 1 >= desc.length()) {
            return null;
        }
        String ret = desc.substring(rp + 1);
        if ("V".equals(ret)) {
            return new byte[] { (byte) 0xB1 }; // return
        }
        if ("Z".equals(ret) || "B".equals(ret) || "C".equals(ret) || "S".equals(ret) || "I".equals(ret)) {
            return new byte[] { (byte) 0x03, (byte) 0xAC }; // iconst_0; ireturn
        }
        if ("J".equals(ret)) {
            return new byte[] { (byte) 0x09, (byte) 0xAD }; // lconst_0; lreturn
        }
        if ("F".equals(ret)) {
            return new byte[] { (byte) 0x0B, (byte) 0xAE }; // fconst_0; freturn
        }
        if ("D".equals(ret)) {
            return new byte[] { (byte) 0x0E, (byte) 0xAF }; // dconst_0; dreturn
        }
        return null;
    }

    private static int paramSlots(String desc) {
        int slots = 0;
        int i = 1; // skip '('
        while (i < desc.length()) {
            char c = desc.charAt(i);
            if (c == ')') {
                break;
            }
            if (c == 'J' || c == 'D') {
                slots += 2;
                i++;
            } else if (c == 'L') {
                slots += 1;
                int semi = desc.indexOf(';', i);
                if (semi < 0) break;
                i = semi + 1;
            } else if (c == '[') {
                i++;
                while (i < desc.length() && desc.charAt(i) == '[') i++;
                if (i < desc.length() && desc.charAt(i) == 'L') {
                    int semi = desc.indexOf(';', i);
                    if (semi < 0) break;
                    i = semi + 1;
                } else {
                    i++;
                }
                slots += 1;
            } else {
                slots += 1;
                i++;
            }
        }
        return slots;
    }
}
