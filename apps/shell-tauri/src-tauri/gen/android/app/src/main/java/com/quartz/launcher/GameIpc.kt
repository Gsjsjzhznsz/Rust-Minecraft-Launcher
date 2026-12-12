package com.quartz.launcher

import android.os.Bundle
import android.os.Message
import android.view.Surface

/**
 * 主进程 -> :game 进程的表面/输入转发通道（v0.1.7 崩溃隔离）。
 *
 * - 游戏未连接时缓存 Surface（连接后补发）；输入事件直接丢弃（游戏未运行）；
 * - 主进程内不再直调 QuartzBridge native（桥只在 :game 进程加载），
 *   一切经 Messenger IPC 转发。
 */
object GameIpc {

    /** 连接前收到的 Surface（GameView.onSurfaceTextureAvailable 先于服务连接时暂存）。 */
    private var pendingSurface: Surface? = null

    /** 最近一次有效 Surface/尺寸（v0.2.9 渲染层失败重试：GameView 不重建，
     *  新 :game 进程连接时用它补发 —— 否则新进程永远等不到窗口而挂死）。 */
    private var latestSurface: Surface? = null
    private var latestSize: IntArray? = null

    /** 服务已连接（onServiceConnected）：记录 messenger，补发 MSG_INIT 与暂存 Surface。 */
    fun connected(messenger: android.os.Messenger) {
        GameService.serviceMessenger = messenger
        // MSG_INIT：启动规格 + 主进程回信通道
        val spec = GameHost.pendingSpec
        if (spec != null) {
            val m = Message.obtain(null, GameService.MSG_INIT)
            val b = Bundle()
            b.putString("spec", spec)
            m.data = b
            m.replyTo = GameHost.messenger
            trySend(m)
            GameHost.pendingSpec = null
        }
        pendingSurface?.let { s ->
            pendingSurface = null
            sendSurface(s)
        }
        // v0.2.9 重试会话：GameView 未重建（无 surfaceCreated 回调），
        // 用最近有效 Surface/尺寸补发，新 :game 进程才能挂上窗口。
        val s = latestSurface
        if (pendingSurface == null && s != null && s.isValid) {
            sendSurface(s)
            latestSize?.let { (w, h) -> size(w, h) }
        }
    }

    /** 服务断开（binder death / unbind）。 */
    fun disconnected() {
        GameService.serviceMessenger = null
    }

    /** Surface 创建（GameView.onSurfaceTextureAvailable）。 */
    fun sendSurface(s: Surface) {
        android.util.Log.i("QuartzGame", "sendSurface: valid=${s.isValid} messenger=${GameService.serviceMessenger != null}")
        if (s.isValid) latestSurface = s
        if (GameService.serviceMessenger == null) {
            pendingSurface = s
            return
        }
        val m = Message.obtain(null, GameService.MSG_SURFACE)
        val b = Bundle()
        b.putParcelable("surface", s)
        m.data = b
        trySend(m)
    }

    /** Surface 销毁（GameView.onSurfaceTextureDestroyed）。 */
    fun releaseSurface() {
        android.util.Log.i("QuartzGame", "releaseSurface（主进程 surfaceDestroyed）")
        pendingSurface = null
        trySend(Message.obtain(null, GameService.MSG_RELEASE_SURFACE))
    }

    // ------------------------------------------------------------------
    // v0.2.45 SDL 直连模式（仅 :game 进程，GameSdlActivity.onCreate 置位）：
    // GameControls 挂在 GameSdlActivity 窗口内，输入绕过 Messenger（本进程
    // self-loop 无意义）直调 SDL native —— onNativeKeyDown/onNativeMouse 等
    // 是 libSDL3.so 注册的 JNI 静态方法，经官方 SDL Android 后端转 SDL 事件。
    // GLFW 键码语义保留（GameControls 侧零改动），SDL 模式反查 Android 键码。
    // ------------------------------------------------------------------

