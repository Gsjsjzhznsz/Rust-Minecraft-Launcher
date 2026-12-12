package com.quartz.launcher

import android.app.Activity
import android.os.Bundle
import android.view.Surface
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.view.ViewGroup
import android.view.WindowManager

/**
 * :game 进程 Sunrise 引擎宿主（v0.2.78 宿主复用，用户裁定四步路线第二步：
 * 「Android 上 Sunrise 从独立 NativeActivity 改走 :game 宿主 Activity，
 * 虚拟按键/虚拟鼠标控件系统原样复用」）。
 *
 * 架构（GameSdlActivity 同款语义，无 SDL）：
 * - 底层 SurfaceView：holder Surface → JNI nativeStart → ANativeWindow_fromSurface
 *   （crates/sunrise-native/src/host_jni.rs）→ sunrise_embed_start（kind=1
 *   ANativeWindow）→ sunrise-embed make_external_surface（mirror 测试已验证
 *   的外部窗口句柄路径）→ wgpu 在同一 ANativeWindow 上建 Vulkan 表面；
 * - 中层 SunriseGameView：游戏画面区触摸路由（左半屏鼠标指针 / 右半屏视角 /
 *   第二指滚轮，sunrise-native 引擎内路由同口径 —— NativeActivity 交出输入
 *   权后由本 View 承担）；
 * - 顶层 GameControls overlay（addContentView，GameSdlActivity 同款原样复用）：
 *   摇杆/动作键/热键/系统键/虚拟光标全部控件出口经 GameIpc.sunriseDirect
 *   直调本类 JNI 层，GameControls 零改动；
 * - 进程：Manifest process=":game"（与 GameSdlActivity/GameService 同进程，
 *   崩溃隔离与 Java 版一致；引擎 so libsunrise_native.so 与 quartz-bridge
 *   互不干扰 —— sunrise_native 的 android_main 只由 NativeActivity 框架调，
 *   本进程 dlopen 仅加载不执行）。
 *
 * 状态观测：nativeStart 成功后 Rust watcher 线程落盘
 * filesDir/sunrise-engine-status.json（1s 节流 + 180s 超时兜底），主进程
 * sunrise_native_state 直读 + launcher 日志轮询（与 NativeActivity 路径
 * 共享同一观测面）。nativeStart rc!=0 时本类直写 failed 状态（watcher
 * 未起，兜底可观测）后 finish 回启动器。
 *
 * 启动入口：主进程 sunrise_native_bridge.rs → Intent(.GameSunriseActivity)
 * + NEW_TASK + extras（resources/home/game_dir 三路径）。旧
 * SunriseNativeActivity 保留为兜底路径（Manifest 与壳层分支不动）。
 */
class GameSunriseActivity : Activity() {

    companion object {
        /** 当前实例（GameIpc.stopGame 的 finish 通道 + JNI 委托目标）。 */
        @JvmStatic
        var instance: GameSunriseActivity? = null

        /** 单实例引用对账（finishInstance 同款语义，供外部安全 finish）。 */
        @JvmStatic
        fun requestFinish() {
            val act = instance ?: return
            act.runOnUiThread {
                try {
                    act.nativeStop()
                } catch (_: Throwable) {
                }
                act.finish()
            }
        }

        // ---- JNI 委托（GameIpc.sunriseDirect 出口）----
        // native 方法声明在实例上（JNI 绑定名 Java_com_quartz_launcher_GameSunriseActivity_*，
        // Rust 侧 static 签名的 _class 形参收实例 jobject，忽略兼容）。

        @JvmStatic
        fun nativeMouseJNI(button: Int, pressed: Int) {
            instance?.nativeMouse(button, pressed)
        }

        @JvmStatic
        fun nativeKeyJNI(name: String, pressed: Int) {
            instance?.nativeKey(name, pressed)
        }

        @JvmStatic
        fun nativeScrollJNI(x: Float, y: Float, steps: Float) {
            instance?.nativeScroll(x, y, steps)
        }

        @JvmStatic
        fun nativeTurnJNI(dyaw: Float, dpitch: Float) {
            instance?.nativeTurn(dyaw, dpitch)
        }

        @JvmStatic
        fun nativeResizeJNI(w: Int, h: Int) {
            instance?.nativeResize(w, h)
        }

        @JvmStatic
        fun nativeTouchJNI(x: Float, y: Float, phase: Int, pointerId: Long) {
            instance?.nativeTouch(x, y, phase, pointerId)
        }

        init {
            // 与 NativeActivity 路径同一 so（crates/sunrise-native cdylib）；
            // System.loadLibrary 一次，JNI 符号按名绑定。
            System.loadLibrary("sunrise_native")
        }
    }

