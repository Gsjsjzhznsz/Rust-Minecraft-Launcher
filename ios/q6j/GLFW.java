package org.lwjgl.glfw;

import java.nio.IntBuffer;
import quartz.ios.NativeWindow;

// Quartz single-window adapter. UIKit owns the view and the lifetime of its EGL surface.
// No secondary or shared contexts. Window coordinates use framebuffer pixels.
public final class GLFW {
    private GLFW() {}
    private static long window;
    private static Thread owner;
    private static GLFWCursorEnterCallbackI enter;
    private static GLFWCursorPosCallbackI cursor;
    private static GLFWMouseButtonCallbackI button;
    private static GLFWWindowSizeCallbackI windowSize;
    // The primary screen and origin are fixed for the lifetime of this surface.
    private static GLFWMonitorCallbackI monitorsChanged;
    private static GLFWWindowPosCallbackI moved;
    private static GLFWDropCallbackI dropped;
    public static GLFWMonitorCallback glfwSetMonitorCallback(GLFWMonitorCallbackI cb) {
        var previous=monitorsChanged;
        monitorsChanged=cb;
        return previous==null ? null : GLFWMonitorCallback.create(previous);
    }
    public static GLFWWindowPosCallback glfwSetWindowPosCallback(long id,GLFWWindowPosCallbackI cb) {
        require(id);
        var previous=moved;
        moved=cb;
        return previous==null ? null : GLFWWindowPosCallback.create(previous);
    }
    public static GLFWDropCallback glfwSetDropCallback(long id,GLFWDropCallbackI cb) {
        require(id);
        var previous=dropped;
        dropped=cb;
        return previous==null ? null : GLFWDropCallback.create(previous);
    }
    public static void glfwSetWindowIcon(long id,GLFWImage.Buffer images) {
        require(id);
        System.err.println("Q10F UIKit uses the installed application icon");
    }
    private static GLFWFramebufferSizeCallbackI bufferSize;
    private static java.nio.ByteBuffer mode;
    private static org.lwjgl.PointerBuffer displays;
    private static volatile GLFWErrorCallbackI errors;
    private static void report(int code) {
        long address=NativeWindow.error(code);
        var handler=errors;
        if(handler!=null) handler.invoke(code,address);
    }
    public static int glfwGetError(org.lwjgl.PointerBuffer description) {
        if(description!=null) description.put(description.position(),NativeWindow.error(0));
        return NativeWindow.consumeError();
    }
    public static GLFWErrorCallback glfwSetErrorCallback(GLFWErrorCallbackI callback) {
        var old=errors;
        errors=callback;
        return old==null ? null : GLFWErrorCallback.create(old);
    }
    public static void glfwSetWindowTitle(long id,CharSequence title) {
        require(id);
        NativeWindow.title(id,title.toString());
    }
    public static void glfwSetWindowMonitor(long id,long monitor,int x,int y,int width,int height,int refresh) {
        require(id);
        if(monitor==-1 || NativeWindow.monitor(id,monitor,width,height)==-1) report(0x10004);
    }
    public static String glfwGetClipboardString(long id) {
        require(window);
        byte[] data=NativeWindow.clipboard(window,null);
        if(data==null) { report(0x10009); return null; }
        return new String(data,java.nio.charset.StandardCharsets.UTF_8);
    }
    public static void glfwSetClipboardString(long id,java.nio.ByteBuffer value) {
        require(window);
        byte[] data=new byte[value.remaining()];
        value.duplicate().get(data);
        if(NativeWindow.clipboard(window,data)==null) report(0x10009);
    }
    public static double glfwGetTime() { return NativeWindow.time(); }
    public static void glfwGetFramebufferSize(long id,int[] width,int[] height) {
        require(id);
        long size=NativeWindow.size(id);
        if(size==0) throw new IllegalStateException("invalid framebuffer");
        if(width!=null) width[0]=(int)(size>>>32);
        if(height!=null) height[0]=(int)size;
    }
    public static long glfwGetPrimaryMonitor() { return NativeWindow.display(); }
    public static org.lwjgl.PointerBuffer glfwGetMonitors() {
        long id=glfwGetPrimaryMonitor();
        if(id==0) return null;
        if(displays==null) displays=org.lwjgl.BufferUtils.createPointerBuffer(1);
        displays.put(0,id);
        return displays.duplicate();
    }
    public static long glfwGetWindowMonitor(long id) { require(id); return NativeWindow.monitor(id,-1,0,0); }
    private static void checkDisplay(long id) {
        if(id==0 || id!=glfwGetPrimaryMonitor()) throw new IllegalArgumentException("monitor");
    }
    public static void glfwGetMonitorPos(long id,int[] x,int[] y) {
        checkDisplay(id);
        if(x!=null) x[0]=0;
        if(y!=null) y[0]=0;
    }
    public static void glfwGetWindowPos(long id,int[] x,int[] y) {
        require(id);
        glfwGetMonitorPos(glfwGetPrimaryMonitor(),x,y);
    }
    // One UIKit presentation surface. LWJGL exposes the native video mode as a struct.
    private static java.nio.ByteBuffer modeBytes(long id) {
        checkDisplay(id);
        if(mode==null) mode=org.lwjgl.BufferUtils.createByteBuffer(GLFWVidMode.SIZEOF);
        long size=NativeWindow.size(NativeWindow.current());
        if(size==0) throw new IllegalStateException("display size");
        mode.putInt(GLFWVidMode.WIDTH,(int)(size>>>32));
        mode.putInt(GLFWVidMode.HEIGHT,(int)size);
        mode.putInt(GLFWVidMode.REDBITS,8);
        mode.putInt(GLFWVidMode.GREENBITS,8);
        mode.putInt(GLFWVidMode.BLUEBITS,8);
        mode.putInt(GLFWVidMode.REFRESHRATE,NativeWindow.refresh());
        return mode;
    }
    public static GLFWVidMode glfwGetVideoMode(long id) { return new GLFWVidMode(modeBytes(id)); }
    public static GLFWVidMode.Buffer glfwGetVideoModes(long id) { return new GLFWVidMode.Buffer(modeBytes(id)); }
    public static GLFWWindowSizeCallback glfwSetWindowSizeCallback(long id,GLFWWindowSizeCallbackI cb) {
        require(id);
        var old=windowSize;
        windowSize=cb;
        return old==null ? null : GLFWWindowSizeCallback.create(old);
    }
    public static GLFWFramebufferSizeCallback glfwSetFramebufferSizeCallback(long id,GLFWFramebufferSizeCallbackI cb) {
        require(id);
        var old=bufferSize;
        bufferSize=cb;
        return old==null ? null : GLFWFramebufferSizeCallback.create(old);
    }
    public static int received;
    public static final int GLFW_CONTEXT_VERSION_MAJOR=0x22002, GLFW_CONTEXT_VERSION_MINOR=0x22003,
        GLFW_OPENGL_PROFILE=0x22008, GLFW_OPENGL_CORE_PROFILE=0x32001;
    public static void glfwDefaultWindowHints() { NativeWindow.hint(0,0); }
    public static void glfwWindowHint(int hint,int value) {
        if(!NativeWindow.hint(hint,value)) report(0x10003);
    }
    public static boolean glfwInit() {
        if(owner!=null) return Thread.currentThread()==owner;
        if(NativeWindow.current()==0) return false;
        owner=Thread.currentThread();
        return true;
    }
    private static void require(long id) {
        if(owner!=Thread.currentThread() || id==0 || id!=window)
            throw new IllegalStateException("inactive GLFW window");
    }
    public static long glfwCreateWindow(int w,int h,CharSequence title,long monitor,long share) {
        if(owner!=Thread.currentThread() || window!=0) return 0;
        received=0;
        window=NativeWindow.open(w,h,monitor,share);
        if(window!=0) {
            glfwSetWindowMonitor(window,monitor,0,0,w,h,-1);
            glfwSetWindowTitle(window,title);
        } else report(0x10008);
        return window;
    }
    public static void glfwMakeContextCurrent(long id) {
        require(id==0 ? window : id);
        if(!NativeWindow.bind(id)) throw new IllegalStateException("eglMakeCurrent failed");
    }
    public static long glfwGetCurrentContext() { return NativeWindow.current(); }
    public static void glfwSwapInterval(int value) {
        require(window);
        if(!NativeWindow.interval(value)) throw new IllegalStateException("eglSwapInterval failed");
    }
    public static void glfwGetFramebufferSize(long id,IntBuffer width,IntBuffer height) {
        require(id);
        long size=NativeWindow.size(id);
        if(size==0) throw new IllegalStateException("eglQuerySurface failed");
        if(width!=null) width.put(width.position(),(int)(size>>>32));
        if(height!=null) height.put(height.position(),(int)size);
    }
    public static void glfwGetWindowSize(long id,IntBuffer width,IntBuffer height) {
        glfwGetFramebufferSize(id,width,height);
    }
    public static boolean glfwWindowShouldClose(long id) { require(id); return NativeWindow.closing(id,-1); }
    public static void glfwSetWindowShouldClose(long id,boolean flag) { require(id); NativeWindow.closing(id,flag?1:0); }
    public static int glfwGetMouseButton(long id,int key) {
        require(id);
        return key>=0 && key<3 ? (NativeWindow.mouse(id) >>> key) & 1 : 0;
    }
    public static GLFWMouseButtonCallback glfwSetMouseButtonCallback(long id,GLFWMouseButtonCallbackI cb) {
        require(id);
        GLFWMouseButtonCallbackI old=button;
        button=cb;
        return old==null ? null : GLFWMouseButtonCallback.create(old);
    }
    public static GLFWCursorPosCallback glfwSetCursorPosCallback(long id,GLFWCursorPosCallbackI cb) {
        require(id);
        GLFWCursorPosCallbackI old=cursor;
        cursor=cb;
        return old==null ? null : GLFWCursorPosCallback.create(old);
    }
    private static GLFWKeyCallbackI keys;
    public static GLFWKeyCallback glfwSetKeyCallback(long id,GLFWKeyCallbackI callback) {
        require(id);
        var old=keys;
        keys=callback;
        return old==null ? null : GLFWKeyCallback.create(old);
    }
    private static GLFWCharModsCallbackI chars;
    public static GLFWCharModsCallback glfwSetCharModsCallback(long id,GLFWCharModsCallbackI callback) {
        require(id);
        var old=chars;
        chars=callback;
        return old==null ? null : GLFWCharModsCallback.create(old);
    }
    private static GLFWScrollCallbackI scroll;
    public static GLFWScrollCallback glfwSetScrollCallback(long id,GLFWScrollCallbackI callback) {
        require(id);
        var old=scroll;
        scroll=callback;
        return old==null ? null : GLFWScrollCallback.create(old);
    }
    private static GLFWWindowFocusCallbackI focus;
    public static GLFWWindowFocusCallback glfwSetWindowFocusCallback(long id,GLFWWindowFocusCallbackI callback) {
        require(id);
        var old=focus;
        focus=callback;
        return old==null ? null : GLFWWindowFocusCallback.create(old);
    }
    public static int glfwGetKey(long id,int key) {
        require(id);
        return NativeWindow.key(id,key);
    }
    public static String glfwGetKeyName(int key,int scan) {
        int value=NativeWindow.label(key,scan);
        return value==0 ? null : Character.toString(value);
    }
    public static void glfwPollEvents() { pump(0); }
    public static void glfwWaitEventsTimeout(double seconds) {
        if(!Double.isFinite(seconds) || seconds<0) throw new IllegalArgumentException("timeout");
        pump(seconds);
    }
    private static void pump(double seconds) {
        require(window);
        int count=NativeWindow.pollEvents(window,GLFW.class,seconds);
        if(count<0) throw new IllegalStateException("poll failed");
        received+=count;
    }
    public static GLFWCursorEnterCallback glfwSetCursorEnterCallback(long id,GLFWCursorEnterCallbackI cb) {
        require(id);
        var old=enter;
        enter=cb;
        return old==null ? null : GLFWCursorEnterCallback.create(old);
    }
    public static void glfwSetCursorPos(long id,double x,double y) {
        require(id);
        if(!Double.isFinite(x) || !Double.isFinite(y) || !NativeWindow.position(id,x,y))
            throw new IllegalArgumentException("cursor position");
        if(cursor!=null) cursor.invoke(id,x,y);
    }
    public static void glfwSetInputMode(long id,int mode,int value) {
        require(id);
        if(!NativeWindow.inputMode(id,mode,value)) report(0x10003);
    }
    // Vanilla 1.20.1 client mappings. Only the focused EditBox owns a preview.
    // Avoid responder callbacks (chat suggestions, server requests) until commit.
    private static final class Composition {
        static final StringBuilder pending=new StringBuilder();
        static Object owner;
        static String original,preview;
        static int cursor,selection;
        static java.lang.reflect.Field value,highlight,limit,screen;
        static java.lang.reflect.Method instance,focused,position,setCursor,setHighlight;
        static Class<?> box;
        static boolean disabled;

