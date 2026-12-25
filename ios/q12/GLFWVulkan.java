package org.lwjgl.glfw;

// The Quartz EGL window exposes OpenGL only. Avoid probing desktop GLFW
// function pointers during Minecraft's automatic backend discovery.
public final class GLFWVulkan {
    private GLFWVulkan() {}
    public static boolean glfwVulkanSupported() { return false; }
}
