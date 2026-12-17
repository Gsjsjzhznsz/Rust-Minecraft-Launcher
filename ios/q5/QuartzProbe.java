package quartz.ios.runtime;

import java.io.*;
import java.util.zip.ZipFile;

public final class QuartzProbe {
    private static PrintWriter output;
    private static String[] files;
    private static int checkGL(long address) {
        int stage=-21;
        try {
            {
                net.kdt.pojavlaunch.PojavClassLoader loader =
                    (net.kdt.pojavlaunch.PojavClassLoader) ClassLoader.getSystemClassLoader();
                output.println("Q6b CLASSLOADER " + loader.getClass().getName());
                for (int i=4; i<=7; i++) loader.addURL(new File(files[i]).toURI().toURL());
                linkClient(files,output,loader);
                try { auditGlfw(loader); } finally { output.flush(); }
                Class<?> check = loader.loadClass("quartz.ios.graphics.GLCheck");
                if (check.getClassLoader()!=loader) throw new IllegalStateException("loader mismatch");
                output.println("Q9A PROBE_PACKAGE_OK "+check.getName());
                output.println("Q6b LWJGL_BEGIN");
                stage=-22;
                String version = (String) check.getMethod("version", long.class).invoke(null, address);
                output.println("Q6b LWJGL_GL_VERSION=" + version);
                stage=-25;
                launchVanilla(loader);
            }
            return 1;
        } catch (Throwable failure) {
            output.println("Q9A CLIENT_FAIL stage="+stage);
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
                    if(linkFailures++<64) output.println("Q9A LWJGL_LINK_FAIL "+name+" "+problem);
                }
            }
            output.println("Q9A LWJGL_LINK checked="+lwjgl.size()+" failed="+linkFailures);
            for(String name:lwjgl) if(loader.getResource(name+".class")==null) {
                if(absent++<64) output.println("Q9A LWJGL_MISSING "+name);
            }
            output.println("Q9A LWJGL_CLASSES referenced="+lwjgl.size()+" absent="+absent);
            int total=needed.size();
            needed.removeAll(provided);
            output.println("Q9A GLFW_AUDIT classes="+classes+" skipped="+skipped+
                " required="+total+" missing="+needed.size());
            needed.stream().limit(96).forEach(name->output.println("Q9A GLFW_MISSING "+name));
            if(skipped>0 || total==0 || !needed.isEmpty() || absent>0 || linkFailures>0)
                throw new IllegalStateException("Incomplete vanilla LWJGL or GLFW bindings");
        } catch(IOException | ReflectiveOperationException | RuntimeException | LinkageError error) {
            output.println("Q9A GLFW_AUDIT failed="+error);
            throw new IllegalStateException("Client binding audit failed",error);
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
    private static native void runEntry(Class<?> main,String root,String assets,String[] profile);
    // The game loader already owns Gson. Keep credentials out of JLI, system
    // properties, the diagnostic plan and game argument logs.
    private static String[] profile(File gameRoot,ClassLoader loader) {
        File store=new File(gameRoot,"accounts.json");
        if(!store.isFile() || store.length()>4_194_304) return null;
        try {
            Class<?> parser=Class.forName("com.google.gson.Gson",true,loader);
            Object gson=parser.getConstructor().newInstance();
            var decode=parser.getMethod("fromJson",String.class,Class.class);
            var data=(java.util.Map<?,?>)decode.invoke(gson,java.nio.file.Files.readString(store.toPath()),java.util.Map.class);
            if(!(data.get("selected") instanceof String selected) ||
               !(data.get("accounts") instanceof java.util.List<?> accounts)) return null;
            for(Object item:accounts) {
                if(!(item instanceof java.util.Map<?,?> row) || !selected.equals(row.get("uuid")) ||
                   !"microsoft".equals(row.get("kind")) || !(row.get("accessToken") instanceof String token) ||
                   token.length()<16 || token.length()>16384 || !token.matches("[!-~]+")) continue;
                var url=new java.net.URL("https://api.minecraftservices.com/minecraft/profile");
                var conn=(javax.net.ssl.HttpsURLConnection)url.openConnection();
                conn.setInstanceFollowRedirects(false);
                conn.setUseCaches(false);
                conn.setConnectTimeout(5000);
                conn.setReadTimeout(5000);
                conn.setRequestProperty("Authorization","Bearer "+token);
                try {
                    int status=conn.getResponseCode();
                    output.println("Q9A PROFILE status="+status);
                    if(status!=200) return null;
                    try(var in=conn.getInputStream()) {
                        var json=new String(in.readNBytes(131072),java.nio.charset.StandardCharsets.UTF_8);
                        var verified=(java.util.Map<?,?>)decode.invoke(gson,json,java.util.Map.class);
                        if(verified.get("id") instanceof String uuid && uuid.matches("[0-9a-fA-F]{32}") &&
                           uuid.equalsIgnoreCase(selected.replace("-","")) &&
                           verified.get("name") instanceof String name && name.matches("[a-zA-Z0-9_]{1,16}"))
                            return new String[]{name,uuid,token};
                    }
                } finally { conn.disconnect(); }
            }
        } catch(Exception | LinkageError failed) {
            output.println("Q9A PROFILE unavailable="+failed.getClass().getSimpleName());
        }
        return null;
    }

    private static void verifyClock(PrintWriter log) throws Exception {
        double start=quartz.ios.NativeWindow.time();
        var sample=new java.util.concurrent.FutureTask<Double>(() -> {
            Thread.sleep(25);
            return quartz.ios.NativeWindow.time();
        });
        new Thread(sample,"Quartz-ClockCheck").start();
        double other=sample.get(5,java.util.concurrent.TimeUnit.SECONDS);
        if(!(other>start && other<=quartz.ios.NativeWindow.time()))
            throw new IllegalStateException("GLFW clock did not advance across threads");
        log.println("Q9A CLOCK shared=true delta_ms="+Math.round((other-start)*1000));
    }

    // Bounded diagnostics for integrated-server startup. Never record arguments.
    private static void observeWorld() {
        Thread monitor=new Thread(()->{
            try {
                int samples=0;
                for(int i=0;i<180 && samples<20;i++) {
                    Thread.sleep(3000);
                    var threads=Thread.getAllStackTraces();
                    if(threads.keySet().stream().noneMatch(t->t.getName().equals("Server thread"))) continue;
                    samples++;
                    for(var entry:threads.entrySet()) {
                        var thread=entry.getKey();
                        String name=thread.getName();
                        if(!name.equals("Server thread") && !name.equals("Render thread") &&
                           !name.startsWith("Netty Local")) continue;
                        var stack=entry.getValue();
                        StringBuilder line=new StringBuilder("Q9A WORLD sample=").append(samples)
                            .append(" thread=").append(name).append(" state=").append(thread.getState());
                        for(int j=0;j<Math.min(10,stack.length);j++)
                            line.append(' ').append(stack[j].getClassName()).append('.')
                                .append(stack[j].getMethodName()).append(':').append(stack[j].getLineNumber());
                        output.println(line);
                    }
                }
            } catch(InterruptedException stop) { Thread.currentThread().interrupt(); }
        },"Quartz-WorldCheck");
        monitor.setDaemon(true);
        monitor.start();
    }
    private static void launchVanilla(ClassLoader loader) throws Exception {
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
        String[] account=profile(root.getParentFile(),loader);
        File game=new File(root.getParentFile(),account==null?"quartz-demo":"quartz-vanilla");
        if(!game.isDirectory() && !game.mkdirs()) throw new IOException("game directory");
        Thread.currentThread().setContextClassLoader(loader);
        // The pinned vanilla client caches its AppKit flag in enn.a exactly once.
        // LWJGL and the JVM retain the platform they detected at startup.
        var desktop=Class.forName("enn",false,loader);
        if(desktop.getClassLoader()!=loader ||
           !main.getProtectionDomain().getCodeSource().equals(desktop.getProtectionDomain().getCodeSource()))
            throw new IllegalStateException("client platform class source mismatch");
        String original=System.setProperty("os.name","iOS");
        try {
            Class.forName("enn",true,loader);
        } finally {
            if(original==null) System.clearProperty("os.name");
            else System.setProperty("os.name",original);
        }
        boolean cocoa=desktop.getField("a").getBoolean(null);
        output.println("Q9A CLIENT_PLATFORM appkit="+cocoa+" restored="+
            java.util.Objects.equals(original,System.getProperty("os.name")));
        if(cocoa) throw new IllegalStateException("unexpected AppKit window route");
        observeWorld();
        output.println("Q9A MC_MAIN_BEGIN vanilla=1.20.1 demo="+(account==null));
        runEntry(main,game.getAbsolutePath(),new File(root,"assets").getAbsolutePath(),account);
        output.println("Q9A MC_MAIN_RETURN");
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
            log.println("Q9A CLASSPATH portable="+(urls.length-1));
            for(var url:urls) loader.addURL(url);
            {
                boolean same=Class.forName("org.lwjgl.glfw.GLFW",false,loader).getClassLoader()==loader;
                log.println("Q9A UNIFIED_LOADER glfw="+same);
                Class<?> main=Class.forName("net.minecraft.client.main.Main",false,loader);
                var method=main.getMethod("main",String[].class);
                boolean valid=main.getClassLoader()==loader && method.getReturnType()==void.class
                    && java.lang.reflect.Modifier.isStatic(method.getModifiers());
                log.println("Q9A ENTRY linked="+valid+" initialized=false");
                for(String name:new String[]{"com.mojang.brigadier.CommandDispatcher",
                        "com.google.gson.Gson","org.joml.Matrix4f","org.slf4j.Logger"}) {
                    try {
                        Class.forName(name,false,loader);
                        log.println("Q9A DEP "+name+" OK");
                    } catch(ClassNotFoundException | LinkageError problem) {
                        log.println("Q9A DEP "+name+" "+problem);
                    }
                }
            }
        } catch(IOException | ReflectiveOperationException | LinkageError | RuntimeException failure) {
            log.println("Q9A ENTRY failed="+failure);
        }
    }

    private static void inspectClient(File dir,PrintWriter log) {
        File client=new File(dir,"versions/1.20.1/1.20.1.jar");
        if (!client.isFile()) { log.println("Q9A CLIENT missing"); return; }
        try (ZipFile zip=new ZipFile(client)) {
            var entry=zip.getEntry("net/minecraft/client/main/Main.class");
            if(entry==null) { log.println("Q9A CLIENT main_missing"); return; }
            try(DataInputStream in=new DataInputStream(zip.getInputStream(entry))) {
                if(in.readInt()!=0xcafebabe) throw new IOException("class header");
                in.readUnsignedShort();
                int major=in.readUnsignedShort();
                log.println("Q9A CLIENT main=true major="+major+" java17="+(major>=45 && major<=61));
            }
        } catch(IOException failure) {
            log.println("Q9A CLIENT unreadable="+failure.getClass().getSimpleName());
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
                verifyClock(log);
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
                    if (result == 1) log.println("Q9A GAME_RETURN_AFTER_SWAP");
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
