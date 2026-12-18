package com.quartz.launcher

import android.Manifest
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.ServiceConnection
import android.content.pm.ActivityInfo
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Environment
import android.os.IBinder
import android.os.Message
import android.os.Messenger
import android.provider.Settings
import android.view.KeyEvent
import android.view.View
import android.view.ViewGroup
import android.view.WindowManager
import android.webkit.WebView
import android.widget.FrameLayout
import androidx.activity.enableEdgeToEdge
import androidx.core.app.ActivityCompat
import androidx.core.content.ContextCompat
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat

class MainActivity : TauriActivity() {
  companion object {
    /** 当前前台 MainActivity（Rust 侧 JNI 经静态方法转发到实例）。 */
    @JvmStatic
    var instance: MainActivity? = null
      private set

    /**
     * Rust 侧经 JNI GetStaticMethodID 调用的唯一入口。
     * ndk-context 提供给 Rust 的是 Application 对象，其上不存在自定义实例方法，
     * 直接调用必抛 NoSuchMethodError —— 因此必须走类静态方法转发到当前 Activity。
     */
    @JvmStatic
    fun requestStorageAccessStatic() {
      instance?.requestStorageAccess()
    }

    /**
     * Rust 侧经 JNI 调用的方向切换入口（历史保留）。
     * v0.2.38：launcher 已恢复竖屏可用（Manifest fullSensor）；本函数保留
     * 游戏会话开始时的横屏强制（MC 玩法人体工学，与 ZL2 游戏内一致）。
     * runOnUiThread：requestedOrientation 只能在主线程改；切方向不重建
     * Activity（Manifest 已声明 configChanges 含 orientation|screenSize）。
     */
    @JvmStatic
    fun setGameOrientationStatic(landscape: Boolean) {
      val act = instance ?: return
      act.runOnUiThread {
        if (act.requestedOrientation != ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE) {
          act.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
        }
      }
    }

    /**
     * 显示游戏层（Rust 显示桥启动前调用）：横屏 + TextureView 游戏表面覆盖
     * WebView + 虚拟按键层 + 屏幕常亮。SurfaceTexture 回调交接给 quartz-bridge
     * （v0.2.24 SurfaceView → TextureView，与 ZalithLauncher2 2.8.2 完全 1:1
     * —— SurfaceView 专用合成层会被 kopper zink 的 pre-rotation 标记转 90°，
     * ZL2 官方 issue #1586/#1587 同款问题，官方终解即 TextureView）。
     */
    @JvmStatic
    fun showGameSurfaceStatic() {
      val act = instance ?: return
      act.runOnUiThread {
        act.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
        // v0.2.14：游戏会话标记（跨 Activity 重建存活，供重建恢复判断）。
        GameHost.gameActive = true
        act.showGameSurface()
      }
    }

    /** 隐藏游戏层，恢复启动器 UI（游戏退出 / 启动失败时调用）。
     *  v0.2.38：退出游戏后解除横屏锁定（requestedOrientation 回 fullSensor）
     *  —— launcher 恢复自由方向（竖屏可用），游戏会话内仍锁横屏。 */
    @JvmStatic
    fun minimizeGameSurfaceStatic() {
      val act = instance ?: return
      act.runOnUiThread {
        act.gameView?.visibility = View.GONE
        act.gameControls?.visibility = View.GONE
        act.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_FULL_SENSOR
        act.refreshResumeGamePill()
      }
    }

    @JvmStatic
    fun hideGameSurfaceStatic() {
      val act = instance ?: return
      act.runOnUiThread {
        // v0.2.14：清除游戏会话标记 + 代次递增使未决恢复计时器失效。
        GameHost.gameActive = false
        GameHost.surfaceSeq++
        act.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_FULL_SENSOR
        act.hideGameSurface()
      }
    }

    /**
     * 重启应用进程：同进程内 OpenJDK JVM 只能 JNI_CreateJavaVM 一次，
     * 游戏退出后再次启动前用它重置进程（新任务启动后立刻结束旧进程）。
     */
    @JvmStatic
    fun restartAppStatic() {
      val act = instance ?: return
      act.runOnUiThread {
        try {
          val intent = act.packageManager.getLaunchIntentForPackage(act.packageName)
          if (intent != null) {
            intent.addFlags(
              Intent.FLAG_ACTIVITY_NEW_TASK or
                Intent.FLAG_ACTIVITY_CLEAR_TOP or
                Intent.FLAG_ACTIVITY_RESET_TASK_IF_NEEDED
            )
            act.startActivity(intent)
          }
        } catch (_: Throwable) {
        }
        // 新任务已入栈，结束本进程（不经 crash 通道）
        android.os.Process.killProcess(android.os.Process.myPid())
      }
    }

    /**
     * Rust 侧经 JNI 调用：启动 :game 游戏进程服务（传入启动规格路径）。
     * 服务连接后由 GameIpc.connected 补发 MSG_INIT（规格 + 回信通道）。
     */
    @JvmStatic
    fun startGameServiceStatic(specPath: String) {
      val act = instance ?: return
      act.runOnUiThread {
        GameHost.pendingSpec = specPath
        // v0.2.45：SDL3 模式（MC 26.3+，spec.sdl）先拉起 GameSdlActivity
        //（:game 进程，透明不可交互）：官方 SDLActivity 生命周期（SDL.setupJNI
        // + SDLSurface）与 libSDL3.so 加载先行，Rust 侧等 ready 标记放行。
        try {
          val spec = org.json.JSONObject(java.io.File(specPath).readText())
          if (spec.optBoolean("sdl", false)) {
            val runtimeDir = spec.optString("runtime_dir")
            val readyFlag = java.io.File("$runtimeDir/tmp/sdl-surface-ready")
            readyFlag.parentFile?.mkdirs()
            readyFlag.delete()
            val intent = android.content.Intent(act, GameSdlActivity::class.java)
                .putExtra(GameSdlActivity.EXTRA_SDL3_PATH,
                    "$runtimeDir/lwjgl34-sdl/sdl3/libSDL3.so")
                .putExtra(GameSdlActivity.EXTRA_READY_FLAG,
                    readyFlag.absolutePath)
                .addFlags(android.content.Intent.FLAG_ACTIVITY_NEW_TASK)
            act.startActivity(intent)
            println("[quartz] SDL 模式：GameSdlActivity 已启动（runtime=$runtimeDir）")
          }
        } catch (t: Throwable) {
          println("[quartz] SDL 模式启动分支异常（降级尝试）：${t.message}")
        }
        act.startGameService()
      }
    }

    /**
     * Rust 侧经 JNI 调用（v0.2.9 渲染层失败重试前）：仅摘除旧 ：game 绑定，
     * 不发 MSG_STOP、不 stopService —— 旧进程已死，摘绑是为了屏蔽迟到的
     * binder death / onServiceDisconnected 回调打断重试新会话。
     */
    @JvmStatic
    fun unbindGameServiceStatic() {
      val act = instance ?: return
      act.runOnUiThread {
        try {
          act.unbindService(act.gameServiceConnection)
        } catch (_: Throwable) {
        }
        GameIpc.disconnected()
      }
    }

    /** Rust 侧经 JNI 调用：停止游戏（向 :game 服务发 MSG_STOP，进程自杀）。 */
    @JvmStatic
    fun stopGameServiceStatic() {
      val act = instance ?: return
      act.runOnUiThread { act.stopGameService() }
    }

    /** QuartzBridge 回调入口（游戏鼠标 grab 状态变化）。 */
    @JvmStatic
    fun onGameGrabStateChangedNative(grabbed: Boolean) {
      val act = instance ?: return
      act.runOnUiThread { act.onGrabStateChanged(grabbed) }
    }
  }

