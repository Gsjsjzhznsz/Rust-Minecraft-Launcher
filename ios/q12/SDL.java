package org.lwjgl.sdl;

import java.nio.ByteBuffer;
import org.lwjgl.system.Library;
import org.lwjgl.system.SharedLibrary;
import org.lwjgl.system.MemoryUtil;

// The 26.3 class path alone replaces the SDL library provider. Resolve once
// per LWJGL Functions table, without intercepting other libraries or loaders.
public final class SDL {
    private SDL() {}
    private static native long resolve(long symbol, long original, long handle);
    private static final SharedLibrary real = Library.loadNative(SDL.class,
        "org.lwjgl.sdl", System.getProperty("org.lwjgl.sdl.libname"), true);
    private static final SharedLibrary bridge = new SharedLibrary.Delegate(real) {
        @Override public long getFunctionAddress(ByteBuffer name) {
            return resolve(MemoryUtil.memAddress(name), real.getFunctionAddress(name), real.address());
        }
    };
    public static SharedLibrary getLibrary() { return bridge; }
}
