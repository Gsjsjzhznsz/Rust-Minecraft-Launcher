    // 26.2 preloads the native provider before the render thread creates the window.
    private static class Bridge {
        static final org.lwjgl.system.SharedLibrary lib=org.lwjgl.system.Library.loadNative(
            GLFW.class,"org.lwjgl.glfw",System.getProperty("quartz.window.library"));
    }
    public static org.lwjgl.system.SharedLibrary getLibrary(){ return Bridge.lib; }
    public static boolean glfwPlatformSupported(int platform){ return platform==glfwGetPlatform(); }
    public static void glfwInitHint(int hint,int value){
        if(hint==0x50003 && value!=0x60000 && !glfwPlatformSupported(value)) report(0x10004);
    }
    public static boolean glfwRawMouseMotionSupported(){ return false; }
    public static String glfwGetMonitorName(long id){ return id==glfwGetPrimaryMonitor()?"UIKit":null; }
    public static void glfwShowWindow(long id){
        require(id);
        if(focus!=null) focus.invoke(id,true);
    }
    private static GLFWCharCallbackI committed;
    private static GLFWIMEStatusCallbackI imeStatus;
    private static GLFWPreeditCallbackI preedit;
    private static int ime,cursorMode=0x34001;
    public static GLFWCharCallback glfwSetCharCallback(long id,GLFWCharCallbackI cb){
        require(id);var old=committed;committed=cb;
        return old==null?null:GLFWCharCallback.create(old);
    }
    public static GLFWIMEStatusCallback glfwSetIMEStatusCallback(long id,GLFWIMEStatusCallbackI cb){
        require(id);var old=imeStatus;imeStatus=cb;
        return old==null?null:GLFWIMEStatusCallback.create(old);
    }
    public static GLFWPreeditCallback glfwSetPreeditCallback(long id,GLFWPreeditCallbackI cb){
        require(id);var old=preedit;preedit=cb;
        return old==null?null:GLFWPreeditCallback.create(old);
    }
    // UIKit owns composition and candidate positioning. Only committed scalars enter Minecraft.
    public static void glfwSetPreeditCursorRectangle(long id,int x,int y,int w,int h){ require(id); }
    public static int glfwGetInputMode(long id,int mode){
        require(id);
        return mode==0x33001?cursorMode:mode==0x33007?ime:0;
    }
    private static boolean input341(long id,int mode,int value){
        if(mode==0x33001) cursorMode=value;
        if(mode!=0x33007) return false;
        if(ime!=value){ ime=value; if(imeStatus!=null) imeStatus.invoke(id); }
        return true;
    }
    static void releaseWindowCallbacks(long id){
        require(id);
        committed=null; imeStatus=null; preedit=null;
        enter=null; cursor=null; button=null; windowSize=null; closeCallback=null;
        iconifyCallback=null; moved=null; dropped=null; bufferSize=null; keys=null;
        chars=null; scroll=null; focus=null;
    }
