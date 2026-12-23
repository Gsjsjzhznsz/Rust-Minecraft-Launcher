import java.net.URL;
import java.net.URLClassLoader;
import java.nio.file.Path;
import quartz.ios.NativeWindow;

// The host owns the JNI library. Game libraries live below it, as on device.
public class SDLLink {
    public static void main(String[] args) throws Exception {
        System.load(args[0]);
        if (NativeWindow.presentedFrames()!=0) throw new AssertionError("initial frame");
        if (NativeWindow.resolveSDL(0, 42, 0) != 42) throw new AssertionError("SDL JNI");
        URL[] urls = new URL[args.length-1];
        for(int i=1;i<args.length;i++) urls[i-1]=Path.of(args[i]).toUri().toURL();
        try(var loader=new URLClassLoader(urls, SDLLink.class.getClassLoader())) {
            var callback=loader.loadClass("org.lwjgl.sdl.SDL_LogOutputFunction");
            var iface=loader.loadClass("org.lwjgl.sdl.SDL_LogOutputFunctionI");
            var target=java.lang.reflect.Proxy.newProxyInstance(loader,new Class<?>[]{iface},
                (obj,method,params)->java.lang.reflect.InvocationHandler.invokeDefault(obj,method,params));
            try(var instance=(AutoCloseable)callback.getMethod("create",iface).invoke(null,target)) {
                if((long)callback.getMethod("address").invoke(instance)==0) throw new AssertionError();
            }
        }
        System.out.println("SDL callback allocation and host JNI OK");
    }
}