    /** SDL 直连开关（进程隔离：主进程恒 false，走原 IPC 通道）。 */
    @JvmStatic
    var sdlDirect: Boolean = false

    // ------------------------------------------------------------------
    // v0.2.78 Sunrise 直连模式（仅 :game 进程，GameSunriseActivity.onCreate
    // 置位）：GameControls 挂在 GameSunriseActivity 窗口内，输入绕过
    // Messenger 直调 libsunrise_native.so 的 JNI 层（Java_com_quartz_launcher_GameSunriseActivity_*
    // → sunrise_embed_* C ABI，crates/sunrise-native/src/host_jni.rs）。
    // 虚拟按键经 GlfwKeys.toSunriseName 转引擎全名键（key.keyboard.*）——
    // 引擎 control::key_code KEYS 表只认全名。优先级高于 sdlDirect（两
    // Activity 不同时置位，防御性 else-if）。
    // ------------------------------------------------------------------

    /** Sunrise 直连开关（进程隔离：主进程恒 false，走原 IPC 通道）。 */
    @JvmStatic
    var sunriseDirect: Boolean = false

    /** 最近虚拟光标位置（SDL onNativeMouse 需要坐标）。 */
    private var lastCursorX: Float = 0f
    private var lastCursorY: Float = 0f

    /** Sunrise 直连：主指针按下状态（mouse(0,1) 置位 / mouse(0,0) 清零
     *  —— 按下期间 cursor 移动直转 touch MOVED，菜单拖动指针跟手）。 */
    private var sunrisePointerDown: Boolean = false

    fun cursor(x: Float, y: Float) {
        if (sunriseDirect) {
            lastCursorX = x
            lastCursorY = y
            // 按下期间 → touch MOVED（sunrise-embed PointerRouter 主指针
            // 语义：拖动即移动指针，菜单拖选/列表滚动跟手）。
            if (sunrisePointerDown) {
                GameSunriseActivity.nativeTouchJNI(x, y, 1 /* PHASE_MOVED */, 0L)
            }
            return
        }
        if (sdlDirect) {
            lastCursorX = x
            lastCursorY = y
            // ACTION_MOVE = 2；button 0 = 无键移动
            org.libsdl.app.SDLActivity.onNativeMouse(0, 2, x, y, false)
            return
        }
        input(GameService.IN_CURSOR) { putFloat("x", x); putFloat("y", y) }
    }

    fun mouse(button: Int, action: Int, mods: Int) {
        if (sunriseDirect) {
            val pressed = if (action == 1) 1 else 0
            if (button == 0) {
                // 左键 → 主指针 touch 相位（BEGAN/ENDED 自带坐标点击语义
                // —— PointerRouter：BEGAN=pointer_move+左键 down）。
                sunrisePointerDown = pressed == 1
                GameSunriseActivity.nativeTouchJNI(
                    lastCursorX, lastCursorY,
                    if (pressed == 1) 0 else 2, // BEGAN / ENDED
                    0L
                )
            } else {
                // 右/中键 → 独立 mouse 通道（GLFW 口径按钮直转）。
                GameSunriseActivity.nativeMouseJNI(button, pressed)
            }
            return
        }
        if (sdlDirect) {
            // GLFW PRESS=1/RELEASE=0 → Android ACTION_DOWN=0/ACTION_UP=1（反转）
            val sdlAction = if (action == 1) 0 else 1
            org.libsdl.app.SDLActivity.onNativeMouse(button, sdlAction, lastCursorX, lastCursorY, false)
            return
        }
        input(GameService.IN_MOUSE) { putInt("b", button); putInt("a", action); putInt("m", mods) }
    }

