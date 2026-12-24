package quartz.ios.runtime;

import java.io.*;
import java.util.zip.ZipFile;

public final class QuartzProbe {
    private static final String VERSION=System.getProperty("quartz.minecraft","1.20.1");
    private static final boolean SDL="sdl".equals(System.getProperty("quartz.window"));
    private static final boolean RELEASE26=VERSION.startsWith("26.");
    private static final boolean MODERN="1.21.11".equals(VERSION);
    private static final String CLIENT="versions/"+VERSION+"/"+VERSION+".jar";
    private static final String SHA1=switch(VERSION) {
        case "1.20.1" -> "0c3ec587af28e5a785c0b4a7b8a30f9a8f78f838";
        case "1.21.11" -> "ba2df812c2d12e0219c489c4cd9a5e1f0760f5bd";
        case "26.1" -> "191771837687b766537a8c4607cb6fad79c533a1";
        case "26.2" -> "2dc72797acbc1b63fc16a11c4ac393605f453754";
        case "26.3" -> "e877b6a07acd633fb3bb475002175cec036e7b87";
        default -> VERSION.startsWith("26.") ? System.getProperty("quartz.clientSHA1") : null;
    };
    private static PrintWriter output;
    private static String[] files;
    // Verify the libraries LWJGL actually selected, including re-exported symbols.
    private static void auditShaders(ClassLoader loader) throws Exception {
        var lookup=Class.forName("org.lwjgl.system.FunctionProvider",false,loader)
            .getMethod("getFunctionAddress",CharSequence.class);
        try(var in=new BufferedReader(new InputStreamReader(
                QuartzProbe.class.getResourceAsStream("/shaders-26.3.txt")))) {
            var names=in.lines().toList();
            for(String module:new String[]{"shaderc.Shaderc","spvc.Spvc"}) {
                String prefix=module.substring(0,module.indexOf('.'))+"_";
                output.println("Q14B SHADER_LOAD module="+module);
                Object lib=Class.forName("org.lwjgl.util."+module,true,loader).getMethod("getLibrary").invoke(null);
                int verified=0;
                for(String name:names) if(name.startsWith(prefix)) {
                    if((long)lookup.invoke(lib,name)==0) throw new UnsatisfiedLinkError("Missing "+name);
                    verified++;
                }
                if(verified==0) throw new IOException("No symbols for "+module);
                output.println("Q14B SHADER_READY module="+module+" symbols="+verified);
            }
        }
    }
    private static int checkGL(long address) {
        int stage=-21;
        try {
            {
                net.kdt.pojavlaunch.PojavClassLoader loader =
                    (net.kdt.pojavlaunch.PojavClassLoader) ClassLoader.getSystemClassLoader();
                output.println("Q6b CLASSLOADER " + loader.getClass().getName());
                for (int i=4; i<=7; i++) loader.addURL(new File(files[i]).toURI().toURL());
                linkClient(files,output,loader);
                if(Boolean.getBoolean("quartz.jna613")) {
                    output.println("Q14B JNA_BEGIN java=5.13.0 dispatch=6.1.6");
                    Class<?> jna=Class.forName("com.sun.jna.Native",true,loader);
                    jna.getMethod("getLastError").invoke(null);
                    output.println("Q14B JNA_READY source="+new File(jna.getProtectionDomain()
                        .getCodeSource().getLocation().toURI()).getName()+" pointer_bytes="+jna.getField("POINTER_SIZE").getInt(null));
                }
                try { auditWindow(loader); } finally { output.flush(); }
                Class<?> check = loader.loadClass("quartz.ios.graphics.GLCheck");
                if (check.getClassLoader()!=loader) throw new IllegalStateException("loader mismatch");
                output.println("Q14B PROBE_PACKAGE_OK "+check.getName());
                output.println("Q6b LWJGL_BEGIN");
                stage=-22;
                String version = (String) check.getMethod("version", long.class).invoke(null, address);
                if(RELEASE26) bindSync(Class.forName("org.lwjgl.opengl.GL32C",false,loader));
                output.println("Q6b LWJGL_GL_VERSION=" + version);
                if(SDL) {
                    Class<?> binding=Class.forName("org.lwjgl.sdl.SDL_LogOutputFunctionI",true,loader);
                    Class<?> provider=Class.forName("org.lwjgl.sdl.SDL",true,loader);
                    Object library=provider.getMethod("getLibrary").invoke(null);
                    long addressSDL=(long)Class.forName("org.lwjgl.system.FunctionProvider",false,loader)
                        .getMethod("getFunctionAddress",CharSequence.class).invoke(library,"SDL_GetVersion");
                    if(addressSDL==0 || binding.getClassLoader()!=loader)
                        throw new IllegalStateException("SDL binding or provider mismatch");
                    output.println("Q14B SDL_LINK descriptor=ready host_jni=ready");
                    auditShaders(loader);
                }
                stage=-25;
                launchVanilla(loader);
            }
            return 1;
        } catch (Throwable failure) {
            output.println("Q14B CLIENT_FAIL stage="+stage);
            failure.printStackTrace(output);
            return stage;
        }
    }
    // Inspect references without executing any game code or loading a desktop GLFW.
    // Reuse the launch-time constant pool pass. No eager initialization of
    // Minecraft, optional desktop services, or any referenced library.
    private static void dependencyReport(ClassLoader loader,java.util.Set<String> refs,
            java.util.Set<String> methods,java.util.Set<String> provided,int scanned,int skipped) {
        String docs=System.getProperty("quartz.documents");
        if(docs==null) return;
        try(var out=new PrintWriter(new BufferedWriter(new FileWriter(new File(docs,"quartz-dependencies.log"),true)))) {
            String vk=System.getProperty("org.lwjgl.vulkan.libname");
            out.println("Q14B GAME_GRAPHICS window="+(SDL?"SDL3":"GLFW")+" backend=OpenGL vulkan_loader="+
                (vk==null?"default":new File(vk).getName())+" dedicated_present="+(vk!=null && new File(vk).isFile())+
                " shaderc_override="+(System.getProperty("org.lwjgl.shaderc.libname")!=null)+
                " spvc_override="+(System.getProperty("org.lwjgl.spvc.libname")!=null));
            out.println("JVM version="+System.getProperty("java.runtime.version")+" arch="+System.getProperty("os.arch")+
                " loader="+loader.getClass().getName()+" max_heap="+Runtime.getRuntime().maxMemory());
            var sources=new java.util.TreeMap<String,Integer>();
            var duplicates=new java.util.TreeMap<String,String>();
            for(int i=4;i<files.length;i++) {
                var file=i==8?new File(files[i],CLIENT):new File(files[i]);
                try(var jar=new java.util.jar.JarFile(file)) {
                    var manifest=jar.getManifest();
                    String impl=manifest==null?null:manifest.getMainAttributes().getValue("Implementation-Version");
                    out.println("CLASSPATH index="+i+" file="+file.getName()+" entries="+jar.size()+
                        " bytes="+file.length()+" implementation="+impl);
                    var entries=jar.entries();
                    while(entries.hasMoreElements()) {
                        String path=entries.nextElement().getName();
                        if(!path.endsWith(".class") || !refs.contains(path.substring(0,path.length()-6))) continue;
                        String prior=duplicates.putIfAbsent(path,file.getName());
                        if(prior!=null) out.println("DUPLICATE "+path+" in="+prior+","+file.getName());
                    }
                } catch(IOException bad) {out.println("JAR_UNREADABLE "+file.getName()+" "+bad.getClass().getName());}
            }
            int absent=0;
            out.println("STATIC_REFERENCES classes_scanned="+scanned+" skipped="+skipped+" external="+refs.size());
            for(String name:refs) {
                var u=loader.getResource(name+".class");
                String provider="unresolved";
                if(u==null) absent++;
                else if(u.getProtocol().equals("jrt")) provider="JDK:"+u.getPath().split("/")[1];
                else if(u.getProtocol().equals("jar")) {
                    String path=u.getPath();
                    int end=path.indexOf("!/");
                    provider=end<0?"jar":new File(path.substring(0,end)).getName();
                } else provider=u.getProtocol();
                sources.merge(provider,1,Integer::sum);
                out.println((u==null?"UNRESOLVED_REF ":"RESOLVED_REF ")+name+" source="+provider);
            }
            for(var e:sources.entrySet()) out.println("PROVIDER "+e.getKey()+" references="+e.getValue());
            for(String method:methods) out.println((provided.contains(method)?"WINDOW_OK ":"WINDOW_MISSING ")+method);
            out.println("SUMMARY external="+refs.size()+" unresolved="+absent+
                " (static references may be optional; reflection and dynamic paths require runtime evidence)");
            output.println("Q14B DEPENDENCIES external="+refs.size()+" unresolved="+absent);
        } catch(IOException|RuntimeException|LinkageError failure) {
            output.println("Q14B DEPENDENCIES partial="+failure.getClass().getName());
        }
    }

