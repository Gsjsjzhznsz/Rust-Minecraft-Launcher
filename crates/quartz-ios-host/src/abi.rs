use thiserror::Error;

#[derive(Debug, Error)]
pub enum HostError {
    #[error("invalid launch spec: {0}")]
    InvalidSpec(String),
    #[error("libjli: {0}")]
    Jli(String),
    #[error("abi: {0}")]
    Abi(String),
    #[error("renderer: {0}")]
    Renderer(String),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
}

/// Symbols the Prisma/Amethyst GLFW overlay resolves with
/// `apiGetFunctionAddress` / `dlsym(RTLD_DEFAULT)`. Missing one is fatal.
pub const POJAV_SYMBOLS: &[&str] = &[
    "pojavInit",
    "pojavCreateContext",
    "pojavGetCurrentContext",
    "pojavMakeCurrent",
    "pojavTerminate",
    "pojavSetWindowHint",
    "pojavSwapBuffers",
    "pojavSwapInterval",
    "pojavPumpEvents",
    "pojavRewindEvents",
    "pojavStartPumping",
    "pojavStopPumping",
];

/// JNI natives declared by Prisma's patched `org.lwjgl.glfw.GLFW`.
pub const GLFW_JNI_SYMBOLS: &[&str] = &[
    "Java_org_lwjgl_glfw_GLFW_nglfwSetCharCallback",
    "Java_org_lwjgl_glfw_GLFW_nglfwSetCharModsCallback",
    "Java_org_lwjgl_glfw_GLFW_nglfwSetCursorEnterCallback",
    "Java_org_lwjgl_glfw_GLFW_nglfwSetCursorPosCallback",
    "Java_org_lwjgl_glfw_GLFW_nglfwSetFramebufferSizeCallback",
    "Java_org_lwjgl_glfw_GLFW_nglfwSetKeyCallback",
    "Java_org_lwjgl_glfw_GLFW_nglfwSetMouseButtonCallback",
    "Java_org_lwjgl_glfw_GLFW_nglfwSetScrollCallback",
    "Java_org_lwjgl_glfw_GLFW_nglfwSetWindowSizeCallback",
    "Java_org_lwjgl_glfw_GLFW_nglfwSetShowingWindow",
    "Java_org_lwjgl_glfw_GLFW_nglfwGetCursorPos",
    "Java_org_lwjgl_glfw_GLFW_nglfwGetCursorPosA",
    "Java_org_lwjgl_glfw_GLFW_glfwSetCursorPos",
];

pub const CALLBACK_BRIDGE_JNI_SYMBOLS: &[&str] = &[
    "Java_org_lwjgl_glfw_CallbackBridge_nativeClipboard",
    "Java_org_lwjgl_glfw_CallbackBridge_nativeSetGrabbing",
    "Java_org_lwjgl_glfw_CallbackBridge_nativeSetModifiers",
];

pub fn required_symbols() -> impl Iterator<Item = &'static str> {
    POJAV_SYMBOLS
        .iter()
        .chain(GLFW_JNI_SYMBOLS.iter())
        .chain(CALLBACK_BRIDGE_JNI_SYMBOLS.iter())
        .copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn required_symbols_are_unique() {
        let mut seen = std::collections::HashSet::new();
        for s in required_symbols() {
            assert!(seen.insert(s), "duplicate ABI symbol: {s}");
            assert!(!s.is_empty());
        }
        assert!(seen.contains("pojavRewindEvents"));
        assert!(seen.contains("Java_org_lwjgl_glfw_GLFW_nglfwSetKeyCallback"));
    }
}
