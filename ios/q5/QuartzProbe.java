package quartz.ios.runtime;

import java.io.*;
import java.util.zip.ZipFile;

public final class QuartzProbe {
    private static PrintWriter output;
    private static String[] files;
    private static int checkGL(long address,long color,long clear,long draw,long token) {
        int stage=-21;
        try {
            {
                net.kdt.pojavlaunch.PojavClassLoader loader =
                    (net.kdt.pojavlaunch.PojavClassLoader) ClassLoader.getSystemClassLoader();
                output.println("Q6b CLASSLOADER " + loader.getClass().getName());
                for (int i=4; i<=7; i++) loader.addURL(new File(files[i]).toURI().toURL());
                linkClient(files,output,loader);
                auditGlfw(loader);
                Class<?> check = loader.loadClass("quartz.ios.graphics.GLCheck");
                if (check.getClassLoader()!=loader) throw new IllegalStateException("loader mismatch");
                output.println("Q7H PROBE_PACKAGE_OK "+check.getName());
                output.println("Q6b LWJGL_BEGIN");
                stage=-22;
                String version = (String) check.getMethod("version", long.class).invoke(null, address);
                output.println("Q6b LWJGL_GL_VERSION=" + version);
                output.println("Q7H JAVA_LOOP_BEGIN thread="+Thread.currentThread().getName());
                stage=-23;
                int total=(Integer)check.getMethod("run",long.class,long.class,long.class,long.class)
                    .invoke(null,color,clear,draw,token);
                output.println("Q7H JAVA_LOOP_END swaps=150 events="+total);
                stage=-25;
                verifyEntry(loader);
            }
            return 1;
        } catch (Throwable failure) {
            output.println("Q7H LWJGL_FAIL stage="+stage);
            failure.printStackTrace(output);
            return stage;
        }
    }
    // Inspect references without executing any game code or loading a desktop GLFW.
    private static void auditGlfw(ClassLoader loader) {
        if(files.length<9) return;
        File jar=new File(files[8],"versions/1.20.1/1.20.1.jar");
        if(!jar.isFile()) return;
        try(ZipFile zip=new ZipFile(jar)) {
            var provided=new java.util.HashSet<String>();
            for(var method:Class.forName("org.lwjgl.glfw.GLFW",false,loader).getDeclaredMethods()) {
                if(java.lang.reflect.Modifier.isPublic(method.getModifiers()) &&
                        java.lang.reflect.Modifier.isStatic(method.getModifiers())) {
                    var type=java.lang.invoke.MethodType.methodType(method.getReturnType(),method.getParameterTypes());
                    provided.add(method.getName()+type.toMethodDescriptorString());
                }
            }
            var needed=new java.util.TreeSet<String>();
            var lwjgl=new java.util.TreeSet<String>();
            var entries=zip.entries();
            int skipped=0, classes=0;
            long budget=128L<<20;
            while(entries.hasMoreElements()) {
                var entry=entries.nextElement();
                if(!entry.getName().endsWith(".class")) continue;
                long size=entry.getSize();
                if(size<10 || size>2_097_152 || size>budget) { skipped++; continue; }
                budget-=size;
                try(var in=new DataInputStream(new BufferedInputStream(zip.getInputStream(entry)))) {
                    scanMethods(in,needed,lwjgl);
                    classes++;
                } catch(IOException | RuntimeException malformed) { skipped++; }
            }
            int absent=0,linkFailures=0;
            for(String name:lwjgl) {
                try {
                    Class.forName(name.replace('/','.'),false,loader);
                } catch(ClassNotFoundException | LinkageError | SecurityException problem) {
                    if(linkFailures++<64) output.println("Q7H LWJGL_LINK_FAIL "+name+" "+problem);
                }
            }
            output.println("Q7H LWJGL_LINK checked="+lwjgl.size()+" failed="+linkFailures);
            for(String name:lwjgl) if(loader.getResource(name+".class")==null) {
                if(absent++<64) output.println("Q7H LWJGL_MISSING "+name);
            }
            output.println("Q7H LWJGL_CLASSES referenced="+lwjgl.size()+" absent="+absent);
            int total=needed.size();
            needed.removeAll(provided);
            output.println("Q7H GLFW_AUDIT classes="+classes+" skipped="+skipped+
                " required="+total+" missing="+needed.size());
            needed.stream().limit(96).forEach(name->output.println("Q7H GLFW_MISSING "+name));
        } catch(IOException | ReflectiveOperationException | RuntimeException | LinkageError error) {
            output.println("Q7H GLFW_AUDIT failed="+error);
        }
    }

    private static void scanMethods(DataInputStream in,java.util.Set<String> needed,java.util.Set<String> lwjgl) throws IOException {
        if(in.readInt()!=0xcafebabe) throw new IOException("class");
        in.skipNBytes(4);
        int count=in.readUnsignedShort();
        String[] text=new String[count];
        int[] a=new int[count], b=new int[count];
        byte[] tags=new byte[count];
        boolean glfw=false;
        for(int i=1;i<count;i++) {
            switch(tags[i]=in.readByte()) {
                case 1 -> {
                    text[i]=in.readUTF();
                    glfw |= "org/lwjgl/glfw/GLFW".equals(text[i]);
                }
                case 3,4 -> in.skipNBytes(4);
                case 5,6 -> { in.skipNBytes(8); i++; }
                case 7,8,16,19,20 -> a[i]=in.readUnsignedShort();
                case 9,10,11,12,17,18 -> { a[i]=in.readUnsignedShort(); b[i]=in.readUnsignedShort(); }
                case 15 -> in.skipNBytes(3);
                default -> throw new IOException("constant pool tag");
            }
        }
        for(int i=1;i<count;i++) if(tags[i]==7 && text[a[i]].startsWith("org/lwjgl/"))
            lwjgl.add(text[a[i]]);
        if(glfw) for(int i=1;i<count;i++) {
            if(tags[i]==10 && "org/lwjgl/glfw/GLFW".equals(text[a[a[i]]]))
                needed.add(text[a[b[i]]]+text[b[b[i]]]);
        }
    }

