package org.libsdl.app;

/**
 * Quartz 宿主钩子（v0.2.45）—— SDLInputConnection 是 package-private 类，
 * 外部包（com.quartz.launcher.GameIpc 的 SDL 直连输入分支）无法直接调它的
 * public static native 方法；本公开门面在同一包内转发，语义与官方 IME
 * commitText 通道（SDLInputConnection.updateText）完全一致：逐字符合成
 * scancode + text 注入 SDL 键盘事件流。
 */
public final class SDLQuartzHooks {
    private SDLQuartzHooks() {
    }

    /** 单字符注入（GameIpc.char 的 SDL 直连分支）。 */
    public static void sendChar(char c) {
        SDLInputConnection.nativeGenerateScancodeForUnichar(c);
    }
}
