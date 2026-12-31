package com.quartz.launcher

import android.app.Activity
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.view.Surface
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.view.View
import android.view.ViewGroup
import android.view.WindowManager
import android.widget.FrameLayout
import android.widget.TextView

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

        @JvmStatic
        fun nativeIsGrabbedJNI(): Boolean {
            return try {
                (instance?.nativeIsGrabbed() ?: 0) != 0
            } catch (_: Throwable) {
                false
            }
        }

        @Volatile
        private var loadedEngineSubdir: String? = null

        @Synchronized
        fun ensureEngineLoaded(ctx: android.content.Context, engineSubdir: String) {
            val subdir = engineSubdir.ifBlank { "sunrise-engine" }
            if (loadedEngineSubdir == subdir) return
            val downloaded = java.io.File(ctx.filesDir, "$subdir/libsunrise_native.so")
            if (downloaded.isFile) {
                System.load(downloaded.absolutePath)
            } else {
                System.loadLibrary("sunrise_native")
            }
            loadedEngineSubdir = subdir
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

    private external fun nativeIsGrabbed(): Int

    private lateinit var gameView: SunriseGameView
    private var started = false
    private val grabPollHandler = Handler(Looper.getMainLooper())
    private val grabPollRunnable = object : Runnable {
        override fun run() {
            if (!started) return
            gameView.syncEngineGrabbed(nativeIsGrabbedJNI())
            grabPollHandler.postDelayed(this, 100L)
        }
    }

    // v0.2.81：启动日志 overlay（用户报障「为什么不像 wasm-port 一样启动过程
    // 显示日志」—— wasm-port 启动页实时滚动引擎日志，Rust 版此前启动期
    // 纯黑屏无任何可视输出）。半透明 TextView 尾随 sunrise-engine.log，
    // 引擎 running（画面已出）1.5s 后自动隐藏，failed 时保留供拍照反馈。
    private lateinit var logOverlay: TextView
    private var logThread: Thread? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        try {
            java.io.File(filesDir, "quartz-active-activity.txt")
                .writeText("${this::class.java.name}:${android.os.Process.myPid()}")
        } catch (_: Throwable) {}
        ensureEngineLoaded(this, intent?.getStringExtra("engine_dir") ?: "sunrise-engine")
        instance = this
        GameIpc.sunriseDirect = true

        // 全屏沉浸（GameSdlActivity 同款；GameControls 容器按 WindowInsets
        // 自避让，游戏画面铺满屏）。
        window.setFlags(
            WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON,
            WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON
        )
        // v0.2.81：sticky immersive（状态栏+导航栏全藏，下滑临时呼出）。
        // targetSdk 28 用 systemUiVisibility 老 API（Pojav/ZL2 同款；
        // WindowInsetsController 是 API 30+）。主题 QuartzNativeTheme 已藏
        // 状态栏，这里补导航栏与沉浸行为；焦点丢失（对话框/切走）恢复时
        // 重设（onWindowFocusChanged）。
        enterImmersive()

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
        // v0.2.81：启动日志 overlay（贴顶部，surface/gameView 之上、
        // GameControls 之下 —— 控件在边缘角落，日志窗居中顶部不遮）。
        logOverlay = TextView(this).apply {
            setTextColor(0xFFFFFFFF.toInt())
            setBackgroundColor(0x88000000.toInt())
            textSize = 11f
            typeface = android.graphics.Typeface.MONOSPACE
            maxLines = 14
            setPadding(24, 16, 24, 16)
            text = "Sunrise 26.3 启动中…"
        }
        frame.addView(
            logOverlay,
            FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT
            ).apply { gravity = android.view.Gravity.TOP or android.view.Gravity.CENTER_HORIZONTAL })
        setContentView(frame)
        startLogOverlay()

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
        grabPollHandler.removeCallbacks(grabPollRunnable)
        grabPollHandler.post(grabPollRunnable)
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

    /** v0.2.81：sticky immersive（老 API，targetSdk 28 正路）。类引用经
     *  import 直引（Android #185 实锤：val v = android.view.View 把类名当
     *  值赋在表达式上下文无此解析，连锁 SYSTEM_UI_FLAG 全 Unresolved）。 */
    private fun enterImmersive() {
        window.decorView.systemUiVisibility =
            View.SYSTEM_UI_FLAG_LAYOUT_STABLE or
                View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION or
                View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN or
                View.SYSTEM_UI_FLAG_HIDE_NAVIGATION or
                View.SYSTEM_UI_FLAG_FULLSCREEN or
                View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (hasFocus) enterImmersive()
    }

    /** v0.2.81：启动日志尾随线程（500ms 轮询 sunrise-engine.log 尾 14 行 +
     *  sunrise-engine-status.json 状态）。running 连续 3 拍（画面已出 1.5s）
     *  → 主线程隐藏 overlay；failed 保留（尾部即错误现场）；文件未生成
     *  时显示等待文案（引擎首行日志写出前 sunrise-engine.log 不存在）。 */
    private fun startLogOverlay() {
        val logFile = java.io.File(filesDir, "sunrise-engine.log")
        val statusFile = java.io.File(filesDir, "sunrise-engine-status.json")
        val ui = Handler(Looper.getMainLooper())
        var runningHits = 0
        logThread = Thread {
            while (!Thread.currentThread().isInterrupted) {
                try {
                    val state = runCatching {
                        Regex("\"state\":\"([a-z_]+)\"").find(statusFile.readText())
                            ?.groupValues?.get(1) ?: "stopped"
                    }.getOrDefault("stopped")
                    if (state == "running") {
                        runningHits++
                        if (runningHits >= 3) {
                            ui.post { logOverlay.visibility = android.view.View.GONE }
                            break
                        }
                    } else {
                        runningHits = 0
                        val tail = runCatching {
                            logFile.readText().trimEnd().split('\n').takeLast(14)
                                .joinToString("\n")
                        }.getOrDefault("（等引擎首行日志…）")
                        val head = when (state) {
                            "failed" -> "引擎启动失败："
                            "stopped" -> "Sunrise 26.3 启动中…"
                            else -> "Sunrise 26.3 启动中（$state）…"
                        }
                        ui.post { logOverlay.text = "$head\n$tail" }
                    }
                } catch (_: Throwable) {
                }
                try {
                    Thread.sleep(500)
                } catch (_: InterruptedException) {
                    break
                }
            }
        }.also { it.isDaemon = true; it.start() }
    }

    private fun stopEngine() {
        grabPollHandler.removeCallbacks(grabPollRunnable)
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
        try { java.io.File(filesDir, "quartz-active-activity.txt").delete() } catch (_: Throwable) {}
        stopEngine()
        logThread?.interrupt()
        logThread = null
        GameIpc.sunriseDirect = false
        if (instance === this) {
            instance = null
        }
        super.onDestroy()
    }
}
