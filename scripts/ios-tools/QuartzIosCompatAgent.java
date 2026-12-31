package quartz.ios;

import java.io.ByteArrayInputStream;
import java.io.ByteArrayOutputStream;
import java.io.DataInputStream;
import java.io.DataOutputStream;
import java.io.File;
import java.io.FileInputStream;
import java.io.IOException;
import java.io.PrintStream;
import java.lang.instrument.ClassFileTransformer;
import java.lang.instrument.Instrumentation;
import java.nio.charset.StandardCharsets;
import java.security.ProtectionDomain;
import java.util.Map;

/**
 * Lightweight zero-dependency iOS compatibility Java agent.
 *
 * 1) On iOS, OpenJDK reports os.name="Mac OS X", causing Minecraft 26.3+'s
 *    com.mojang.blaze3d.platform.MacosUtil to invoke macOS AppKit APIs via
 *    ca.weblite.objc (which attempts to unpack macOS libjcocoa.dylib and query
 *    NSApplication.sharedApplication, crashing on iOS/UIKit).
 *    This transformer rewrites every static void/primitive method (other than
 *    &lt;clinit&gt;) in com/mojang/blaze3d/platform/MacosUtil into a safe no-op
 *    return without touching class/package ownership.
 *
 * 2) Legacy Forge (e.g. Minecraft 1.5.2 / 1.6.4) ships asm-all-4.1 whose
 *    org.objectweb.asm.ClassReader rejects class files with major version > 51
 *    (Java 7). On iOS, lwjgl-ios.jar is compiled for Java 8 (major version 52),
 *    causing FMLDeobfuscatingRemapper.findAndMergeSuperMaps() to throw
 *    IllegalArgumentException when reading org.lwjgl.* during Minecraft.class
 *    loading (and FML's LogManager.reset() silently drops LaunchWrapper's error).
 *    This transformer relaxes ASM 4.x's ClassReader version guard from 51 (V1_7)
 *    to 52 (V1_8) so legacy Forge can load cleanly alongside lwjgl-ios.jar.
 */