    fun key(k: Int, scancode: Int, action: Int, mods: Int) {
        if (sunriseDirect) {
            val name = GlfwKeys.toSunriseName(k)
            if (name != null) {
                GameSunriseActivity.nativeKeyJNI(name, if (action == 1) 1 else 0)
            }
            return
        }
        if (sdlDirect) {
            val ak = GlfwKeys.androidFromGlfw(k)
            if (ak != 0) {
                if (action == 1) org.libsdl.app.SDLActivity.onNativeKeyDown(ak)
                else if (action == 0) org.libsdl.app.SDLActivity.onNativeKeyUp(ak)
            }
            return
        }
        input(GameService.IN_KEY) { putInt("k", k); putInt("s", scancode); putInt("a", action); putInt("m", mods) }
    }

    fun char(codepoint: Int, mods: Int) {
        if (sunriseDirect) {
            // TODO(v0.2.79)：sunrise-embed 尚无字符注入 ABI（winit 键事件才
            // 带字符）—— 聊天/命令输入后置；方向/动作/菜单键已全通。
            return
        }
        if (sdlDirect) {
            // 官方 IME 通道同款：逐字符合成 scancode + text（SDLInputConnection
            // 是 package-private，经同包公开门面 SDLQuartzHooks 转发）
            if (codepoint in 1..0x10FFFF) {
                org.libsdl.app.SDLQuartzHooks.sendChar(codepoint.toChar())
            }
            return
        }
        input(GameService.IN_CHAR) { putInt("cp", codepoint); putInt("m", mods) }
    }

    fun scroll(dx: Double, dy: Double) {
        if (sunriseDirect) {
            // Java 侧 dy 正=向上（GLFW 口径），sunrise steps 正=向上，同向直传；
            // 坐标用最近光标位置（引擎只用于命中测试，菜单里滚动列表足够）。
            GameSunriseActivity.nativeScrollJNI(lastCursorX, lastCursorY, dy.toFloat())
            return
        }
        if (sdlDirect) {
            // SDLControllerManager.onGenericMotion ACTION_SCROLL 同款：
            // onNativeMouse(buttonState, ACTION_SCROLL(8), hscroll, vscroll, false)
            org.libsdl.app.SDLActivity.onNativeMouse(0, 8, dx.toFloat(), dy.toFloat(), false)
            return
        }
        input(GameService.IN_SCROLL) { putDouble("dx", dx); putDouble("dy", dy) }
    }

    /** 停止游戏：SDL 直连（:game 进程）= 进程自杀（binder death 回主进程恢复
     *  UI，GameService MSG_STOP 同语义）；主进程 = 原 stopGameService。 */
    fun stopGame() {
        if (sunriseDirect) {
            // 引擎停机（关单保存 10s 上界）+ finish 宿主 Activity（回启动器）；
            // 不 killProcess —— :game 进程与 Java 版 SDL 宿主共享。
            GameSunriseActivity.requestFinish()
            return
        }
        if (sdlDirect) {
            android.os.Process.killProcess(android.os.Process.myPid())
            return
        }
        MainActivity.stopGameServiceStatic()
    }

    fun size(w: Int, h: Int) {
        if (sunriseDirect) {
            GameSunriseActivity.nativeResizeJNI(w, h)
            return
        }
        latestSize = intArrayOf(w, h)
        if (GameService.serviceMessenger == null) return
        val m = Message.obtain(null, GameService.MSG_SIZE)
        val b = Bundle()
        b.putInt("w", w)
        b.putInt("h", h)
        m.data = b
        trySend(m)
    }

    private inline fun input(type: Int, fill: Bundle.() -> Unit) {
        if (GameService.serviceMessenger == null) return
        val m = Message.obtain(null, GameService.MSG_INPUT)
        val b = Bundle()
        b.putInt("t", type)
        b.fill()
        m.data = b
        trySend(m)
    }

    private fun trySend(m: Message) {
        val ms = GameService.serviceMessenger
        if (ms == null) {
            return
        }
        try {
            ms.send(m)
        } catch (_: Throwable) {
        }
    }
}
