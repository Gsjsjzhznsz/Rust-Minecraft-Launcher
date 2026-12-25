package org.lwjgl.glfw;

// The UIKit bridge stores Java callbacks directly. There are no native
// GLFW function slots or allocated libffi trampolines to release.
public final class Callbacks {
    private Callbacks() {}
    public static void glfwFreeCallbacks(long window){ GLFW.releaseWindowCallbacks(window); }
}