  // ---- 游戏层状态 ----
  private var gameView: GameView? = null
  private var gameControls: GameControls? = null
  private var webView: WebView? = null
  private var webViewVisibleBeforeGame = true

  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
    // v0.2.38 沉浸式启动器（2026-11-30 用户裁定「为什么没有隐藏状态栏」）：
    // 启动器 UI 也隐藏状态栏/导航栏（下拉可唤出），不再只有游戏层沉浸；
    // 同时挖孔/刘海窗口穿透（SHORT_EDGES），配合 insets 注入（下）给网页
    // --qz-safe-* 变量 —— Android WebView 的 env(safe-area-inset-*) 恒为 0，
    // 壳层手动注入是唯一可靠通路。
    applyCutoutShortEdges()
    applyImmersive()
    installSafeAreaInjection()
    // 竖屏 UI 修复配套：禁用 WebView 缩放（viewport meta 同时 user-scalable=no）。
    // Tauri 的 WebView 为异步创建，轮询等待并配置。
    scheduleWebViewZoomConfigure(0)
    // 文件关联（对标 ZL2 ImportModpackActivity / FCL ImportActivity）:
    // 文件管理器点开 .mrpack/.zip → 复制到 pending 目录 → UI 侧自动导入。
    handleImportIntent(intent)
  }

  override fun onNewIntent(intent: Intent) {
    super.onNewIntent(intent)
    // singleTask + 已在前台时，外部 VIEW 投递走 onNewIntent。
    handleImportIntent(intent)
  }

  /**
   * 外部「打开方式」投递的整合包：contentResolver 读字节流落盘到
   * filesDir/qz_pending_import/（Rust 侧 take_pending_import 扫描同一目录，
   * /data/data/<pkg>/files 与 getFilesDir() 等价）。后台线程执行，失败静默
   * （导入入口还有下载页按钮与 UI 文件选择器兑底）。
   */
  private fun handleImportIntent(intent: Intent?) {
    if (intent?.action != Intent.ACTION_VIEW) return
    val uri = intent.data ?: return
    Thread {
      try {
        val dir = java.io.File(filesDir, "qz_pending_import").apply { mkdirs() }
        dir.listFiles()?.forEach { it.delete() }
        val out = java.io.File(dir, "import-${System.currentTimeMillis()}.mrpack")
        contentResolver.openInputStream(uri)?.use { input ->
          out.outputStream().use { output -> input.copyTo(output) }
        }
      } catch (_: Throwable) {
      }
    }.start()
  }

  private var resumeGamePill: android.widget.TextView? = null

  private fun activeExternalGameClass(): String? {
    return try {
      val f = java.io.File(filesDir, "quartz-active-activity.txt")
      if (!f.isFile) return null
      val parts = f.readText().trim().split(":")
      if (parts.size != 2) return null
      val pid = parts[1].toIntOrNull() ?: return null
      if (!java.io.File("/proc/$pid").exists()) {
        f.delete()
        return null
      }
      parts[0]
    } catch (_: Throwable) {
      null
    }
  }

  private fun refreshResumeGamePill() {
    val root = window?.decorView as? ViewGroup ?: return
    val inProcMinimized = GameHost.gameActive && gameView != null && gameView?.visibility != View.VISIBLE
    val extClass = activeExternalGameClass()
    val shouldShow = inProcMinimized || (extClass != null)
    if (!shouldShow) {
      resumeGamePill?.let { (it.parent as? ViewGroup)?.removeView(it) }
      resumeGamePill = null
      return
    }
    if (resumeGamePill != null) {
      resumeGamePill?.visibility = View.VISIBLE
      resumeGamePill?.bringToFront()
      return
    }
    val d = resources.displayMetrics.density
    val pill = android.widget.TextView(this).apply {
      text = "▶ 回到游戏"
      setTextColor(0xFFFFFFFF.toInt())
      textSize = 13f
      typeface = android.graphics.Typeface.DEFAULT_BOLD
      setPadding((14 * d).toInt(), (9 * d).toInt(), (14 * d).toInt(), (9 * d).toInt())
      background = android.graphics.drawable.GradientDrawable().apply {
        setColor(0xE62563EB.toInt())
        cornerRadius = 20 * d
        setStroke((1 * d).toInt(), 0x66FFFFFF)
      }
      elevation = 16 * d
      setOnClickListener {
        if (GameHost.gameActive && gameView != null) {
          requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
          gameView?.visibility = View.VISIBLE
          gameControls?.visibility = View.VISIBLE
          gameView?.bringToFront()
          gameControls?.bringToFront()
          refreshResumeGamePill()
        } else {
          val clsName = activeExternalGameClass()
          if (clsName != null) {
            try {
              val intent = Intent(this@MainActivity, Class.forName(clsName)).apply {
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_REORDER_TO_FRONT)
              }
              startActivity(intent)
            } catch (_: Throwable) {}
          } else {
            refreshResumeGamePill()
          }
        }
      }
    }
    val lp = FrameLayout.LayoutParams(
      ViewGroup.LayoutParams.WRAP_CONTENT,
      ViewGroup.LayoutParams.WRAP_CONTENT,
      android.view.Gravity.BOTTOM or android.view.Gravity.END
    ).apply {
      rightMargin = (18 * d).toInt()
      bottomMargin = (24 * d).toInt()
    }
    root.addView(pill, lp)
    resumeGamePill = pill
  }

  override fun onResume() {
    super.onResume()
    instance = this
    refreshResumeGamePill()
  }

  /**
   * v0.2.10 方向/沉浸自愈：ROM（HyperOS/MIUI 实机）会在游戏进行中瞬时把窗口
   * 转回竖屏或重新亮出系统栏 —— 实机 launch-1795608201：12:03:51 窗口变
   * 1080x2400（竖屏）持续 2s 后转回，用户体感 = 「分辨率/DPI 突然变了」+
   * 控件错位 + 虚拟光标出界。焦点恢复时一律重新锁定横屏 + 重新沉浸。
   */
  override fun onWindowFocusChanged(hasFocus: Boolean) {
    super.onWindowFocusChanged(hasFocus)
    if (!hasFocus) return
    // v0.2.14：游戏会话进行中但游戏层缺失（Activity 曾因 ROM 密度/配置抖动重建）
    // —— 自动恢复游戏层并重锁横屏，否则 :game 永久丢 Surface（实机
    // launch-1795694032：surfaceDestroyed 后无新 Surface -> 原生崩溃）。
    if (GameHost.gameActive && gameView == null) {
      (applicationContext as? QuartzApp)?.appendMarker(
        "UI-GAME-SURFACE",
        "游戏会话进行中但游戏层缺失（Activity 重建后），已自动恢复游戏层"
      )
      requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
      showGameSurface()
    }
    if (gameView != null) {
      // 游戏会话：横屏锁定 + 全沉浸（v0.2.10 自愈语义不变）。
      ensureGameLandscape("onWindowFocusChanged")
      enterGameImmersive()
    } else {
      // v0.2.38：launcher 沉浸自愈 —— ROM（HyperOS/MIUI）会在焦点恢复时
      // 重新亮出系统栏，这里重新隐藏（与游戏层同款机制）。
      applyImmersive()
    }
  }

  override fun onDestroy() {
    super.onDestroy()
    if (instance === this) {
      instance = null
    }
  }

  // ------------------------------------------------------------------
  // 沉浸模式（v0.2.38：启动器 UI 常驻沉浸；游戏层沿用 v0.2.9 机制）
  // ------------------------------------------------------------------

  /**
   * 挖孔/刘海穿透：窗口延伸到系统栏与屏幕缺口下面（SHORT_EDGES），
   * 配合下方 insets 注入给网页 --qz-safe-* 变量补偿避让。
   */
  private fun applyCutoutShortEdges() {
    try {
      WindowCompat.setDecorFitsSystemWindows(window, false)
      if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
        window.attributes = window.attributes.apply {
          layoutInDisplayCutoutMode =
            WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES
        }
      }
    } catch (_: Throwable) {
    }
  }

  /**
   * 沉浸全屏：隐藏状态栏/导航栏（下拉瞬时唤出）。
   * v0.2.38 起启动器 UI 也常驻沉浸（用户裁定「为什么没有隐藏状态栏」），
   * 游戏层（v0.2.9）与启动器共用本实现；WebView 内容经 --qz-safe-* 变量
   * 避让挖孔，顶栏/底栏不会被缺口压住。
   */
  private fun applyImmersive() {
    try {
      applyCutoutShortEdges()
      WindowCompat.getInsetsController(window, window.decorView).apply {
        systemBarsBehavior =
          WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
        hide(WindowInsetsCompat.Type.statusBars() or WindowInsetsCompat.Type.navigationBars())
      }
    } catch (_: Throwable) {
    }
  }

  /**
   * 游戏层沉浸全屏（v0.2.9 原语义，v0.2.38 起委托 applyImmersive）。
   */
  private fun enterGameImmersive() {
    applyImmersive()
  }

  // ------------------------------------------------------------------
  // WebView 配置（禁缩放）
  // ------------------------------------------------------------------

  private fun scheduleWebViewZoomConfigure(attempt: Int) {
    if (attempt > 30) return
    window.decorView.postDelayed({
      val wv = findWebView(window.decorView)
      if (wv != null) {
        webView = wv
        try {
          wv.settings.apply {
            setSupportZoom(false)
            builtInZoomControls = false
            displayZoomControls = false
            textZoom = 100
          }
        } catch (_: Throwable) {
        }
        // v0.2.38：WebView 就绪后立刻补发一次安全区注入 —— insets 回调可能
        // 早于 WebView 创建（首次 onApplyWindowInsets 时 webView 还是 null）。
        injectSafeArea()
        // 演示/前端 SPA 重建 documentElement 场景兜底：延迟再发两次。
        window.decorView.postDelayed({ injectSafeArea() }, 1500)
        window.decorView.postDelayed({ injectSafeArea() }, 4000)
      } else {
        scheduleWebViewZoomConfigure(attempt + 1)
      }
    }, 150)
  }

  private fun findWebView(root: View): WebView? {
    if (root is WebView) return root
    if (root is ViewGroup) {
      for (i in 0 until root.childCount) {
        findWebView(root.getChildAt(i))?.let { return it }
      }
    }
    return null
  }

  // ------------------------------------------------------------------
  // v0.2.38 挖孔屏安全区：WindowInsets → WebView CSS 变量注入
  // ------------------------------------------------------------------

  /**
   * 最近一次安全区 insets（px）。insets 回调早于 WebView 创建时先缓存，
   * WebView 就绪后由 injectSafeArea() 补发。
   */
  private var safeLast = IntArray(4)

  /**
   * decorView insets 监听：systemBars ∪ displayCutout 取各边最大值，
   * 注入网页根元素 CSS 变量 --qz-safe-top/right/bottom/left。
   *
   * 根因（2026-11-30 用户实测挖孔机「怎么挖孔屏没有安全区」）：Android
   * WebView 不向页面暴露 display cutout —— CSS env(safe-area-inset-*) 在
   * WebView 里恒为 0（iOS Safari 才有值），UI 的 env() 补偿在 APK 上永远
   * 落 0px。壳层手动注入是唯一可靠通路：UI 侧改读
   * var(--qz-safe-top, env(safe-area-inset-top, 0px))，网页演示态走 env()
   * 兜底，APK 走注入值。
   */
  private fun installSafeAreaInjection() {
    try {
      ViewCompat.setOnApplyWindowInsetsListener(window.decorView) { _, insets ->
        try {
          val combined = insets.getInsets(
            WindowInsetsCompat.Type.systemBars() or
              WindowInsetsCompat.Type.displayCutout()
          )
          safeLast = intArrayOf(combined.left, combined.top, combined.right, combined.bottom)
          injectSafeArea()
        } catch (_: Throwable) {
        }
        // 消费掉：WebView 不需要再收原始 insets（env() 恒 0，注入值已覆盖）。
        WindowInsetsCompat.CONSUMED
      }
    } catch (_: Throwable) {
    }
  }

  /** 把 safeLast 注入 WebView（主线程；WebView 未就绪时静默跳过）。 */
  private fun injectSafeArea() {
    val wv = webView ?: return
    try {
      val (l, t, r, b) = safeLast
      // v0.2.39 修复 v0.2.38 回归（实机「屏幕安全区位置过大」）：WindowInsets
      // 给的是物理像素，而 WebView 的 CSS px = 密度无关像素（dp）—— 直接注入
      // 会被放大 density 倍（2.75x 机型挖孔 ~100px 被当 ~100dp，顶栏被顶出天际）。
      // 统一换算成 dp 再注入。
      val d = resources.displayMetrics.density.coerceAtLeast(0.1f)
      fun dp(v: Int): String = String.format(java.util.Locale.US, "%.2f", v / d)
      val js = buildString {
        append("(()=>{const s=document.documentElement.style;")
        append("s.setProperty('--qz-safe-top','${dp(t)}px');")
        append("s.setProperty('--qz-safe-right','${dp(r)}px');")
        append("s.setProperty('--qz-safe-bottom','${dp(b)}px');")
        append("s.setProperty('--qz-safe-left','${dp(l)}px');")
        append("document.documentElement.dispatchEvent(new CustomEvent('qz-safe'))})()")
      }
      wv.evaluateJavascript(js, null)
    } catch (_: Throwable) {
    }
  }

  // ------------------------------------------------------------------
  // 游戏层显隐（Rust 经 showGameSurfaceStatic/hideGameSurfaceStatic 调用）
  // ------------------------------------------------------------------

  fun showGameSurface() {
    // v0.1.8 加固：本方法在主进程 UI 线程执行 —— 任何异常未捕获 = 整个 App 死亡
    //（用户视角的“闪退”）。游戏层 UI 创建失败必须降级为恢复 WebView + 崩溃留痕。
    try {
      val content = findViewById<ViewGroup>(android.R.id.content) ?: return
      if (gameView != null) return
      webViewVisibleBeforeGame = webView?.visibility == View.VISIBLE
      webView?.visibility = View.GONE
      window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
      enterGameImmersive()
      val gv = GameView(this)
      val controls = GameControls(this, gv)
      gv.controls = controls
      gameView = gv
      gameControls = controls
      content.addView(
        gv,
        FrameLayout.LayoutParams(
          ViewGroup.LayoutParams.MATCH_PARENT,
          ViewGroup.LayoutParams.MATCH_PARENT
        )
      )
      content.addView(
        controls,
        FrameLayout.LayoutParams(
          ViewGroup.LayoutParams.MATCH_PARENT,
          ViewGroup.LayoutParams.MATCH_PARENT
        )
      )
    } catch (t: Throwable) {
      (applicationContext as? QuartzApp)?.appendMarker(
        "UI-GAME-SURFACE",
        "游戏层创建失败（已降级恢复 WebView，不终止进程）：${t.message}\n" +
          t.stackTraceToString().take(2000)
      )
      try {
        hideGameSurface()
      } catch (_: Throwable) {
      }
    }
  }

  /**
   * v0.2.10 方向自愈：游戏层存在期间强制 SENSOR_LANDSCAPE。
   * 仅在方向偏离时才 setRequestedOrientation（避免无谓抖动），偏离时留痕
   * （appendMarker）便于下轮日志定位是哪条路径把方向改掉了。
   */
  fun ensureGameLandscape(from: String) {
    if (gameView == null) return
    if (requestedOrientation == ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE) return
    (applicationContext as? QuartzApp)?.appendMarker(
      "UI-ORIENTATION",
      "游戏层检测到方向偏离（来自 $from，requested=$requestedOrientation），已重新锁定横屏"
    )
    requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
  }

  fun hideGameSurface() {
    // v0.1.8 加固：同 showGameSurface —— 恢复路径的异常也绝不致死（游戏崩溃
    // 后的 UI 恢复走这里，若抛异常用户将永远看到黑屏 Surface）。
    try {
      val content = findViewById<ViewGroup>(android.R.id.content) ?: return
      window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
      // v0.2.38：启动器 UI 本身也常驻沉浸（不再恢复系统栏），
      // 安全区由 --qz-safe-* 注入持续生效。
      applyImmersive()
      gameControls?.let {
        (it.parent as? ViewGroup)?.removeView(it)
      }
      // GameView 的 surfaceDestroyed 回调负责 releaseSurface（移除视图即触发）
      gameView?.let {
        (it.parent as? ViewGroup)?.removeView(it)
      }
      gameControls = null
      gameView = null
      if (webViewVisibleBeforeGame) {
        webView?.visibility = View.VISIBLE
      }
    } catch (t: Throwable) {
      (applicationContext as? QuartzApp)?.appendMarker(
        "UI-GAME-SURFACE-HIDE",
        "游戏层恢复失败：${t.message}\n" + t.stackTraceToString().take(2000)
      )
    }
  }

  /** 游戏鼠标 grab 状态变化（QuartzBridge 经静态方法回调）。 */
  fun onGrabStateChanged(grabbed: Boolean) {
    gameControls?.setGrabbed(grabbed)
  }

  // ------------------------------------------------------------------
  // v0.2.14：Surface 丢失自恢复（实机 launch-1795694032 崩溃链的壳层侧修复）
  // ------------------------------------------------------------------

  /**
   * surfaceDestroyed 后启动恢复计时（2.5s）：
   * - 期间 GameView.surfaceCreated 递增 GameHost.surfaceSeq -> 代次不匹配，自动取消；
   * - 到期仍无新 Surface 且游戏会话进行中 -> 强制重挂 GameView 触发新 Surface，
   *   :game 经 setupSurface/NEW_WINDOW 换绑恢复画面（配合桥侧 v0.2.14 修复不再崩溃）。
   */
  fun scheduleSurfaceRestore(seq: Int) {
    val content = findViewById<ViewGroup>(android.R.id.content) ?: return
    content.postDelayed({
      if (GameHost.gameActive && gameView != null && GameHost.surfaceSeq == seq) {
        (applicationContext as? QuartzApp)?.appendMarker(
          "UI-SURFACE-RESTORE",
          "surfaceDestroyed 后 2.5s 未收到新 Surface（seq=$seq），强制重挂游戏层"
        )
        restoreGameView()
      }
    }, 2500)
  }

  /** 重挂同一 GameView 实例（TextureView re-attach 必触发 onSurfaceTextureAvailable）。 */
  private fun restoreGameView() {
    try {
      val gv = gameView ?: return
      val content = findViewById<ViewGroup>(android.R.id.content) ?: return
      content.removeView(gv)
      // index 0：游戏层保持在最底层（控件层/光标层在上方不被盖住）
      content.addView(
        gv,
        0,
        FrameLayout.LayoutParams(
          ViewGroup.LayoutParams.MATCH_PARENT,
          ViewGroup.LayoutParams.MATCH_PARENT
        )
      )
    } catch (t: Throwable) {
      (applicationContext as? QuartzApp)?.appendMarker(
        "UI-SURFACE-RESTORE",
        "游戏层重挂失败：${t.message}\n" + t.stackTraceToString().take(1000)
      )
    }
  }

  // ------------------------------------------------------------------
  // 物理键盘（蓝牙键盘 / 部分游戏手柄的键盘模式）转发
  // ------------------------------------------------------------------

  override fun dispatchKeyEvent(event: KeyEvent): Boolean {
    if (gameView != null) {
      // v0.1.8 加固：键转发层异常不得杀死主进程
      try {
        val glfw = GlfwKeys.toGlfwKey(event.keyCode)
        val action = when (event.action) {
          KeyEvent.ACTION_DOWN -> 1
          KeyEvent.ACTION_UP -> 0
          else -> -1
        }
        if (glfw != 0 && action >= 0) {
          val mods = GlfwKeys.mods(event.metaState)
          val repeats = if (event.action == KeyEvent.ACTION_DOWN) event.repeatCount else 0
          if (action == 1 && repeats == 0) {
            GameIpc.key(glfw, 0, 1, mods)
            // 可打印字符同步发 char 事件（聊天输入）
            if (event.isPrintingKey) {
              val ch = event.unicodeChar
              if (ch > 0) GameIpc.char(ch, mods)
            }
          } else if (action == 0) {
            GameIpc.key(glfw, 0, 0, mods)
          }
          return true
        }
      } catch (t: Throwable) {
        (applicationContext as? QuartzApp)?.appendMarker(
          "UI-KEY-FORWARD",
          "按键转发失败：${t.message}"
        )
        return super.dispatchKeyEvent(event)
      }
    }
    return super.dispatchKeyEvent(event)
  }

  // ------------------------------------------------------------------
  // :game 游戏进程服务（v0.1.7 崩溃隔离）
  // ------------------------------------------------------------------

  private val gameServiceConnection = object : ServiceConnection {
    override fun onServiceConnected(name: ComponentName?, binder: IBinder?) {
      if (binder != null) {
        GameIpc.connected(Messenger(binder))
      }
    }

    override fun onServiceDisconnected(name: ComponentName?) {
      // :game 进程死亡（崩溃 / 自杀）：binder death 通知 -> Rust 恢复 UI。
      // v0.2.9：主动摘绑（unbindGameServiceStatic）后旧连接不会再回调到这里。
      GameIpc.disconnected()
      try {
        GameHost.gameProcessGone()
      } catch (_: Throwable) {
      }
    }

    override fun onBindingDied(name: ComponentName?) {
      GameIpc.disconnected()
      try {
        GameHost.gameProcessGone()
      } catch (_: Throwable) {
      }
    }

    override fun onNullBinding(name: ComponentName?) {
      GameIpc.disconnected()
    }
  }

  private fun startGameService() {
    try {
      val intent = Intent(this, GameService::class.java)
      // startService：保证主进程临时 unbind 后 :game 不被销毁
      startService(intent)
      bindService(
        intent,
        gameServiceConnection,
        Context.BIND_AUTO_CREATE or Context.BIND_IMPORTANT
      )
    } catch (_: Throwable) {
    }
  }

  private fun stopGameService() {
    try {
      GameService.serviceMessenger?.send(Message.obtain(null, GameService.MSG_STOP))
    } catch (_: Throwable) {
    }
    try {
      unbindService(gameServiceConnection)
    } catch (_: Throwable) {
    }
    try {
      stopService(Intent(this, GameService::class.java))
    } catch (_: Throwable) {
    }
    GameIpc.disconnected()
  }

  // ------------------------------------------------------------------
  // 存储权限（完整文件权限）
  // ------------------------------------------------------------------

  /**
   * 存储权限（完整文件权限）是否已授权：
   * - Android 11+（API 30+）：「所有文件访问」MANAGE_EXTERNAL_STORAGE
   * - Android 10 及以下：WRITE_EXTERNAL_STORAGE 运行时授权（targetSdk 28 旧模型）
   * 注：Rust 侧权限判定已改为直接调静态 Environment.isExternalStorageManager() /
   * Context.checkSelfPermission（不依赖 Activity 实例）；本方法保留作壳层内部判定。
   */
  fun isStorageAccessGranted(): Boolean {
    return if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
      Environment.isExternalStorageManager()
    } else {
      ContextCompat.checkSelfPermission(this, Manifest.permission.WRITE_EXTERNAL_STORAGE) ==
        PackageManager.PERMISSION_GRANTED
    }
  }

  /**
   * 申请完整文件权限：
   * - Android 11+：跳系统「所有文件访问」设置页。不走存储权限弹窗 ——
   *   targetSdk<=29 应用在 Android 11+ 弹窗授权存储时系统会杀进程刷新
   *   FUSE 挂载视图（用户视角 = 授权后闪退）；设置页授权不杀进程。
   * - Android 10 及以下：运行时权限弹窗（旧存储模型，授权即时生效）。
   * 由 Rust 侧经 JNI 调用（request_storage_permission 命令）。
   */
  fun requestStorageAccess() {
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
      // 1) 带包名的直达页（各厂商 ROM 大多支持）
      try {
        startActivity(
          Intent(
            Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION,
            Uri.parse("package:$packageName")
          ).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        )
        return
      } catch (_: Exception) {
      }
      // 2) 通用「所有文件访问」列表页兜底
      try {
        startActivity(
          Intent(Settings.ACTION_MANAGE_ALL_FILES_ACCESS_PERMISSION)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        )
        return
      } catch (_: Exception) {
      }
    }
    // 3) Android 10-（或 ROM 连设置页都没有时）运行时弹窗
    ActivityCompat.requestPermissions(
      this,
      arrayOf(
        Manifest.permission.WRITE_EXTERNAL_STORAGE,
        Manifest.permission.READ_EXTERNAL_STORAGE
      ),
      42
    )
  }
}