public final class QuartzIosCompatAgent implements ClassFileTransformer {
    private static final String TARGET_MACOS_UTIL = "com/mojang/blaze3d/platform/MacosUtil";
    private static final String TARGET_NARRATOR_OSX = "com/mojang/text2speech/NarratorOSX";
    private static final String TARGET_OBJC_NSOBJECT = "ca/weblite/objc/NSObject";
    private static final String TARGET_OBJC_RUNTIME_UTILS = "ca/weblite/objc/RuntimeUtils";
    private static final String TARGET_ASM_CLASS_READER = "org/objectweb/asm/ClassReader";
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
    }

    @Override
    public byte[] transform(
            ClassLoader loader,
            String className,
            Class<?> classBeingRedefined,
            ProtectionDomain protectionDomain,
            byte[] classfileBuffer) {
        if (classfileBuffer == null || className == null) {
            return null;
        }
        if (TARGET_MACOS_UTIL.equals(className)) {
            try {
                byte[] patched = stubStaticMethods(classfileBuffer);
                logDiag("[quartz-ios-agent] neutralized " + className + " for iOS");
                return patched;
            } catch (Throwable t) {
                logDiag("[quartz-ios-agent] failed to transform " + className + ": " + t);
                return null;
            }
        }
        if (TARGET_NARRATOR_OSX.equals(className)
                || TARGET_OBJC_NSOBJECT.equals(className)
                || TARGET_OBJC_RUNTIME_UTILS.equals(className)) {
            try {
                boolean stubClinit = TARGET_OBJC_RUNTIME_UTILS.equals(className);
                byte[] patched = neutralizeObjcClass(classfileBuffer, stubClinit);
                logDiag("[quartz-ios-agent] neutralized " + className + " for iOS");
                return patched;
            } catch (Throwable t) {
                logDiag("[quartz-ios-agent] failed to transform " + className + ": " + t);
                return null;
            }
        }
        if (TARGET_ASM_CLASS_READER.equals(className)) {
            try {
                byte[] patched = patchAsm4ClassReader(classfileBuffer);
                if (patched != null) {
                    logDiag("[quartz-ios-agent] patched " + className + " max class version 51 -> 52 for Java 8 LWJGL");
                }
                return patched;
            } catch (Throwable t) {
                logDiag("[quartz-ios-agent] failed to patch " + className + ": " + t);
                return null;
            }
        }
        return null;
    }

    /**
     * Relaxes ASM 4.x ClassReader.<init>([BII)V major-version check from 51 (V1_7) to 52 (V1_8).
     * Exact bytecode sequence in ASM 4.0/4.1:
     *   10 06        bipush 6
     *   60           iadd
     *   B6 xx yy     invokevirtual readShort(I)S
     *   10 33        bipush 51 (Opcodes.V1_7)
     *   A4 00 0B     if_icmple +11
     * Returns null if not ASM 4.x (leaving ASM 5+/7+/9+ completely untouched).
     */
    static byte[] patchAsm4ClassReader(byte[] raw) {
        if (raw == null || raw.length < 16) {
            return null;
        }
        for (int i = 0; i <= raw.length - 9; i++) {
            if (raw[i] == (byte) 0x10
                    && raw[i + 1] == (byte) 0x06
                    && raw[i + 2] == (byte) 0x60
                    && raw[i + 3] == (byte) 0xB6
                    && raw[i + 6] == (byte) 0x10
                    && raw[i + 7] == (byte) 0x33
                    && raw[i + 8] == (byte) 0xA4) {
                byte[] copy = new byte[raw.length];
                System.arraycopy(raw, 0, copy, 0, raw.length);
                copy[i + 7] = (byte) 0x34; // 52 = Opcodes.V1_8
                return copy;
            }
        }
        return null;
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

    /**
     * Neutralizes com.mojang.text2speech.NarratorOSX for iOS.
     *
     * On iOS, OpenJDK reports os.name="Mac OS X", causing text2speech's
     * Narrator.getNarrator() to instantiate NarratorOSX, which constructs a
     * ca.weblite.objc.NSObject for macOS AppKit NSSpeechSynthesizer and calls
     * RuntimeUtils.init() (UnsatisfiedLinkError: libobjcbridge.dylib absent on
     * iOS). Rewriting <init>()V to just super() and stubbing say/clear/active/
     * destroy avoids loading java-objc-bridge entirely while keeping active()
     * returning false.
     */
    static byte[] neutralizeObjcClass(byte[] raw, boolean stubClinit) throws IOException {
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
        int[] classNameIdx = new int[cpCount];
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
                case 3:
                case 4:
                case 9:
                case 10:
                case 11:
                case 12:
                case 17:
                case 18:
                    out.write(readExact(in, 4));
                    break;
                case 5:
                case 6:
                    out.write(readExact(in, 8));
                    i++;
                    break;
                case 7: { // CONSTANT_Class
                    int idx = in.readUnsignedShort();
                    classNameIdx[i] = idx;
                    out.writeShort(idx);
                    break;
                }
                case 8:
                case 16:
                case 19:
                case 20:
                    out.write(readExact(in, 2));
                    break;
                case 15:
                    out.write(readExact(in, 3));
                    break;
                default:
                    throw new IOException("Unsupported constant pool tag: " + tag);
            }
        }

        // access_flags, this_class, super_class
        int classAccess = in.readUnsignedShort();
        int thisClass = in.readUnsignedShort();
        int superClass = in.readUnsignedShort();
        out.writeShort(classAccess);
        out.writeShort(thisClass);
        out.writeShort(superClass);

        String superName = null;
        if (superClass > 0 && superClass < cpCount) {
            int ni = classNameIdx[superClass];
            if (ni > 0 && ni < cpCount) {
                superName = utf8[ni];
            }
        }

        // interfaces
        int ifCount = in.readUnsignedShort();
        out.writeShort(ifCount);
        out.write(readExact(in, ifCount * 2));

        // fields
        int fieldCount = in.readUnsignedShort();
        out.writeShort(fieldCount);
        for (int i = 0; i < fieldCount; i++) {
            out.write(readExact(in, 6));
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
            boolean isInit = "<init>".equals(name);
            boolean isClinitStub = stubClinit && "<clinit>".equals(name);
            byte[] stub = isClinitStub
                    ? new byte[] { (byte) 0xB1 }
                    : ((!"<clinit>".equals(name) && !isInit && desc != null)
                        ? stubCodeForDescriptorOrNull(desc)
                        : null);

            int attrCount = in.readUnsignedShort();
            out.writeShort(attrCount);
            for (int a = 0; a < attrCount; a++) {
                int attrNameIdx = in.readUnsignedShort();
                int attrLen = in.readInt();
                byte[] attrData = readExact(in, attrLen);
                String attrName = (attrNameIdx > 0 && attrNameIdx < cpCount) ? utf8[attrNameIdx] : null;
                out.writeShort(attrNameIdx);
                if (isInit && "Code".equals(attrName) && attrData.length >= 12) {
                    int origMaxStack = ((attrData[0] & 0xFF) << 8) | (attrData[1] & 0xFF);
                    int origMaxLocals = ((attrData[2] & 0xFF) << 8) | (attrData[3] & 0xFF);
                    int origCodeLen = ((attrData[4] & 0xFF) << 24)
                            | ((attrData[5] & 0xFF) << 16)
                            | ((attrData[6] & 0xFF) << 8)
                            | (attrData[7] & 0xFF);
                    int superEnd = findSimpleSuperInitEnd(attrData, 8, origCodeLen);
                    if (superEnd > 0) {
                        byte[] initCode = new byte[superEnd + 1];
                        System.arraycopy(attrData, 8, initCode, 0, superEnd);
                        initCode[superEnd] = (byte) 0xB1; // return
                        ByteArrayOutputStream codeBuf = new ByteArrayOutputStream();
                        DataOutputStream codeOut = new DataOutputStream(codeBuf);
                        codeOut.writeShort(Math.max(origMaxStack, 2));
                        codeOut.writeShort(Math.max(origMaxLocals, 1));
                        codeOut.writeInt(initCode.length);
                        codeOut.write(initCode);
                        codeOut.writeShort(0); // exception_table_length
                        codeOut.writeShort(0); // attributes_count
                        byte[] newAttr = codeBuf.toByteArray();
                        out.writeInt(newAttr.length);
                        out.write(newAttr);
                    } else {
                        out.writeInt(attrLen);
                        out.write(attrData);
                    }
                } else if (stub != null && "Code".equals(attrName)) {
                    int maxLocals = ((access & ACC_STATIC) == 0 ? 1 : 0) + paramSlots(desc);
                    ByteArrayOutputStream codeBuf = new ByteArrayOutputStream();
                    DataOutputStream codeOut = new DataOutputStream(codeBuf);
                    codeOut.writeShort(2); // max_stack
                    codeOut.writeShort(maxLocals); // max_locals
                    codeOut.writeInt(stub.length);
                    codeOut.write(stub);
                    codeOut.writeShort(0); // exception_table_length
                    codeOut.writeShort(0); // attributes_count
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

    /**
     * Finds the byte offset immediately after the first invokespecial (0xB7)
     * in a constructor's bytecode if only simple argument-loading opcodes
     * precede it. Supports super(), super("NSObject"), super(arg1, ...), etc.
     * Returns -1 if any control-flow or unrecognized opcode is encountered.
     */
    private static int findSimpleSuperInitEnd(byte[] attrData, int codeStart, int codeLen) {
        if (codeLen < 4 || attrData.length < codeStart + codeLen) {
            return -1;
        }
        int pc = 0;
        while (pc < codeLen) {
            int op = attrData[codeStart + pc] & 0xFF;
            if (op == 0xB7) { // invokespecial (3 bytes)
                return (pc + 3 <= codeLen) ? (pc + 3) : -1;
            }
            if ((op >= 0x01 && op <= 0x0F) // aconst_null, iconst..dconst
                    || (op >= 0x1A && op <= 0x2D)) { // iload_0..aload_3
                pc += 1;
            } else if (op == 0x10 || op == 0x12 || (op >= 0x15 && op <= 0x19)) {
                // bipush, ldc, iload..aload
                pc += 2;
            } else if (op == 0x11 || op == 0x13 || op == 0x14) {
                // sipush, ldc_w, ldc2_w
                pc += 3;
            } else {
                return -1;
            }
        }
        return -1;
    }

    private static byte[] stubCodeForDescriptorOrNull(String desc) {
        byte[] prim = stubCodeForDescriptor(desc);
        if (prim != null) {
            return prim;
        }
        int rp = desc.indexOf(')');
        if (rp >= 0 && rp + 1 < desc.length()) {
            char c = desc.charAt(rp + 1);
            if (c == 'L' || c == '[') {
                return new byte[] { (byte) 0x01, (byte) 0xB0 }; // aconst_null; areturn
            }
        }
        return null;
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