    private static void auditWindow(ClassLoader loader) {
        if(files.length<9) return;
        File jar=new File(files[8],CLIENT);
        if(!jar.isFile()) return;
        try(ZipFile zip=new ZipFile(jar)) {
            var provided=new java.util.HashSet<String>();
            var needed=new java.util.TreeSet<String>();
            var lwjgl=new java.util.TreeSet<String>();
            var refs=new java.util.HashSet<String>();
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
                    scanMethods(in,needed,lwjgl,refs);
                    classes++;
                } catch(IOException | RuntimeException malformed) { skipped++; }
            }
            refs.removeIf(name->zip.getEntry(name+".class")!=null);
            var owners=new java.util.HashSet<String>();
            for(String key:needed) owners.add(key.substring(0,key.indexOf('#')));
            for(String owner:owners) for(var method:Class.forName(owner.replace('/','.'),false,loader).getDeclaredMethods()) {
                if(java.lang.reflect.Modifier.isPublic(method.getModifiers()) &&
                        java.lang.reflect.Modifier.isStatic(method.getModifiers())) {
                    var type=java.lang.invoke.MethodType.methodType(method.getReturnType(),method.getParameterTypes());
                    provided.add(owner+"#"+method.getName()+type.toMethodDescriptorString());
                }
            }
            dependencyReport(loader,new java.util.TreeSet<>(refs),needed,provided,classes,skipped);
            int absent=0,linkFailures=0;
            for(String name:lwjgl) {
                try {
                    Class.forName(name.replace('/','.'),false,loader);
                } catch(ClassNotFoundException | LinkageError | SecurityException problem) {
                    if(linkFailures++<64) output.println("Q14B LWJGL_LINK_FAIL "+name+" "+problem);
                }
            }
            output.println("Q14B LWJGL_LINK checked="+lwjgl.size()+" failed="+linkFailures);
            for(String name:lwjgl) if(loader.getResource(name+".class")==null) {
                if(absent++<64) output.println("Q14B LWJGL_MISSING "+name);
            }
            output.println("Q14B LWJGL_CLASSES referenced="+lwjgl.size()+" absent="+absent);
            int total=needed.size();
            needed.removeAll(provided);
            output.println("Q14B WINDOW_AUDIT classes="+classes+" skipped="+skipped+
                " required="+total+" missing="+needed.size());
            needed.stream().limit(96).forEach(name->output.println("Q14B WINDOW_MISSING "+name));
            if(skipped>0 || total==0 || !needed.isEmpty() || absent>0 || linkFailures>0)
                throw new IllegalStateException("Incomplete vanilla LWJGL or window bindings");
        } catch(IOException | ReflectiveOperationException | RuntimeException | LinkageError error) {
            output.println("Q14B WINDOW_AUDIT failed="+error);
            throw new IllegalStateException("Client binding audit failed",error);
        }
    }

    private static void scanMethods(DataInputStream in,java.util.Set<String> needed,java.util.Set<String> lwjgl,java.util.Set<String> refs) throws IOException {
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
        for(int i=1;i<count;i++) if(tags[i]==7) {
            String type=text[a[i]];
            if(type.startsWith("org/lwjgl/")) lwjgl.add(type);
            if(type.startsWith("[")) {
                int start=type.indexOf('L');
                if(start<0 || !type.endsWith(";")) continue;
                type=type.substring(start+1,type.length()-1);
            }
            if(refs.size()<65536) refs.add(type);
        }
        if(SDL || glfw) for(int i=1;i<count;i++) {
            if(tags[i]!=10) continue;
            String owner=text[a[a[i]]];
            if(SDL ? owner.startsWith("org/lwjgl/sdl/") && text[a[b[i]]].startsWith("SDL_") :
                    "org/lwjgl/glfw/GLFW".equals(owner))
                needed.add(owner+"#"+text[a[b[i]]]+text[b[b[i]]]);
        }
    }

    private static native void bindSync(Class<?> gl32);
    private static native int bridgeMask();
    private static native int render();
    private static native void runEntry(Class<?> main,String root,String assets,int javaMajor,String version,String assetIndex);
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
        log.println("Q14B CLOCK shared=true delta_ms="+Math.round((other-start)*1000));
    }

    // Bounded diagnostics for integrated-server startup. Never record arguments.
    private static java.lang.management.BufferPoolMXBean directPool() {
        try {
            for (var pool : java.lang.management.ManagementFactory.getPlatformMXBeans(
                    java.lang.management.BufferPoolMXBean.class))
                if ("direct".equals(pool.getName())) return pool;
        } catch (LinkageError | RuntimeException ignored) {}
        return null;
    }
    private static void observeWorld() {
        Thread monitor=new Thread(()->{
            try {
                var direct=directPool();
                int samples=0;
                long last=0, prior=System.nanoTime();
                int stalls=0;
                for(;;) {
                    Thread.sleep(3000);
                    long now=quartz.ios.NativeWindow.presentedFrames();
                    long tick=System.nanoTime(), gap=(tick-prior)/1_000_000;
                    prior=tick;
                    var vm=Runtime.getRuntime();
                    long committed=vm.totalMemory();
                    output.println("Q14B HEAP frame="+now+" epoch_ms="+System.currentTimeMillis()+" sample_ms="+gap+" used_MiB="+((committed-vm.freeMemory())>>20)
                        +" committed_MiB="+(committed>>20)+" max_MiB="+(vm.maxMemory()>>20)
                        +" direct_MiB="+(direct==null?-1:direct.getMemoryUsed()>>20));
                    stalls=now>0 && now==last ? stalls+1 : 0;
                    last=now;
                    boolean stalled=gap>6000 || stalls==2 || stalls==5 || stalls==10;
                    if(stalled) output.println("Q14B STALL frames="+now+" polls="+stalls+" time="+System.currentTimeMillis());
                    if(!stalled) continue;
                    var threads=Thread.getAllStackTraces();
                    samples++;
                    for(var entry:threads.entrySet()) {
                        var thread=entry.getKey();
                        String name=thread.getName();
                        if(!name.equals("Server thread") && !name.equals("Render thread") &&
                           !name.startsWith("Netty Local")) continue;
                        var stack=entry.getValue();
                        StringBuilder line=new StringBuilder("Q14B WORLD sample=").append(samples)
                            .append(" frames=").append(now).append(" time=").append(System.currentTimeMillis()).append(" thread=").append(name).append(" state=").append(thread.getState());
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
        File client=new File(root,CLIENT);
        var digest=java.security.MessageDigest.getInstance("SHA-1");
        try(var stream=new BufferedInputStream(new FileInputStream(client))) {
            byte[] buf=new byte[65536];
            for(int n;(n=stream.read(buf))!=-1;) digest.update(buf,0,n);
        }
        if(!java.util.HexFormat.of().formatHex(digest.digest()).equals(SHA1))
            throw new IOException("Client SHA-1 mismatch for "+VERSION);
        String docs=System.getProperty("quartz.documents");
        if(docs!=null) try(var report=new FileWriter(new File(docs,"quartz-dependencies.log"),true)) {
            report.write("CLIENT_SHA1 verified="+SHA1+"\n");
        } catch(IOException ignored) {}
        var main=Class.forName("net.minecraft.client.main.Main",false,loader);
        if(main.getClassLoader()!=loader || !client.getCanonicalFile().equals(
            new File(main.getProtectionDomain().getCodeSource().getLocation().toURI()).getCanonicalFile()))
            throw new IllegalStateException("unexpected client source");
        File game=new File(System.getProperty("quartz.gameDir"));
        if(!game.isDirectory() && !game.mkdirs()) throw new IOException("game directory");
        Thread.currentThread().setContextClassLoader(loader);
        // Official client mappings: Minecraft.ON_OSX (legacy), MacosUtil.IS_MACOS (modern).
        String platform=RELEASE26?"com.mojang.blaze3d.platform.MacosUtil":MODERN?"fye":"enn";
        // LWJGL and the JVM retain the platform they detected at startup.
        var desktop=Class.forName(platform,false,loader);
        if(desktop.getClassLoader()!=loader ||
           !main.getProtectionDomain().getCodeSource().equals(desktop.getProtectionDomain().getCodeSource()))
            throw new IllegalStateException("client platform class source mismatch");
        String original=System.setProperty("os.name","iOS");
        try {
            Class.forName(platform,true,loader);
        } finally {
            if(original==null) System.clearProperty("os.name");
            else System.setProperty("os.name",original);
        }
        var flag=desktop.getDeclaredField(RELEASE26?"IS_MACOS":"a");
        flag.setAccessible(true);
        boolean cocoa=flag.getBoolean(null);
        output.println("Q14B CLIENT_PLATFORM appkit="+cocoa+" restored="+
            java.util.Objects.equals(original,System.getProperty("os.name")));
        if(cocoa) throw new IllegalStateException("unexpected AppKit window route");
        observeWorld();
        output.println("Q14B MC_MAIN_BEGIN vanilla="+VERSION+" profile=quartz");
        runEntry(main,game.getAbsolutePath(),new File(root,"assets").getAbsolutePath(),RELEASE26?25:MODERN?21:17,VERSION,System.getProperty("quartz.assetIndex"));
        output.println("Q14B MC_MAIN_RETURN");
    }
    // Keep desktop dependencies out of the live LWJGL loader. Never initialize Main here.
    private static void linkClient(String[] args,PrintWriter log,net.kdt.pojavlaunch.PojavClassLoader loader) {
        if(args.length<=9) return;
        File client=new File(args[8],CLIENT);
        if(!client.isFile() || args.length<=9) return;
        try {
            java.net.URL[] urls=new java.net.URL[args.length-8];
            urls[0]=client.toURI().toURL();
            for(int i=9;i<args.length;i++) urls[i-8]=new File(args[i]).toURI().toURL();
            log.println("Q14B CLASSPATH portable="+(urls.length-1));
            for(var url:urls) loader.addURL(url);
            {
                boolean same=Class.forName("org.lwjgl.glfw.GLFW",false,loader).getClassLoader()==loader;
                log.println("Q14B UNIFIED_LOADER glfw="+same);
                Class<?> main=Class.forName("net.minecraft.client.main.Main",false,loader);
                var method=main.getMethod("main",String[].class);
                boolean valid=main.getClassLoader()==loader && method.getReturnType()==void.class
                    && java.lang.reflect.Modifier.isStatic(method.getModifiers());
                log.println("Q14B ENTRY linked="+valid+" initialized=false");
                for(String name:new String[]{"com.mojang.brigadier.CommandDispatcher",
                        "com.google.gson.Gson","org.joml.Matrix4f","org.slf4j.Logger"}) {
                    try {
                        Class.forName(name,false,loader);
                        log.println("Q14B DEP "+name+" OK");
                    } catch(ClassNotFoundException | LinkageError problem) {
                        log.println("Q14B DEP "+name+" "+problem);
                    }
                }
            }
        } catch(IOException | ReflectiveOperationException | LinkageError | RuntimeException failure) {
            log.println("Q14B ENTRY failed="+failure);
        }
    }

    private static void inspectClient(File dir,PrintWriter log) {
        File client=new File(dir,CLIENT);
        if (!client.isFile()) { log.println("Q14B CLIENT missing"); return; }
        try (ZipFile zip=new ZipFile(client)) {
            var entry=zip.getEntry("net/minecraft/client/main/Main.class");
            if(entry==null) { log.println("Q14B CLIENT main_missing"); return; }
            try(DataInputStream in=new DataInputStream(zip.getInputStream(entry))) {
                if(in.readInt()!=0xcafebabe) throw new IOException("class header");
                in.readUnsignedShort();
                int major=in.readUnsignedShort();
                log.println("Q14B CLIENT main=true major="+major+" compatible="+(major>=45 && major<=Runtime.version().feature()+44));
            }
        } catch(IOException failure) {
            log.println("Q14B CLIENT unreadable="+failure.getClass().getSimpleName());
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
                if(SHA1==null) throw new IOException("Unsupported client");
                if(RELEASE26 && Runtime.version().feature()!=25) throw new IOException("26.x requires Java 25");
                if(MODERN && Runtime.version().feature()!=21) throw new IOException("1.21.11 requires Java 21");
                int expected=Integer.getInteger("quartz.expectedJava",Runtime.version().feature());
                if (Runtime.version().feature()!=expected) throw new IllegalStateException("Java version mismatch");
                if(System.getProperty("quartz.expectedJava")!=null) {
                    File selected=new File(System.getenv("JAVA_HOME"));
                    boolean same=selected.getCanonicalFile().equals(new File(System.getProperty("java.home")).getCanonicalFile());
                    log.println("Q14B RUNTIME feature="+expected+" home_matches="+same);
                    if(!same) throw new IllegalStateException("Java home mismatch");
                }
                try (ZipFile jar = new ZipFile(args[1])) {
                    if (jar.getEntry("quartz/ios/runtime/QuartzProbe.class") == null) throw new IOException("classpath");
                }
                if(args.length>8) { inspectClient(new File(args[8]),log); }
                Thread worker = new Thread(() -> log.println("Q5 JAVA_THREAD_OK"));
                worker.start();
                worker.join();
                log.println("Q5 JAVA_ZIP_OK JNI_LOAD_BEGIN");
                System.setProperty("quartz.window.library",new File(args[2]).getAbsolutePath());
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
                    if (result == 1) log.println("Q14B GAME_RETURN_AFTER_SWAP");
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