    private static native int bridgeMask();
    private static native int render();
    private static native void runEntry(Class<?> main,String root,String assets);
    private static void verifyEntry(ClassLoader loader) throws Exception {
        File root=new File(files[8]);
        File client=new File(root,"versions/1.20.1/1.20.1.jar");
        var digest=java.security.MessageDigest.getInstance("SHA-1");
        try(var stream=new BufferedInputStream(new FileInputStream(client))) {
            byte[] buf=new byte[65536];
            for(int n;(n=stream.read(buf))!=-1;) digest.update(buf,0,n);
        }
        if(!java.util.HexFormat.of().formatHex(digest.digest()).equals("0c3ec587af28e5a785c0b4a7b8a30f9a8f78f838"))
            throw new IOException("Expected vanilla 1.20.1 client");
        var main=Class.forName("net.minecraft.client.main.Main",false,loader);
        if(main.getClassLoader()!=loader || !client.getCanonicalFile().equals(
            new File(main.getProtectionDomain().getCodeSource().getLocation().toURI()).getCanonicalFile()))
            throw new IllegalStateException("unexpected client source");
        output.println("Q7H MC_MAIN_BEGIN vanilla=1.20.1 credentials=false");
        try {
            runEntry(main,root.getAbsolutePath(),new File(root,"assets").getAbsolutePath());
        } catch(RuntimeException problem) {
            boolean entered=java.util.Arrays.stream(problem.getStackTrace()).anyMatch(frame->
                frame.getClassName().equals(main.getName()) && frame.getMethodName().equals("main"));
            if(entered && problem.getClass().getName().equals("joptsimple.MissingRequiredOptionsException")
                    && String.valueOf(problem.getMessage()).endsWith("[accessToken]")) {
                output.println("Q7H MC_MAIN_ARGUMENTS_OK stopped=missing_accessToken");
                return;
            }
            throw problem;
        }
        throw new IllegalStateException("unexpected return from Minecraft");
    }
    // Keep desktop dependencies out of the live LWJGL loader. Never initialize Main here.
    private static void linkClient(String[] args,PrintWriter log,net.kdt.pojavlaunch.PojavClassLoader loader) {
        if(args.length<=9) return;
        File client=new File(args[8],"versions/1.20.1/1.20.1.jar");
        if(!client.isFile() || args.length<=9) return;
        try {
            java.net.URL[] urls=new java.net.URL[args.length-8];
            urls[0]=client.toURI().toURL();
            for(int i=9;i<args.length;i++) urls[i-8]=new File(args[i]).toURI().toURL();
            log.println("Q7H CLASSPATH portable="+(urls.length-1));
            for(var url:urls) loader.addURL(url);
            {
                boolean same=Class.forName("org.lwjgl.glfw.GLFW",false,loader).getClassLoader()==loader;
                log.println("Q7H UNIFIED_LOADER glfw="+same);
                Class<?> main=Class.forName("net.minecraft.client.main.Main",false,loader);
                var method=main.getMethod("main",String[].class);
                boolean valid=main.getClassLoader()==loader && method.getReturnType()==void.class
                    && java.lang.reflect.Modifier.isStatic(method.getModifiers());
                log.println("Q7H ENTRY linked="+valid+" initialized=false");
                for(String name:new String[]{"com.mojang.brigadier.CommandDispatcher",
                        "com.google.gson.Gson","org.joml.Matrix4f","org.slf4j.Logger"}) {
                    try {
                        Class.forName(name,false,loader);
                        log.println("Q7H DEP "+name+" OK");
                    } catch(ClassNotFoundException | LinkageError problem) {
                        log.println("Q7H DEP "+name+" "+problem);
                    }
                }
            }
        } catch(IOException | ReflectiveOperationException | LinkageError | RuntimeException failure) {
            log.println("Q7H ENTRY failed="+failure);
        }
    }

    private static void inspectClient(File dir,PrintWriter log) {
        File client=new File(dir,"versions/1.20.1/1.20.1.jar");
        if (!client.isFile()) { log.println("Q7H CLIENT missing"); return; }
        try (ZipFile zip=new ZipFile(client)) {
            var entry=zip.getEntry("net/minecraft/client/main/Main.class");
            if(entry==null) { log.println("Q7H CLIENT main_missing"); return; }
            try(DataInputStream in=new DataInputStream(zip.getInputStream(entry))) {
                if(in.readInt()!=0xcafebabe) throw new IOException("class header");
                in.readUnsignedShort();
                int major=in.readUnsignedShort();
                log.println("Q7H CLIENT main=true major="+major+" java17="+(major>=45 && major<=61));
            }
        } catch(IOException failure) {
            log.println("Q7H CLIENT unreadable="+failure.getClass().getSimpleName());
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
                    if (jar.getEntry("quartz/ios/runtime/QuartzProbe.class") == null) throw new IOException("classpath");
                }
                if(args.length>8) { inspectClient(new File(args[8]),log); }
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