        static void bind() throws ReflectiveOperationException {
            var loader=Thread.currentThread().getContextClassLoader();
            var client=loader.loadClass("enn");
            instance=client.getMethod("N");
            screen=client.getField("z");
            focused=loader.loadClass("eqs").getMethod("t");
            box=loader.loadClass("epr");
            value=box.getDeclaredField("k");
            highlight=box.getDeclaredField("C");
            limit=box.getDeclaredField("l");
            for(var f:new java.lang.reflect.Field[]{value,highlight,limit}) f.setAccessible(true);
            position=box.getMethod("v");
            setCursor=box.getMethod("l",int.class);
            setHighlight=box.getMethod("p",int.class);
        }
        static void clear() throws ReflectiveOperationException {
            if(owner!=null && value.get(owner)==preview) {
                value.set(owner,original);
                setCursor.invoke(owner,cursor);
                setHighlight.invoke(owner,selection);
            }
            owner=null;
            original=preview=null;
        }
        static void update(String text) {
            if(disabled) return;
            try {
                clear();
                if(text.isEmpty()) return;
                if(box==null) bind();
                Object view=screen.get(instance.invoke(null));
                if(view==null) return;
                Object target=focused.invoke(view);
                if(!box.isInstance(target)) return;
                String base=(String)value.get(target);
                cursor=(int)position.invoke(target);
                selection=highlight.getInt(target);
                int left=Math.min(cursor,selection),right=Math.max(cursor,selection);
                if(base.length()-right+left+text.length()>limit.getInt(target)) return;
                original=base;
                preview=base.substring(0,left)+text+base.substring(right);
                owner=target;
                value.set(owner,preview);
                setCursor.invoke(owner,left+text.length());
                setHighlight.invoke(owner,left+text.length());
            } catch(ReflectiveOperationException | RuntimeException failure) {
                try { clear(); } catch(Exception ignored) {}
                disabled=true;
                System.err.println("Q10F IME commit-only "+failure.getClass().getSimpleName());
            }
        }
    }
    private static void dispatch(int kind,double a,double b) {
        if(kind==11) {
            if(b==0) Composition.pending.append((char)a);
            else {
                Composition.update(Composition.pending.toString());
                Composition.pending.setLength(0);
            }
            return;
        }
        if((kind==1 || kind==4 || kind==5 || kind==7) && Composition.owner!=null)
            Composition.update("");

        if(kind==4 && keys!=null) keys.invoke(window,NativeWindow.translate((int)a),(int)a,(int)b&255,(int)b>>>8);
        if(kind==5 && chars!=null) chars.invoke(window,(int)a,(int)b);
        if(kind==6 && scroll!=null) scroll.invoke(window,a,b);
        if(kind==7 && focus!=null) focus.invoke(window,a!=0);
        if(kind==3 && enter!=null) enter.invoke(window,a!=0);
        if(kind==2) {
            if(windowSize!=null) windowSize.invoke(window,(int)a,(int)b);
            if(bufferSize!=null) bufferSize.invoke(window,(int)a,(int)b);
        }
        if(kind==0 && cursor!=null) cursor.invoke(window,a,b);
        if(kind==1 && button!=null) button.invoke(window,(int)b,(int)a,0);
    }
    public static void glfwSwapBuffers(long id) {
        require(id);
        if(!NativeWindow.swapBuffers(id)) throw new IllegalStateException("present failed");
        NativeWindow.frames++;
    }
    public static void glfwDestroyWindow(long id) {
        require(id);
        int mask=NativeWindow.mouse(id);
        if(button!=null) for(int i=0;i<3;i++) if((mask&(1<<i))!=0) button.invoke(id,i,0,0);
        NativeWindow.destroy(id);
        windowSize=null; bufferSize=null; moved=null; dropped=null;
        keys=null; chars=null; scroll=null; focus=null; enter=null; cursor=null; button=null; window=0;
    }
    public static void glfwTerminate() {
        if(window!=0) glfwDestroyWindow(window);
        mode=null; displays=null; monitorsChanged=null; owner=null;
    }
}