    // ---- JNI native 方法（crates/sunrise-native/src/host_jni.rs）----

    private external fun nativeStart(
        surface: Surface,
        width: Int,
        height: Int,
        resources: String,
        home: String,
        gameDir: String,
        internalDir: String
    ): Int

    private external fun nativeStop()

    private external fun nativeResize(width: Int, height: Int)

    private external fun nativeFocus(focused: Int)

    private external fun nativeTouch(x: Float, y: Float, phase: Int, pointerId: Long)

    private external fun nativeMouse(button: Int, pressed: Int)

    private external fun nativeScroll(x: Float, y: Float, steps: Float)

    private external fun nativeTurn(dyaw: Float, dpitch: Float)

    private external fun nativeKey(name: String, pressed: Int)

    private lateinit var gameView: SunriseGameView
    private var started = false

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        instance = this
        GameIpc.sunriseDirect = true

        // 全屏沉浸（GameSdlActivity 同款；GameControls 容器按 WindowInsets
        // 自避让，游戏画面铺满屏）。
        window.setFlags(
            WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON,
            WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON
        )

        // 底层：游戏 surface。
        val surfaceView = SurfaceView(this)
        surfaceView.holder.addCallback(object : SurfaceHolder.Callback {
            override fun surfaceCreated(holder: SurfaceHolder) {
                startEngine(holder.surface, holder.surfaceFrame.width(), holder.surfaceFrame.height())
            }

            override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) {
                if (started) {
                    nativeResize(width, height)
                    GameIpc.size(width, height)
                }
            }

            override fun surfaceDestroyed(holder: SurfaceHolder) {
                stopEngine()
            }
        })

        // 中层：触摸路由（盖在 surface 上、GameControls 下）。
        gameView = SunriseGameView(this)

        val frame = android.widget.FrameLayout(this)
        frame.addView(
            surfaceView,
            ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT
            )
        )
        frame.addView(
            gameView,
            ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT
            )
        )
        setContentView(frame)

        // 顶层：控件 overlay（原样复用；gameView=null —— 灵敏度面板落
        // ControlLayoutStore 兜底，GameSdlActivity 同款）。
        try {
            val controls = GameControls(this, null)
            addContentView(
                controls,
                ViewGroup.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT,
                    ViewGroup.LayoutParams.MATCH_PARENT
                )
            )
            gameView.attachControls(controls)
        } catch (t: Throwable) {
            println("[quartz-sunrise] GameControls 挂载失败：${t.message}")
        }
    }

    /** 引擎启动（surfaceCreated）：三路径经 intent extras 传入（主进程
     *  sunrise_native_bridge.rs 写入；filesDir 由本进程自取）。 */
    private fun startEngine(surface: Surface, width: Int, height: Int) {
        if (started) return
        val resources = intent.getStringExtra("resources") ?: return finishWithFailure(
            "resources 路径未随 intent 传入"
        )
        val home = intent.getStringExtra("home") ?: ""
        val gameDir = intent.getStringExtra("game_dir") ?: ""
        val rc = try {
            nativeStart(surface, width.coerceAtLeast(1), height.coerceAtLeast(1), resources, home, gameDir, filesDir.absolutePath)
        } catch (t: Throwable) {
            finishWithFailure("nativeStart 异常：${t.message}")
            return
        }
        if (rc != 0) {
            finishWithFailure("sunrise_embed_start rc=$rc（详见 filesDir/sunrise-engine.log）")
            return
        }
        started = true
    }

    /** nativeStart 失败兜底：直写 failed 状态（watcher 未起，主进程状态卡
     *  / 日志轮询依赖此文件），finish 回启动器。 */
    private fun finishWithFailure(error: String) {
        try {
            val json = "{\"state\":\"failed\",\"secs\":0.0,\"error\":\"" +
                error.replace("\\", "\\\\").replace("\"", "\\\"") +
                "\"}"
            val tmp = java.io.File(filesDir, "sunrise-engine-status.json.tmp")
            tmp.writeText(json)
            tmp.renameTo(java.io.File(filesDir, "sunrise-engine-status.json"))
        } catch (_: Throwable) {
        }
        finish()
    }

    private fun stopEngine() {
        if (!started) return
        started = false
        try {
            nativeStop()
        } catch (_: Throwable) {
        }
    }

    override fun onResume() {
        super.onResume()
        if (started) nativeFocus(1)
    }

    override fun onPause() {
        super.onPause()
        if (started) nativeFocus(0)
    }

    override fun onDestroy() {
        stopEngine()
        GameIpc.sunriseDirect = false
        if (instance === this) {
            instance = null
        }
        super.onDestroy()
    }
}
