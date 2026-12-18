package com.quartz.launcher

import android.os.Bundle
import android.view.SurfaceHolder
import android.view.ViewGroup
import org.libsdl.app.SDLActivity

/**
 * :game 进程 SDL 窗口宿主（v0.2.45，MC 26.3+ 专用，Manifest process=":game"）。
 *
 * 架构（ZL2 2.9 / AAMC Amethyst 同款语义，Quartz 双进程适配）：
 * - 官方 org.libsdl.app 全套 Java 层收编进 APK（SDL release-3.4.22 原样），
 *   本 Activity extends SDLActivity 提供完整 SDL Android 后端依赖面
 *   （SDL.setupJNI / mSingleton / SDLSurface / ClipboardHandler / HIDDeviceManager）；
 * - SDLSurface 的 surface 供 LWJGL org.lwjgl.sdl → SDL_CreateWindow（:game JVM
 *   侧 SDL_CreateContext EGL 画到本 surface）。本 Activity 主题透明，窗口其余
 *   部分透出下层；SurfaceView 默认 z-order under = surface 层在本窗口绘制层
 *   之下 → GameControls overlay（addContentView）画在游戏画面之上；
 * - libSDL3.so 经 loadLibraries 覆盖走数据目录绝对路径（runtime-assets 解包，
 *   targetSdk 28 豁免；与 :game JVM 侧 quartz-bridge dlopen 同路径 → bionic
 *   同 soinfo，SDL 全局状态一份，ART/JVM 两侧互通）；
 * - main() 覆盖为阻塞空转：游戏 main 由 GameService.nativeRunGame（JVM）跑，
 *   官方 SDLMain 返回会 nativeQuit 破坏 SDL 状态 —— 阻塞至 isFinishing，
 *   onDestroy 后正常返回走 nativeCleanupMainThread，不触发 finish 分支；
 * - 输入：GameControls 出口经 GameIpc.sdlDirect 直调 SDL native
 *   （onNativeKeyDown/onNativeMouse/...）；SDLSurface 自己收的手指触摸走 SDL
 *   官方触摸链（onTouchEvent → onNativeTouch），两路并存；
 * - 就绪信号：SDLSurface surfaceCreated 后写 ready 标记文件（intent 指定），
 *   Rust 侧 nativeRunGame 步骤 4（SDL 分支）轮询放行 —— 对齐 GLFW 管线的
 *   稳定窗口检测语义。
 */
class GameSdlActivity : SDLActivity() {

    /** 官方 onCreate loadLibraries() 覆盖：libSDL3.so 数据目录绝对路径直载。 */
    override fun loadLibraries() {
        val so = intent.getStringExtra(EXTRA_SDL3_PATH)
            ?: throw UnsatisfiedLinkError("SDL3 路径未随 intent 传入（sdl3_path）")
        try {
            System.load(so)
        } catch (t: Throwable) {
            // 官方 onCreate 捕获 UnsatisfiedLinkError → mBrokenLibraries 弹窗链
            throw UnsatisfiedLinkError(t.message)
        }
    }

    /** loadLibraries 已直载，官方 getLibraries 数组置空防重复 loadLibrary。 */
    override fun getLibraries(): Array<String> = arrayOf()

    /**
     * SDLMain 线程阻塞空转（见类注释）：不跑任何 native main。
     * isFinishing 由 onDestroy 链置真（finish），返回后 SDLMain.run 走
     * nativeCleanupMainThread；「!isFinishing → finish」分支因 isFinishing
     * 已真而不会触发第二次 finish。
     */
    override fun main() {
        while (!isFinishing) {
            try {
                Thread.sleep(500)
            } catch (_: InterruptedException) {
                return
            }
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        try {
            java.io.File(filesDir, "quartz-active-activity.txt")
                .writeText("${this::class.java.name}:${android.os.Process.myPid()}")
        } catch (_: Throwable) {}
        // 控件 overlay 全复用（GameControls 出口在 :game 进程走 GameIpc.sdlDirect）；
        // gameView=null：灵敏度面板落 ControlLayoutStore 兜底。
        try {
            val controls = GameControls(this, null)
            addContentView(
                controls,
                ViewGroup.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT,
                    ViewGroup.LayoutParams.MATCH_PARENT
                )
            )
        } catch (t: Throwable) {
            println("[quartz-sdl] GameControls 挂载失败：${t.message}")
        }
        // SDLSurface 就绪 → 标记文件（Rust 步骤 4 放行）。追加第三个 holder
        // callback（官方 SDLSurface 自身的 surfaceCreated 不受影响）。
        try {
            val flag = intent.getStringExtra(EXTRA_READY_FLAG)
            mSurface?.holder?.addCallback(object : SurfaceHolder.Callback {
                override fun surfaceCreated(holder: SurfaceHolder) {
                    if (flag != null) {
                        try {
                            val f = java.io.File(flag)
                            f.parentFile?.mkdirs()
                            f.writeText("1")
                            println("[quartz-sdl] SDLSurface ready -> $flag")
                        } catch (t: Throwable) {
                            println("[quartz-sdl] 写入 ready 标记失败（$flag）：${t.message}")
                        }
                    }
                }

                override fun surfaceChanged(h: SurfaceHolder, f: Int, w: Int, hh: Int) {}
                override fun surfaceDestroyed(h: SurfaceHolder) {
                    flag?.let { p -> try { java.io.File(p).delete() } catch (_: Throwable) {} }
                }
            })
            // 兜底：surface 已存在（极快路径）直接写标记
            if (mSurface?.holder?.surface?.isValid == true && flag != null) {
                try {
                    val f = java.io.File(flag)
                    f.parentFile?.mkdirs()
                    f.writeText("1")
                    println("[quartz-sdl] SDLSurface ready (fast path) -> $flag")
                } catch (t: Throwable) {
                    println("[quartz-sdl] 写入 ready 标记失败（fast path, $flag）：${t.message}")
                }
            }
        } catch (t: Throwable) {
            println("[quartz-sdl] ready 标记注册失败：${t.message}")
        }
    }

    /** 返回键 = 停止游戏（GLFW 模式主进程返回键同语义）。 */
    @Deprecated("Deprecated in Java")
    override fun onDestroy() {
        try { java.io.File(filesDir, "quartz-active-activity.txt").delete() } catch (_: Throwable) {}
        super.onDestroy()
    }

    override fun onBackPressed() {
        GameIpc.stopGame()
    }

    companion object {
        const val EXTRA_SDL3_PATH = "sdl3_path"
        const val EXTRA_READY_FLAG = "ready_flag_path"
    }
}
