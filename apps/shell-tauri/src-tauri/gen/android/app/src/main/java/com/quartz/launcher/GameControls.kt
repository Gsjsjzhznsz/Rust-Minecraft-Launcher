package com.quartz.launcher

import android.app.AlertDialog
import android.content.Context
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.content.res.ColorStateList
import android.graphics.Path
import android.graphics.RectF
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.view.animation.DecelerateInterpolator
import android.text.Editable
import android.text.TextWatcher
import android.view.Gravity
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.view.WindowInsets
import android.view.inputmethod.InputMethodManager
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.SeekBar
import android.widget.TextView
import org.json.JSONObject

/**
 * 游戏内虚拟控制层（v0.1.5，v0.2.3 布局重排）：<br>
 * - 菜单模式（未 grab）：仅左上系统键 + 顶部功能键 + 虚拟光标；移动/动作/热键全部隐藏（对标 FCL）；<br>
 * - 游戏内（grab）：左下方向键（W/A/S/D）+ 疾跑（双击 W）；右下动作键：跳跃、潜行、丢弃（Q）、副手（F）、「按住攻击」；<br>
 * - 底部中央：热键 1-9 + 滚轮 ▲▼ 横排（避开 MC 自绘热栏与系统手势条）；<br>
 * - 左上系统键：疾跑开关、F3 调试、F5 视角、中键（选取方块）；<br>
 * - 顶部右侧：Esc（暂停）、E（背包）、T（聊天）、键盘、灵敏度；<br>
 * - 虚拟光标可视化（未 grab 菜单模式）：跟随触摸移动的鼠标箭头；<br>
 * - 系统栏避让：容器按 WindowInsets 打 padding（状态栏/手势条/刘海不遮挡按键）。<br>
 * v0.2.3 修复：热键列与动作键在右缘重叠、滚轮列与左上系统键重叠、初始未隐藏
 * grab 专用控件 —— 实机截图确认的三处「按键错位」。全部按键经 GameIpc
 * （Messenger IPC）-> :game 进程桥 -> LWJGL 键回调进入游戏。
 */
class GameControls(
    context: Context,
    private val gameView: GameView?
) : FrameLayout(context) {

    var onVirtualMouseChanged: ((Boolean) -> Unit)? = null
    var onSensitivityChanged: ((Float, Float) -> Unit)? = null
    private var virtualMouseOverride: Boolean? = null

    private val hiddenInput: EditText
    private var holdLeft = false
    private var sprinting = false
    private var lastWDownAt = 0L
    private var wDown = false

    // ---- v0.2.41 JSON 布局（用户裁定「参考 FCL 和 ZL2 升级控件系统」）----
    // 经典流式布局（本文件 init 直绘）保留为内置兜底；active.json 指向的
    // 布局库 JSON（Rust quartz_core::controls 唯一权威）成功加载后整体切换
    // 为绝对定位渲染，坐标按 1280x720 逻辑画布等比缩放。
    private val classicViews = mutableListOf<View>()
    private data class LayoutBtnEntry(
        val view: View,
        val visibility: String,
        val layer: String?,
        val isGuiToggle: Boolean,
        val swipeable: Boolean,
        val onSwipePress: (() -> Unit)?,
        val onSwipeRelease: (() -> Unit)?,
    )
    /** JSON 布局按钮表——非空即 JSON 模式。 */
    private val layoutButtons = mutableListOf<LayoutBtnEntry>()
    private var activeLayout: JSONObject? = null
    private var layoutCanvasW = 1280
    private var layoutCanvasH = 720
    /** true 表示已通过 Rust 原协议运行时按真机物理像素+安全区精确求值，无需再二次缩放。 */
    private var viewportExact = false
    private var lastResolvedW = 0
    private var lastResolvedH = 0
    private var lastResolvedSafe = intArrayOf(0, 0, 0, 0)
    /** 图层 / 抽屉可见性表（layerId -> visible）。 */
    private val layerVisible = mutableMapOf<String, Boolean>()
    /** 一键隐藏全部控件开关（gui_toggle）。 */
    private var guiHidden = false
    /** 虚拟鼠标开关按钮引用集合（同步刷新文案与高亮态）。 */
    private val mouseToggleViews = mutableListOf<TextView>()
    /** 当前 swipeable 滑动连按激活项。 */
    private var activeSwipeEntry: LayoutBtnEntry? = null
    /** mouse hold / key toggle 锁定状态。 */
    private val holdStates = mutableMapOf<Int, Boolean>()
    private val toggleKeyStates = mutableMapOf<String, Boolean>()

    /** 虚拟光标视图（未 grab 菜单模式显示）。 */
    private val cursorView: View
    /** 光标是否已跟随过触摸（跟随过就不再被 insets 变化重新居中）。 */
    private var cursorFollowed = false
    /** 底部中央热键横排（1-9 + 滚轮 ▲▼，仅 grab 模式显示）。 */
    private val hotbarRow: LinearLayout
    /** 移动键（v0.2.42 = 摇杆 JoystickView；仅 grab 模式显示）。 */
    private val dpad: View
    /** 右下动作键（跳跃/潜行/丢弃/副手/攻击，仅 grab 模式显示）。 */
    private val actions: LinearLayout

    // ---- v0.2.43 -> v0.3.0 游戏内悬浮球 + FCL/ZL2 融合菜单 ----
    // 采用安全区归一化坐标（0..1）+ TOP|START 零边距定位，彻底消除 insets/旋转/
    // Gravity 混用导致的偏移；支持磁吸贴边、闲置半隐、位置锁定与实时参数滑块。
    private lateinit var menuBackdrop: View
    private lateinit var menuBall: QuartzFloatingBallView
    private lateinit var menuPanel: LinearLayout
    private var ballConfig = ControlLayoutStore.FloatingBallConfig()
    private var ballDragging = false
    private var ballTucked = false
    private val ballIdleHandler = Handler(Looper.getMainLooper())
    private val ballIdleRunnable = Runnable { applyBallIdleHide() }
    private val layoutBaseAlphas = mutableMapOf<View, Float>()

    // 菜单内动态状态控件引用（展开或状态变化时同步刷新）
    private var menuModeBadge: TextView? = null
    private var menuHideBtn: TextView? = null
    private var menuVmBtn: TextView? = null
    private var menuGrabBtn: TextView? = null
    private var menuSprintBtn: TextView? = null
    private var menuHoldBtn: TextView? = null
    private var menuSnapBtn: TextView? = null
    private var menuAutoHideBtn: TextView? = null
    private var menuLockBtn: TextView? = null
    private var menuLookLabel: TextView? = null
    private var menuLookSeek: SeekBar? = null
    private var menuCursorLabel: TextView? = null
    private var menuCursorSeek: SeekBar? = null
    private var menuOpacityLabel: TextView? = null
    private var menuOpacitySeek: SeekBar? = null

    init {
        // v0.2.9：光标允许画进 padding 区（状态栏/手势条上层），边缘触摸不裁剪
        clipChildren = false
        clipToPadding = false
        setWillNotDraw(true)

        // ---- 隐藏输入框（软键盘文本 -> sendChar）----
        hiddenInput = EditText(context).apply {
            layoutParams = LayoutParams(1, 1)
            alpha = 0f
            isCursorVisible = false
            addTextChangedListener(object : TextWatcher {
                override fun beforeTextChanged(s: CharSequence?, a: Int, b: Int, c: Int) {}
                override fun onTextChanged(s: CharSequence?, a: Int, b: Int, c: Int) {}
                override fun afterTextChanged(s: Editable?) {
                    val text = s?.toString() ?: return
                    if (text.isNotEmpty()) {
                        for (ch in text) {
                            GameIpc.char(ch.code, 0)
                        }
                        setText("")
                    }
                }
            })
        }
        addView(hiddenInput)

        // ---- 虚拟光标（菜单模式常驻，跟随 GameView 触摸）----
        cursorView = CursorArrow(context).apply {
            layoutParams = LayoutParams(dp(28), dp(28))
            translationX = (resources.displayMetrics.widthPixels - dp(28)) / 2f
            translationY = (resources.displayMetrics.heightPixels - dp(28)) / 2f
            elevation = dp(8).toFloat()
        }
        addView(cursorView)

        // ---- 系统栏避让：容器 padding = 系统窗口 insets（状态栏/手势条/刘海）----
        setOnApplyWindowInsetsListener { v, insets ->
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                val bars = insets.getInsets(
                    WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout()
                )
                v.setPadding(bars.left, bars.top, bars.right, bars.bottom)
            } else {
                @Suppress("DEPRECATION")
                v.setPadding(
                    insets.systemWindowInsetLeft,
                    insets.systemWindowInsetTop,
                    insets.systemWindowInsetRight,
                    insets.systemWindowInsetBottom
                )
            }
            // v0.2.9：padding 变化会平移光标（子视图位置 = padding + translation），
            // 用户尚未触摸时重新居中一次；已跟随触摸则不扰动
            if (!cursorFollowed && cursorView.visibility == View.VISIBLE) centerCursor()
            if (activeLayout != null && width >= 320 && height >= 200) {
                post { repositionLayoutButtons() }
            }
            post {
                applyBallNormalizedPosition(animate = false)
                layoutMenuPanel()
            }
            insets
        }

        // ---- 顶部右侧功能键 ----
        val topRow = row().apply {
            gravity = Gravity.TOP or Gravity.END
            layoutParams = LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT
            )
            setPadding(0, dp(8), dp(8), 0)
        }
        topRow.addView(button("Esc", KeyEvent.KEYCODE_ESCAPE, small = true))
        topRow.addView(button("背包", KeyEvent.KEYCODE_E, small = true))
        topRow.addView(button("聊天", KeyEvent.KEYCODE_T, small = true))
        topRow.addView(imeButton(small = true))
        topRow.addView(mouseToggleButton(small = true))
        topRow.addView(sensButton())
        addView(topRow)
        classicViews.add(topRow)

        // ---- 左上系统键（疾跑/调试/视角/中键）----
        val sysCol = LinearLayout(context).apply {
            orientation = LinearLayout.VERTICAL
            layoutParams = LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
                Gravity.TOP or Gravity.START
            )
            setPadding(dp(8), dp(8), 0, 0)
        }
        sysCol.addView(sprintToggle())
        sysCol.addView(button("调试", KeyEvent.KEYCODE_F3, small = true))
        sysCol.addView(button("视角", KeyEvent.KEYCODE_F5, small = true))
        sysCol.addView(pickButton())
        addView(sysCol)
        classicViews.add(sysCol)

        // ---- 左下方向键（W 双击 = 疾跑；仅 grab 模式显示）----
        // v0.2.42：默认移动键 = 摇杆（用户裁定「默认控件 wasd 改成摇杆」，FCL
        // 同款）。WASD 十字保留在布局库预设（设置→控制管理→预设库→Pojav 经典）。
        // dpad 字段类型为 View：JSON 布局缺省 / classic 时指向本摇杆，
        // setGrabbed 的显隐逻辑不变。
        val stick = JoystickView(context)
        // v0.2.43：显式 128dp 底盘（此前 WRAP_CONTENT 且 JoystickView 无
        // onMeasure → View.getDefaultSize 对 AT_MOST 返回 specSize，直接
        // 铺满整个内容区，实机摇杆占屏 86% —— 用户实测「摇杆太大」）。
        stick.layoutParams = LayoutParams(dp(128), dp(128), Gravity.BOTTOM or Gravity.START).apply {
            leftMargin = dp(8)
            bottomMargin = dp(10)
        }
        dpad = stick
        addView(dpad)
        classicViews.add(dpad)

        // ---- 右下动作键（仅 grab 模式显示）----
        actions = LinearLayout(context).apply {
            orientation = LinearLayout.VERTICAL
            gravity = Gravity.END
            layoutParams = LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
                Gravity.BOTTOM or Gravity.END
            )
            setPadding(0, 0, dp(10), dp(12))
        }
        actions.addView(button("跳跃", KeyEvent.KEYCODE_SPACE, wide = true))
        actions.addView(button("潜行", KeyEvent.KEYCODE_SHIFT_LEFT, wide = true))
        actions.addView(row().apply {
            addView(button("丢弃", KeyEvent.KEYCODE_Q, small = true))
            addView(button("副手", KeyEvent.KEYCODE_F, small = true))
        })
        actions.addView(holdButton())
        addView(actions)
        classicViews.add(actions)

        // ---- 底部中央热键横排（1-9 + 滚轮 ▲▼，仅 grab 模式显示）----
        // 旧版为右缘竖排热键列 + 左缘竖排滚轮列，与右下动作键/左上系统键重叠
        //（实机截图确认），且底部贴边被手势条遮挡 —— 合并为底中央横排，
        // 抬高避开 MC 自绘热栏。
        hotbarRow = LinearLayout(context).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            layoutParams = FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
                Gravity.BOTTOM or Gravity.CENTER_HORIZONTAL
            ).apply {
                bottomMargin = dp(64) // 抬过 MC 自绘热栏（22 gui px × 缩放）
            }
        }
        hotbarRow.addView(wheelButton("▲", +1.0))
        for (n in 1..9) {
            hotbarRow.addView(digitButton(n))
        }
        hotbarRow.addView(wheelButton("▼", -1.0))
        addView(hotbarRow)
        classicViews.add(hotbarRow)

        // ---- v0.2.41：尝试切换到控件库 JSON 布局（失败静默走经典布局）----
        tryApplyJsonLayout()

        // ---- 初始为菜单模式：光标可见，grab 专用控件全部隐藏 ----
        // 此前仅靠游戏 grab 回调切换，主菜单阶段从未回调 → 热键/滚轮列
        // 以默认 VISIBLE 状态叠在菜单上（实机截图确认）。
        setGrabbed(false)

        // ---- v0.3.0：悬浮球 + FCL/ZL2 融合菜单（最后加入保证 Z 序置顶）----
        ballConfig = ControlLayoutStore.readFloatingBallConfig(context)
        menuBackdrop = View(context).apply {
            setBackgroundColor(0x6606080D)
            layoutParams = LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT
            )
            elevation = dp(11).toFloat()
            visibility = View.GONE
            setOnClickListener { setMenuPanelOpen(false) }
        }
        menuPanel = buildMenuPanel()
        menuBall = makeMenuBall()
        addView(menuBackdrop)
        addView(menuPanel)
        addView(menuBall)
        applyControlsOpacity()
        post {
            applyBallNormalizedPosition(animate = false)
            layoutMenuPanel()
            scheduleBallIdleHide()
        }
    }

    override fun onSizeChanged(w: Int, h: Int, oldw: Int, oldh: Int) {
        super.onSizeChanged(w, h, oldw, oldh)
        // v0.2.41：JSON 布局按钮坐标按新内容区重算（画布等比缩放）
        if (activeLayout != null && w > 0 && h > 0) {
            repositionLayoutButtons()
        }
        if (w > 0 && h > 0) {
            applyBallNormalizedPosition(animate = false)
            layoutMenuPanel()
        }
        if (cursorView.visibility != View.VISIBLE) return
        if (!cursorFollowed) {
            // 光标初始居中（横屏旋转后也随新尺寸重算）
            centerCursor()
        } else {
            // v0.2.10：已跟随过的光标按新旧尺寸比例重映射并夹取回屏幕，
            // 防止 ROM 瞬时旋转/insets 变化后指针留在旧坐标 —— 绝对位置超出
            // 新尺寸 = 光标画到屏外（用户体感「虚拟鼠标在下方屏幕不显示」）
            remapCursor(oldw, oldh)
        }
    }

    /** v0.2.10：尺寸变化时把已跟随光标按中心点比例重映射到新 bounds。 */
    private fun remapCursor(oldw: Int, oldh: Int) {
        val cw = cursorView.layoutParams.width
        val ch = cursorView.layoutParams.height
        if (oldw <= 0 || oldh <= 0 || width <= 0 || height <= 0) {
            clampCursor()
            return
        }
        val absX = paddingLeft + cursorView.translationX + cw / 2f
        val absY = paddingTop + cursorView.translationY + ch / 2f
        val nx = absX * width / oldw
        val ny = absY * height / oldh
        cursorView.translationX = nx - cw / 2f - paddingLeft
        cursorView.translationY = ny - ch / 2f - paddingTop
        clampCursor()
    }

    /**
     * v0.2.10：把光标夹取回容器可见范围（绝对坐标 [0, width-cw]）。
     * v0.2.9 起光标允许画进 insets padding 区（clipChildren=false），因此
     * 这里夹取的是整屏 bounds 而非 padding 内容区 —— 只保证不出屏。
     */
    private fun clampCursor() {
        val cw = cursorView.layoutParams.width
        val ch = cursorView.layoutParams.height
        val minTX = -paddingLeft.toFloat()
        val maxTX = (width - cw - paddingLeft).toFloat().coerceAtLeast(minTX)
        val minTY = -paddingTop.toFloat()
        val maxTY = (height - ch - paddingTop).toFloat().coerceAtLeast(minTY)
        cursorView.translationX = cursorView.translationX.coerceIn(minTX, maxTX)
        cursorView.translationY = cursorView.translationY.coerceIn(minTY, maxTY)
    }

    /** 光标居中于容器 bounds：子视图位置 = padding + translation，须扣 padding。 */
    private fun centerCursor() {
        cursorView.translationX = (width - cursorView.layoutParams.width) / 2f - paddingLeft
        cursorView.translationY = (height - cursorView.layoutParams.height) / 2f - paddingTop
    }

    /** 当前控件层生效的 grab 状态（Java 版跟随 GameHost.grabbed；Sunrise 版随虚拟鼠标开关同步）。 */
    private var isGrabbedState: Boolean = false

    /** grab 状态切换：菜单模式显示光标，游戏内反之。
     *  v0.2.41：JSON 布局模式下按每个按钮的 visibility（menu/game/both）显隐；
     *  经典模式维持原三组容器开关。 */
    fun setGrabbed(grabbed: Boolean) {
        isGrabbedState = grabbed
        val vmOn = gameView?.virtualMouseEnabled
            ?: virtualMouseOverride
            ?: ControlLayoutStore.readVirtualMouseEnabled(context)
        cursorView.visibility = if (!grabbed && vmOn) View.VISIBLE else View.GONE
        refreshButtonVisibilities(grabbed)
        if (::menuPanel.isInitialized && menuPanel.visibility == View.VISIBLE) {
            refreshMenuPanelState()
        }
        // 始终保持容器 alpha = 1f，避免 Android 在 SurfaceView 上方创建全屏离屏合成层导致虚拟鼠标开启后画面发白
    }

    /** 刷新所有控件显隐（综合 grab 状态、图层/抽屉状态、guiHidden 开关）。 */
    private fun refreshButtonVisibilities(grabbed: Boolean = isGrabbedState) {
        if (layoutButtons.isNotEmpty()) {
            for (entry in layoutButtons) {
                if (guiHidden && !entry.isGuiToggle) {
                    entry.view.visibility = View.GONE
                    continue
                }
                val layerOk = entry.layer == null || (layerVisible[entry.layer] ?: true)
                val modeOk = when (entry.visibility) {
                    "menu" -> !grabbed
                    "game" -> grabbed
                    else -> true
                }
                entry.view.visibility = if (layerOk && modeOk) View.VISIBLE else View.GONE
            }
        } else {
            hotbarRow.visibility = if (!guiHidden && grabbed) View.VISIBLE else View.GONE
            dpad.visibility = if (!guiHidden && grabbed) View.VISIBLE else View.GONE
            actions.visibility = if (!guiHidden && grabbed) View.VISIBLE else View.GONE
        }
    }

    /** 同步虚拟鼠标开/关状态到光标与所有开关按钮。 */
    fun syncVirtualMouseState(enabled: Boolean) {
        cursorView.visibility = if (!isGrabbedState && enabled) View.VISIBLE else View.GONE
        for (tv in mouseToggleViews) {
            val base = (tv.tag as? String) ?: "鼠标"
            tv.text = if (enabled) "$base·开" else "$base·关"
            tv.background = keyStyle(active = enabled)
        }
        refreshMenuPanelState()
    }

    /** 切换虚拟鼠标（开=触控板相对拖动+轻点点击；关=直接触碰）并持久化。 */
    fun toggleVirtualMouse() {
        val current = gameView?.virtualMouseEnabled
            ?: virtualMouseOverride
            ?: ControlLayoutStore.readVirtualMouseEnabled(context)
        val next = !current
        virtualMouseOverride = next
        gameView?.virtualMouseEnabled = next
        ControlLayoutStore.writeVirtualMouseEnabled(context, next)
        syncVirtualMouseState(next)
        onVirtualMouseChanged?.invoke(next)
    }

    private fun mouseToggleButton(label: String = "鼠标", small: Boolean = false): TextView {
        val enabled = gameView?.virtualMouseEnabled ?: ControlLayoutStore.readVirtualMouseEnabled(context)
        val view = baseButton(if (enabled) "$label·开" else "$label·关", small = small)
        view.tag = label
        view.background = keyStyle(active = enabled)
        view.setOnClickListener { toggleVirtualMouse() }
        mouseToggleViews.add(view)
        return view
    }

    /**
     * GameView 未 grab 触摸 -> 光标位置（虚拟鼠标模式相对拖动 / 关闭时隐藏）。
     *
     * v0.2.9 修复（实机：下半屏/右缘光标消失）：x/y 是 GameView 全屏坐标，
     * 而 cursorView 挂在本容器的 insets padding 内容区 —— FrameLayout 子视图
     * 位置 = padding + translation，不扣 padding 则指针被状态栏/挖孔/手势条
     * insets 整体偏移，触摸越靠下/靠右越偏，到底部直接越界出屏（叠加默认
     * clipChildren 裁剪 = 指针消失）。扣除 padding 后坐标 1:1 对齐触摸点。
     */
    fun moveCursor(x: Float, y: Float) {
        if (isGrabbedState) return
        cursorFollowed = true
        cursorView.translationX = x - dp(28) / 2f - paddingLeft
        cursorView.translationY = y - dp(2) - paddingTop
    }

    // =====================================================================
    // v0.2.41 控件库 JSON 布局渲染（quartz_core::controls 契约；坐标按
    // canvas（默认 1280x720）→ 内容区等比缩放，跨机型所见即所得）
    // =====================================================================

    private fun resolveLayoutForCurrentViewport(): Boolean {
        val w = width
        val h = height
        if (w < 320 || h < 200) return false
        val safe = intArrayOf(paddingLeft, paddingTop, paddingRight, paddingBottom)
        if (viewportExact && w == lastResolvedW && h == lastResolvedH && safe.contentEquals(lastResolvedSafe)) {
            return false
        }
        val pair = ControlLayoutStore.loadActiveLayoutForViewport(
            context, w, h, resources.displayMetrics.density,
            paddingLeft, paddingTop, paddingRight, paddingBottom
        ) ?: return false
        val (layout, exact) = pair
        val buttons = ControlLayoutStore.parseButtons(layout)
        if (buttons.isEmpty()) return false
        val canvas = layout.optJSONArray("canvas")
        layoutCanvasW = canvas?.optInt(0, 1280)?.coerceAtLeast(320) ?: 1280
        layoutCanvasH = canvas?.optInt(1, 720)?.coerceAtLeast(200) ?: 720
        val oldLayerState = layerVisible.toMap()
        layerVisible.clear()
        layerVisible.putAll(ControlLayoutStore.parseLayerDefaults(layout))
        for ((k, v) in oldLayerState) {
            if (layerVisible.containsKey(k)) layerVisible[k] = v
        }
        activeLayout = layout
        viewportExact = exact
        lastResolvedW = w
        lastResolvedH = h
        lastResolvedSafe = safe
        return true
    }

    private fun defaultBedrockLayout(): JSONObject = JSONObject(
        """
{
  "id": "default",
  "name": "基岩新触控（TouchController）",
  "canvas": [1280, 720],
  "layers": [
    { "id": "tools", "name": "快捷工具栏", "defaultVisible": false }
  ],
  "buttons": [
    { "id": "esc_m",   "kind": "key",     "key": 256, "label": "返回",   "x": 14,   "y": 12,  "w": 56,  "h": 38, "visibility": "menu", "cornerRadius": 19, "opacity": 0.88 },
    { "id": "mouse_m", "kind": "special", "action": "mouse_toggle", "label": "鼠标", "x": 1126, "y": 12, "w": 68, "h": 38, "visibility": "menu", "cornerRadius": 19, "opacity": 0.88 },
    { "id": "ime_m",   "kind": "special", "action": "ime", "label": "键盘", "x": 1202, "y": 12, "w": 62, "h": 38, "visibility": "menu", "cornerRadius": 19, "opacity": 0.88 },

    { "id": "pause",    "kind": "key",     "key": 256, "label": "暂停", "x": 500, "y": 12, "w": 52, "h": 36, "visibility": "game", "cornerRadius": 18, "opacity": 0.84 },
    { "id": "chat",     "kind": "key",     "key": 84,  "label": "聊天", "x": 560, "y": 12, "w": 52, "h": 36, "visibility": "game", "cornerRadius": 18, "opacity": 0.84 },
    { "id": "persp",    "kind": "key",     "key": 294, "label": "视角", "x": 620, "y": 12, "w": 52, "h": 36, "visibility": "game", "cornerRadius": 18, "opacity": 0.84 },
    { "id": "tools",    "kind": "special", "action": "layer_toggle", "targetLayer": "tools", "label": "工具", "x": 680, "y": 12, "w": 56, "h": 36, "visibility": "game", "cornerRadius": 18, "opacity": 0.84 },
    { "id": "gui_hide", "kind": "special", "action": "gui_toggle", "label": "隐藏", "x": 744, "y": 12, "w": 46, "h": 36, "visibility": "game", "cornerRadius": 18, "opacity": 0.78 },

    { "id": "offh",   "kind": "key",     "key": 70,  "label": "副手",   "x": 380, "y": 56,  "w": 56, "h": 36, "visibility": "game", "layer": "tools", "cornerRadius": 14, "opacity": 0.86 },
    { "id": "drop",   "kind": "key",     "key": 81,  "label": "丢弃",   "x": 444, "y": 56,  "w": 56, "h": 36, "visibility": "game", "layer": "tools", "cornerRadius": 14, "opacity": 0.86 },
    { "id": "pick",   "kind": "special", "action": "pick", "label": "取方", "x": 508, "y": 56, "w": 56, "h": 36, "visibility": "game", "layer": "tools", "cornerRadius": 14, "opacity": 0.86 },
    { "id": "debug",  "kind": "key",     "key": 292, "label": "F3",     "x": 572, "y": 56,  "w": 52, "h": 36, "visibility": "game", "layer": "tools", "cornerRadius": 14, "opacity": 0.86 },
    { "id": "tab",    "kind": "key",     "key": 258, "label": "列表",   "x": 632, "y": 56,  "w": 56, "h": 36, "visibility": "game", "layer": "tools", "cornerRadius": 14, "opacity": 0.86 },
    { "id": "hud",    "kind": "key",     "key": 290, "label": "HUD",    "x": 696, "y": 56,  "w": 54, "h": 36, "visibility": "game", "layer": "tools", "cornerRadius": 14, "opacity": 0.86 },
    { "id": "shot",   "kind": "key",     "key": 291, "label": "截图",   "x": 758, "y": 56,  "w": 56, "h": 36, "visibility": "game", "layer": "tools", "cornerRadius": 14, "opacity": 0.86 },
    { "id": "ime_g",  "kind": "special", "action": "ime", "label": "键盘", "x": 822, "y": 56, "w": 56, "h": 36, "visibility": "game", "layer": "tools", "cornerRadius": 14, "opacity": 0.86 },
    { "id": "whu",    "kind": "scroll",  "scrollDelta": 1,  "label": "上格", "x": 512, "y": 98, "w": 56, "h": 34, "visibility": "game", "layer": "tools", "cornerRadius": 14, "opacity": 0.86 },
    { "id": "whd",    "kind": "scroll",  "scrollDelta": -1, "label": "下格", "x": 576, "y": 98, "w": 56, "h": 34, "visibility": "game", "layer": "tools", "cornerRadius": 14, "opacity": 0.86 },
    { "id": "sens_g", "kind": "special", "action": "sensitivity", "label": "灵敏度", "x": 640, "y": 98, "w": 68, "h": 34, "visibility": "game", "layer": "tools", "cornerRadius": 14, "opacity": 0.86 },
    { "id": "mouse_g","kind": "special", "action": "mouse_toggle", "label": "鼠标", "x": 716, "y": 98, "w": 64, "h": 34, "visibility": "game", "layer": "tools", "cornerRadius": 14, "opacity": 0.86 },

    { "id": "stick",  "kind": "joystick", "label": "摇杆", "x": 52, "y": 468, "w": 184, "h": 184, "visibility": "game", "forwardLock": true, "opacity": 0.88 },

    { "id": "jump",   "kind": "key",     "key": 32,  "label": "跳跃", "x": 1172, "y": 344, "w": 74, "h": 74, "visibility": "game", "passThrough": true, "cornerRadius": 37, "opacity": 0.86 },
    { "id": "sprint", "kind": "special", "action": "sprint", "label": "疾跑", "x": 1060, "y": 400, "w": 74, "h": 74, "visibility": "game", "cornerRadius": 37, "opacity": 0.84 },
    { "id": "sneak",  "kind": "key",     "key": 340, "label": "潜行", "x": 1172, "y": 458, "w": 74, "h": 74, "visibility": "game", "toggle": true, "cornerRadius": 37, "opacity": 0.86 },
    { "id": "atk",    "kind": "mouse",   "mouseButton": 0, "hold": false, "label": "攻击", "x": 1060, "y": 516, "w": 74, "h": 74, "visibility": "game", "passThrough": true, "cornerRadius": 37, "pressedBgColor": "#D9E11D48", "opacity": 0.86 },
    { "id": "use",    "kind": "mouse",   "mouseButton": 1, "hold": false, "label": "交互", "x": 1172, "y": 574, "w": 74, "h": 74, "visibility": "game", "passThrough": true, "cornerRadius": 37, "pressedBgColor": "#D9059669", "opacity": 0.86 },

    { "id": "hb1", "kind": "key", "key": 49, "label": "1", "x": 398, "y": 660, "w": 54, "h": 54, "visibility": "game", "swipeable": true, "cornerRadius": 4, "bgColor": "#14FFFFFF", "strokeColor": "#26FFFFFF", "pressedBgColor": "#6638BDF8", "textColor": "#45FFFFFF", "opacity": 0.72 },
    { "id": "hb2", "kind": "key", "key": 50, "label": "2", "x": 452, "y": 660, "w": 54, "h": 54, "visibility": "game", "swipeable": true, "cornerRadius": 4, "bgColor": "#14FFFFFF", "strokeColor": "#26FFFFFF", "pressedBgColor": "#6638BDF8", "textColor": "#45FFFFFF", "opacity": 0.72 },
    { "id": "hb3", "kind": "key", "key": 51, "label": "3", "x": 506, "y": 660, "w": 54, "h": 54, "visibility": "game", "swipeable": true, "cornerRadius": 4, "bgColor": "#14FFFFFF", "strokeColor": "#26FFFFFF", "pressedBgColor": "#6638BDF8", "textColor": "#45FFFFFF", "opacity": 0.72 },
    { "id": "hb4", "kind": "key", "key": 52, "label": "4", "x": 560, "y": 660, "w": 54, "h": 54, "visibility": "game", "swipeable": true, "cornerRadius": 4, "bgColor": "#14FFFFFF", "strokeColor": "#26FFFFFF", "pressedBgColor": "#6638BDF8", "textColor": "#45FFFFFF", "opacity": 0.72 },
    { "id": "hb5", "kind": "key", "key": 53, "label": "5", "x": 614, "y": 660, "w": 54, "h": 54, "visibility": "game", "swipeable": true, "cornerRadius": 4, "bgColor": "#14FFFFFF", "strokeColor": "#26FFFFFF", "pressedBgColor": "#6638BDF8", "textColor": "#45FFFFFF", "opacity": 0.72 },
    { "id": "hb6", "kind": "key", "key": 54, "label": "6", "x": 668, "y": 660, "w": 54, "h": 54, "visibility": "game", "swipeable": true, "cornerRadius": 4, "bgColor": "#14FFFFFF", "strokeColor": "#26FFFFFF", "pressedBgColor": "#6638BDF8", "textColor": "#45FFFFFF", "opacity": 0.72 },
    { "id": "hb7", "kind": "key", "key": 55, "label": "7", "x": 722, "y": 660, "w": 54, "h": 54, "visibility": "game", "swipeable": true, "cornerRadius": 4, "bgColor": "#14FFFFFF", "strokeColor": "#26FFFFFF", "pressedBgColor": "#6638BDF8", "textColor": "#45FFFFFF", "opacity": 0.72 },
    { "id": "hb8", "kind": "key", "key": 56, "label": "8", "x": 776, "y": 660, "w": 54, "h": 54, "visibility": "game", "swipeable": true, "cornerRadius": 4, "bgColor": "#14FFFFFF", "strokeColor": "#26FFFFFF", "pressedBgColor": "#6638BDF8", "textColor": "#45FFFFFF", "opacity": 0.72 },
    { "id": "hb9", "kind": "key", "key": 57, "label": "9", "x": 830, "y": 660, "w": 54, "h": 54, "visibility": "game", "swipeable": true, "cornerRadius": 4, "bgColor": "#14FFFFFF", "strokeColor": "#26FFFFFF", "pressedBgColor": "#6638BDF8", "textColor": "#45FFFFFF", "opacity": 0.72 },
    { "id": "bag", "kind": "key", "key": 69, "label": "•••", "x": 890, "y": 660, "w": 54, "h": 54, "visibility": "game", "cornerRadius": 10, "opacity": 0.86 }
  ]
}
        """.trimIndent()
    )

    private fun tryApplyJsonLayout() {
        val layout = ControlLayoutStore.loadActiveLayout(context) ?: defaultBedrockLayout()
        val buttons = ControlLayoutStore.parseButtons(layout)
        if (buttons.isEmpty()) return
        val canvas = layout.optJSONArray("canvas")
        layoutCanvasW = canvas?.optInt(0, 1280)?.coerceAtLeast(320) ?: 1280
        layoutCanvasH = canvas?.optInt(1, 720)?.coerceAtLeast(200) ?: 720
        layerVisible.clear()
        layerVisible.putAll(ControlLayoutStore.parseLayerDefaults(layout))
        activeLayout = layout
        viewportExact = false
        classicViews.forEach { removeView(it) }
        post {
            resolveLayoutForCurrentViewport()
            renderLayoutButtons()
        }
    }

    private fun layoutScale(): Float {
        val contentW = (width - paddingLeft - paddingRight).coerceAtLeast(1)
        val contentH = (height - paddingTop - paddingBottom).coerceAtLeast(1)
        return minOf(contentW / layoutCanvasW.toFloat(), contentH / layoutCanvasH.toFloat())
    }

    private fun renderLayoutButtons() {
        val layout = activeLayout ?: return
        val buttons = ControlLayoutStore.parseButtons(layout)
        layoutButtons.forEach { removeView(it.view) }
        layoutButtons.clear()
        layoutBaseAlphas.clear()
        val scale = layoutScale()
        val contentW = (width - paddingLeft - paddingRight).coerceAtLeast(1)
        val contentH = (height - paddingTop - paddingBottom).coerceAtLeast(1)
        for (b in buttons) {
            val entry = makeLayoutButton(b) ?: continue
            val view = entry.view
            val w = b.optInt("w", 56)
            val h = b.optInt("h", 50)
            view.layoutParams = if (viewportExact) {
                LayoutParams(w.coerceAtLeast(dp(22)), h.coerceAtLeast(dp(22))).apply {
                    leftMargin = (b.optInt("x", 0) - paddingLeft).coerceAtLeast(0)
                    topMargin = (b.optInt("y", 0) - paddingTop).coerceAtLeast(0)
                }
            } else {
                LayoutParams(scaledSize(w, scale), scaledSize(h, scale)).apply {
                    leftMargin = anchoredX(b.optInt("x", 0), w, scale, contentW)
                    topMargin = anchoredY(b.optInt("y", 0), h, scale, contentH)
                }
            }
            val baseAlpha = b.optDouble("opacity", 1.0).toFloat().coerceIn(0.1f, 1.0f)
            layoutBaseAlphas[view] = baseAlpha
            view.alpha = (baseAlpha * ballConfig.controlsOpacity).coerceIn(0.1f, 1.0f)
            view.elevation = dp(4).toFloat()
            addView(view)
            layoutButtons.add(entry)
        }
        bringMenuViewsToFront()
        setGrabbed(if (GameIpc.sunriseDirect) isGrabbedState else GameHost.grabbed)
    }

    private fun repositionLayoutButtons() {
        if (resolveLayoutForCurrentViewport()) {
            renderLayoutButtons()
            return
        }
        val scale = layoutScale()
        val buttons = ControlLayoutStore.parseButtons(activeLayout ?: return)
        if (buttons.size != layoutButtons.size) {
            renderLayoutButtons()
            return
        }
        val contentW = (width - paddingLeft - paddingRight).coerceAtLeast(1)
        val contentH = (height - paddingTop - paddingBottom).coerceAtLeast(1)
        for ((i, b) in buttons.withIndex()) {
            val v = layoutButtons[i].view
            val lp = v.layoutParams as? LayoutParams ?: continue
            val w = b.optInt("w", 56)
            val h = b.optInt("h", 50)
            if (viewportExact) {
                lp.width = w.coerceAtLeast(dp(22))
                lp.height = h.coerceAtLeast(dp(22))
                lp.leftMargin = (b.optInt("x", 0) - paddingLeft).coerceAtLeast(0)
                lp.topMargin = (b.optInt("y", 0) - paddingTop).coerceAtLeast(0)
            } else {
                lp.width = scaledSize(w, scale)
                lp.height = scaledSize(h, scale)
                lp.leftMargin = anchoredX(b.optInt("x", 0), w, scale, contentW)
                lp.topMargin = anchoredY(b.optInt("y", 0), h, scale, contentH)
            }
            v.layoutParams = lp
        }
    }

    /** v0.2.43：画布尺寸→像素。此前最小值是裸像素 24px，高分屏上 46 画布
     *  单位的按钮仅约 69px（≈23dp）—— 又小又难点；改为 dp 兑底保证可触。 */
    private fun scaledSize(units: Int, scale: Float): Int =
        (units * scale).toInt().coerceAtLeast(dp(26))

    /** v0.2.43：画布 x → 屏幕左缘距（三区锚定，兼容非 16:9 屏）。
     *  此前 scale=min 且统一左上角锚定：20:9 横屏上 1280 画布按屏高缩放后只
     *  占屏宽 80%，预设右下动作簇/顶部右侧 Esc 整体飘离屏幕右缘（用户实测
     *  「Pojav/FCL/ZL2 预设完全乱」）。新规则：元素中心 <25% 画布宽贴左缘，
     *  >75% 贴右缘，中间区随画布水平居中；边缘元素永远贴边。 */
    private fun anchoredX(x: Int, w: Int, scale: Float, contentW: Int): Int {
        val canvasW = layoutCanvasW
        val center = x + w / 2f
        val offset = ((contentW - canvasW * scale) / 2f).coerceAtLeast(0f)
        return when {
            center < canvasW * 0.25f -> (x * scale).toInt().coerceAtLeast(0)
            center > canvasW * 0.75f ->
                (contentW - (canvasW - x) * scale).toInt()
                    .coerceIn(0, (contentW - scaledSize(w, scale)).coerceAtLeast(0))
            else -> (offset + x * scale).toInt().coerceAtLeast(0)
        }
    }

    /** v0.2.43：画布 y → 屏幕上缘距。底部元素（y+h ≥ 85% 画布高）贴底缘，
     *  其余贴顶缘（预设底部热栏/动作键不再悬在半空）。 */
    private fun anchoredY(y: Int, h: Int, scale: Float, contentH: Int): Int {
        val canvasH = layoutCanvasH
        return if (y + h >= canvasH * 0.85f) {
            (contentH - (canvasH - y) * scale).toInt()
                .coerceIn(0, (contentH - scaledSize(h, scale)).coerceAtLeast(0))
        } else {
            (y * scale).toInt().coerceAtLeast(0)
        }
    }

    /** JSON 按钮 → LayoutBtnEntry（支持组合键、切换锁定、触摸穿透、滑动连按、抽屉/图层、快捷指令、自定义外观）。 */
    private fun makeLayoutButton(b: JSONObject): LayoutBtnEntry? {
        val id = b.optString("id", "btn")
        val label = b.optString("label", "?")
        val vis = b.optString("visibility", "both")
        val layer = b.optString("layer", "").ifBlank { null }
        val passThrough = b.optBoolean("passThrough", false)
        val swipeable = b.optBoolean("swipeable", false)
        val toggle = b.optBoolean("toggle", false)

        fun makeCustomDrawable(fill: Int, stroke: Int, widthPx: Int, cr: Double, radiiArr: org.json.JSONArray?): android.graphics.drawable.GradientDrawable {
            return android.graphics.drawable.GradientDrawable().apply {
                setColor(fill)
                if (radiiArr != null && radiiArr.length() == 4) {
                    val dens = resources.displayMetrics.density
                    val tl = (radiiArr.optDouble(0, 0.0).toFloat() * dens).coerceAtLeast(0f)
                    val tr = (radiiArr.optDouble(1, 0.0).toFloat() * dens).coerceAtLeast(0f)
                    val br = (radiiArr.optDouble(2, 0.0).toFloat() * dens).coerceAtLeast(0f)
                    val bl = (radiiArr.optDouble(3, 0.0).toFloat() * dens).coerceAtLeast(0f)
                    cornerRadii = floatArrayOf(tl, tl, tr, tr, br, br, bl, bl)
                } else {
                    cornerRadius = if (cr >= 0.0) (cr.toFloat() * resources.displayMetrics.density) else dp(16).toFloat()
                }
                if (widthPx > 0) setStroke(widthPx, stroke)
            }
        }

        fun applyCustomLook(v: TextView) {
            val bgHex = b.optString("bgColor", "").trim()
            val strokeHex = b.optString("strokeColor", "").trim()
            val textHex = b.optString("textColor", "").trim()
            val pBgHex = b.optString("pressedBgColor", "").trim()
            val pStrokeHex = b.optString("pressedStrokeColor", "").trim()
            val cr = b.optDouble("cornerRadius", -1.0)
            val radiiArr = b.optJSONArray("cornerRadii")
            val sw = b.optDouble("strokeWidth", -1.0)
            val ts = b.optDouble("textSize", -1.0)
            if (bgHex.isNotEmpty() || strokeHex.isNotEmpty() || pBgHex.isNotEmpty() || cr >= 0.0 || radiiArr != null || sw >= 0.0) {
                val fill = parseHexColor(bgHex) ?: 0xB8121824.toInt()
                val stroke = parseHexColor(strokeHex) ?: 0x52FFFFFF.toInt()
                val widthPx = if (sw >= 0.0) (sw.toFloat() * resources.displayMetrics.density).toInt() else dp(1)
                val normal = makeCustomDrawable(fill, stroke, widthPx, cr, radiiArr)
                if (pBgHex.isNotEmpty() || pStrokeHex.isNotEmpty()) {
                    val pFill = parseHexColor(pBgHex) ?: fill
                    val pStroke = parseHexColor(pStrokeHex) ?: stroke
                    val pressed = makeCustomDrawable(pFill, pStroke, widthPx, cr, radiiArr)
                    v.background = android.graphics.drawable.StateListDrawable().apply {
                        addState(intArrayOf(android.R.attr.state_pressed), pressed)
                        addState(intArrayOf(), normal)
                    }
                } else {
                    v.background = normal
                }
            }
            parseHexColor(textHex)?.let { v.setTextColor(it) }
            if (ts > 0.0) {
                v.setTextSize(android.util.TypedValue.COMPLEX_UNIT_SP, ts.toFloat().coerceIn(7f, 28f))
            }
        }

        fun extractTargetLayers(): List<String> {
            val list = mutableListOf<String>()
            val arr = b.optJSONArray("targetLayers")
            if (arr != null) {
                for (i in 0 until arr.length()) {
                    val s = arr.optString(i, "").trim()
                    if (s.isNotEmpty()) list.add(s)
                }
            }
            val single = b.optString("targetLayer", "").trim()
            if (single.isNotEmpty() && !list.contains(single)) list.add(single)
            return list
        }

        val extraActions = b.optJSONArray("extraActions")
        val longClickActions = b.optJSONArray("longClickActions")
        val doubleClickActions = b.optJSONArray("doubleClickActions")
        val fireExtra = { v: TextView -> executeActionList(extraActions, v) }
        val fireLong = if (longClickActions != null && longClickActions.length() > 0) {
            { v: TextView -> executeActionList(longClickActions, v) }
        } else null
        val fireDouble = if (doubleClickActions != null && doubleClickActions.length() > 0) {
            { v: TextView -> executeActionList(doubleClickActions, v) }
        } else null

        return when (b.optString("kind")) {
            "key" -> {
                val codes = ControlLayoutStore.extractKeyCodes(b)
                if (codes.isEmpty()) return null
                val view = baseButton(label)
                applyCustomLook(view)
                val pressAll = {
                    view.animate().scaleX(0.93f).scaleY(0.93f).setDuration(60).start()
                    for (k in codes) GameIpc.key(k, 0, 1, 0)
                    fireExtra(view)
                }
                val releaseAll = {
                    view.animate().scaleX(1f).scaleY(1f).setDuration(80).start()
                    for (k in codes.reversed()) GameIpc.key(k, 0, 0, 0)
                }
                if (toggle) {
                    view.setOnClickListener {
                        val on = !(toggleKeyStates[id] ?: false)
                        toggleKeyStates[id] = on
                        view.background = keyStyle(active = on)
                        if (on) pressAll() else releaseAll()
                    }
                } else if (b.optBoolean("doubleTapSprint", false) && codes.size == 1) {
                    view.setOnTouchListener(sprintKeyTouchListener(codes[0]))
                } else {
                    view.setOnTouchListener(
                        advancedTouchListener(
                            pressAll, releaseAll, passThrough, swipeable,
                            onLongClick = fireLong?.let { fn -> { fn(view) } },
                            onDoubleClick = fireDouble?.let { fn -> { fn(view) } },
                        )
                    )
                }
                LayoutBtnEntry(view, vis, layer, false, swipeable, pressAll, releaseAll)
            }
            "mouse" -> {
                val mb = b.optInt("mouseButton", 0)
                val view = baseButton(label)
                applyCustomLook(view)
                val pressM = {
                    view.animate().scaleX(0.93f).scaleY(0.93f).setDuration(60).start()
                    GameIpc.mouse(mb, 1, 0)
                }
                val releaseM = {
                    view.animate().scaleX(1f).scaleY(1f).setDuration(80).start()
                    GameIpc.mouse(mb, 0, 0)
                }
                if (b.optBoolean("hold", false) || toggle) {
                    view.setOnClickListener {
                        val on = !(holdStates[mb] ?: false)
                        holdStates[mb] = on
                        view.text = if (on) "$label·开" else label
                        view.background = keyStyle(active = on)
                        GameIpc.mouse(mb, if (on) 1 else 0, 0)
                    }
                } else {
                    view.setOnTouchListener(
                        advancedTouchListener(
                            { pressM(); fireExtra(view) }, releaseM, passThrough, swipeable,
                            onLongClick = fireLong?.let { fn -> { fn(view) } },
                            onDoubleClick = fireDouble?.let { fn -> { fn(view) } },
                        )
                    )
                }
                LayoutBtnEntry(view, vis, layer, false, swipeable, pressM, releaseM)
            }
            "scroll" -> {
                val d = b.optDouble("scrollDelta", 1.0)
                val view = baseButton(label)
                applyCustomLook(view)
                view.setOnClickListener { GameIpc.scroll(0.0, d) }
                LayoutBtnEntry(view, vis, layer, false, false, null, null)
            }
            "joystick" -> {
                val stick = JoystickView(context)
                stick.forwardLockEnabled = b.optBoolean("forwardLock", true)
                LayoutBtnEntry(stick, vis, layer, false, false, null, null)
            }
            "label" -> {
                val view = baseButton(label)
                applyCustomLook(view)
                view.isClickable = false
                view.isFocusable = false
                LayoutBtnEntry(view, vis, layer, false, false, null, null)
            }
            "drawer" -> {
                val targets = extractTargetLayers()
                val view = baseButton(label)
                applyCustomLook(view)
                view.setOnClickListener { toggleLayers(targets, view); fireExtra(view) }
                LayoutBtnEntry(view, vis, layer, false, false, null, null)
            }
            "special" -> {
                val act = b.optString("action")
                if (act == "mouse_toggle") {
                    val view = mouseToggleButton(label)
                    applyCustomLook(view)
                    return LayoutBtnEntry(view, vis, layer, false, false, null, null)
                }
                val view = baseButton(label)
                applyCustomLook(view)
                var isGuiToggle = false
                when (act) {
                    "ime" -> view.setOnClickListener { toggleIme() }
                    "sensitivity" -> view.setOnClickListener { showSensPanel() }
                    "sprint" -> view.setOnClickListener { toggleSprint(view) }
                    "pick" -> view.setOnClickListener { GameIpc.mouse(2, 1, 0); GameIpc.mouse(2, 0, 0) }
                    "menu" -> view.setOnClickListener { toggleMenuPanel() }
                    "gui_toggle" -> {
                        isGuiToggle = true
                        view.setOnClickListener {
                            guiHidden = !guiHidden
                            view.background = keyStyle(active = guiHidden)
                            refreshButtonVisibilities()
                        }
                    }
                    "send_text" -> {
                        val txt = b.optString("text", "")
                        val enter = b.optBoolean("sendEnter", true)
                        view.setOnClickListener { sendQuickText(txt, enter) }
                    }
                    "layer_toggle" -> {
                        val targets = extractTargetLayers()
                        view.setOnClickListener { toggleLayers(targets, view); fireExtra(view) }
                    }
                }
                LayoutBtnEntry(view, vis, layer, isGuiToggle, false, null, null)
            }
            else -> null
        }
    }

    /** 切换指定图层/抽屉可见性（支持多图层）。 */
    private fun toggleLayers(targets: List<String>, triggerView: TextView) {
        if (targets.isEmpty()) return
        for (t in targets) {
            layerVisible[t] = !(layerVisible[t] ?: false)
        }
        val next = layerVisible[targets[0]] ?: false
        triggerView.background = keyStyle(active = next)
        refreshButtonVisibilities()
    }

    /** 快捷发送文本/指令（游戏内自动开聊天栏输入并可选自动回车）。 */
    private fun sendQuickText(text: String, sendEnter: Boolean) {
        if (text.isEmpty()) return
        val sendChars = {
            for (ch in text) {
                GameIpc.char(ch.code, 0)
            }
            if (sendEnter) {
                postDelayed({
                    GameIpc.key(257, 0, 1, 0) // GLFW_KEY_ENTER
                    GameIpc.key(257, 0, 0, 0)
                }, 40)
            }
        }
        if (GameHost.grabbed) {
            // 先发 T 键（84）打开聊天栏，等待一帧后再逐字输入
            GameIpc.key(84, 0, 1, 0)
            GameIpc.key(84, 0, 0, 0)
            postDelayed(sendChars, 75)
        } else {
            sendChars()
        }
    }

    private fun parseHexColor(hex: String): Int? {
        if (!hex.startsWith("#") || (hex.length != 7 && hex.length != 9)) return null
        return try { Color.parseColor(hex) } catch (_: Exception) { null }
    }

    /** 执行多事件/复合动作列表（FCL/ZL2 原生多事件无损执行器）。 */
    private fun executeActionList(actions: org.json.JSONArray?, triggerView: TextView?) {
        if (actions == null || actions.length() == 0) return
        for (i in 0 until actions.length()) {
            val a = actions.optJSONObject(i) ?: continue
            when (a.optString("type")) {
                "key" -> {
                    val ks = a.optJSONArray("keys") ?: continue
                    val list = mutableListOf<Int>()
                    for (j in 0 until ks.length()) {
                        val code = ks.optInt(j, -1)
                        if (code in 32..348) list.add(code)
                    }
                    for (k in list) GameIpc.key(k, 0, 1, 0)
                    postDelayed({
                        for (k in list.reversed()) GameIpc.key(k, 0, 0, 0)
                    }, 45)
                }
                "mouse" -> {
                    val mb = a.optInt("button", 0)
                    GameIpc.mouse(mb, 1, 0)
                    postDelayed({ GameIpc.mouse(mb, 0, 0) }, 45)
                }
                "scroll" -> {
                    GameIpc.scroll(0.0, a.optDouble("delta", 1.0))
                }
                "sendText" -> {
                    sendQuickText(a.optString("text", ""), a.optBoolean("sendEnter", true))
                }
                "toggleLayers" -> {
                    val arr = a.optJSONArray("layers") ?: continue
                    val targets = mutableListOf<String>()
                    for (j in 0 until arr.length()) {
                        val id = arr.optString(j, "").trim()
                        if (id.isNotEmpty()) targets.add(id)
                    }
                    if (targets.isNotEmpty()) {
                        for (t in targets) layerVisible[t] = !(layerVisible[t] ?: false)
                        refreshButtonVisibilities()
                    }
                }
                "special" -> when (a.optString("action")) {
                    "ime" -> toggleIme()
                    "sensitivity" -> showSensPanel()
                    "sprint" -> triggerView?.let { toggleSprint(it) }
                    "pick" -> { GameIpc.mouse(2, 1, 0); GameIpc.mouse(2, 0, 0) }
                    "mouse_toggle" -> toggleVirtualMouse()
                    "menu" -> toggleMenuPanel()
                    "gui_toggle" -> {
                        guiHidden = !guiHidden
                        refreshButtonVisibilities()
                    }
                }
            }
        }
    }

    /** 统一高级触控监听器：支持触摸穿透（passThrough）+ 滑动连按（swipeable）+ 长按（400ms）+ 双击（300ms）。 */
    private fun advancedTouchListener(
        onPress: () -> Unit,
        onRelease: () -> Unit,
        passThrough: Boolean,
        swipeable: Boolean,
        onLongClick: (() -> Unit)? = null,
        onDoubleClick: (() -> Unit)? = null,
    ): View.OnTouchListener {
        var lastRawX = 0f
        var lastRawY = 0f
        var lastDownAt = 0L
        var longRunnable: Runnable? = null
        return View.OnTouchListener { v, ev ->
            when (ev.actionMasked) {
                MotionEvent.ACTION_DOWN -> {
                    lastRawX = ev.rawX
                    lastRawY = ev.rawY
                    val now = System.currentTimeMillis()
                    if (onDoubleClick != null && now - lastDownAt in 1..300) {
                        lastDownAt = 0L
                        onDoubleClick()
                    } else {
                        lastDownAt = now
                    }
                    if (onLongClick != null) {
                        longRunnable?.let { v.removeCallbacks(it) }
                        val r = Runnable { onLongClick() }
                        longRunnable = r
                        v.postDelayed(r, 400)
                    }
                    if (swipeable) {
                        val selfEntry = layoutButtons.find { it.view === v }
                        activeSwipeEntry = selfEntry
                    }
                    onPress()
                    true
                }
                MotionEvent.ACTION_MOVE -> {
                    val dx = ev.rawX - lastRawX
                    val dy = ev.rawY - lastRawY
                    lastRawX = ev.rawX
                    lastRawY = ev.rawY
                    if (passThrough && (dx != 0f || dy != 0f)) {
                        gameView?.dispatchPassThroughDelta(dx, dy)
                    }
                    if (swipeable) {
                        val hit = findSwipeTarget(ev.rawX, ev.rawY)
                        if (hit != null && hit !== activeSwipeEntry) {
                            activeSwipeEntry?.onSwipeRelease?.invoke()
                            activeSwipeEntry = hit
                            hit.onSwipePress?.invoke()
                        }
                    }
                    true
                }
                MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                    longRunnable?.let { v.removeCallbacks(it) }
                    longRunnable = null
                    if (swipeable && activeSwipeEntry != null) {
                        activeSwipeEntry?.onSwipeRelease?.invoke()
                        activeSwipeEntry = null
                    } else {
                        onRelease()
                    }
                    true
                }
                else -> false
            }
        }
    }

    private fun findSwipeTarget(rawX: Float, rawY: Float): LayoutBtnEntry? {
        val loc = IntArray(2)
        for (entry in layoutButtons) {
            if (!entry.swipeable || entry.view.visibility != View.VISIBLE) continue
            entry.view.getLocationOnScreen(loc)
            val l = loc[0].toFloat()
            val t = loc[1].toFloat()
            if (rawX >= l && rawX <= l + entry.view.width && rawY >= t && rawY <= t + entry.view.height) {
                return entry
            }
        }
        return null
    }

    /** 双击疾跑键（W 键 300ms 内二次按下 → Ctrl 按住）。 */
    private fun sprintKeyTouchListener(glfw: Int): View.OnTouchListener {
        return View.OnTouchListener { v, ev ->
            when (ev.actionMasked) {
                MotionEvent.ACTION_DOWN -> {
                    v.alpha = 0.6f
                    val now = System.currentTimeMillis()
                    if (!sprinting && now - lastWDownAt < 300) {
                        sprinting = true
                        GameIpc.key(341, 0, 1, 0) // GLFW_KEY_LEFT_CONTROL
                    }
                    lastWDownAt = now
                    wDown = true
                    GameIpc.key(glfw, 0, 1, 0)
                    true
                }
                MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                    v.alpha = 1f
                    wDown = false
                    GameIpc.key(glfw, 0, 0, 0)
                    if (sprinting) {
                        sprinting = false
                        GameIpc.key(341, 0, 0, 0)
                    }
                    true
                }
                else -> false
            }
        }
    }

    private fun row(): LinearLayout = LinearLayout(context).apply {
        orientation = LinearLayout.HORIZONTAL
    }

    private fun dp(v: Int): Int = (v * resources.displayMetrics.density).toInt()

    /** 现代毛玻璃质感按键样式（支持常态 / 按下高光 / 激活态切换）。 */
    private fun keyStyle(pressed: Boolean = false, active: Boolean = false): GradientDrawable =
        GradientDrawable().apply {
            val fill = when {
                active -> 0xCC0284C7.toInt()
                pressed -> 0xD91E293B.toInt()
                else -> 0xB8121824.toInt()
            }
            val stroke = when {
                active -> 0xCC7DD3FC.toInt()
                pressed -> 0xAA38BDF8.toInt()
                else -> 0x52FFFFFF.toInt()
            }
            setColor(fill)
            cornerRadius = dp(16).toFloat()
            setStroke((1.2f * resources.displayMetrics.density).toInt().coerceAtLeast(1), stroke)
        }

    private fun baseButton(label: String, wide: Boolean = false, small: Boolean = false): TextView {
        return TextView(context).apply {
            text = label
            gravity = Gravity.CENTER
            textSize = if (small) 11.5f else 13f
            letterSpacing = 0.02f
            setTextColor(0xFFF8FAFC.toInt())
            setShadowLayer(2f, 0f, 1f, 0x80000000.toInt())
            typeface = Typeface.create("sans-serif-medium", Typeface.BOLD)
            background = keyStyle()
            elevation = dp(2).toFloat()
            val w = when {
                wide -> dp(100)
                small -> dp(48)
                else -> dp(58)
            }
            val h = if (small) dp(42) else dp(52)
            layoutParams = LinearLayout.LayoutParams(w, h).apply {
                setMargins(dp(4), dp(4), dp(4), dp(4))
            }
        }
    }

    /** 按下/抬起键的按钮（毛玻璃高光 + 丝滑按压缩放反馈，长按持续）。 */
    private fun button(
        label: String,
        keycode: Int,
        wide: Boolean = false,
        small: Boolean = false,
        hide: Boolean = false
    ): View {
        val view = baseButton(label, wide, small)
        if (hide) view.visibility = View.GONE
        view.setOnTouchListener { v, ev ->
            when (ev.actionMasked) {
                MotionEvent.ACTION_DOWN -> {
                    v.background = keyStyle(pressed = true)
                    v.animate().scaleX(0.93f).scaleY(0.93f).setDuration(65).start()
                    forwardKey(keycode, 1)
                    true
                }
                MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                    v.background = keyStyle(pressed = false)
                    v.animate().scaleX(1f).scaleY(1f).setDuration(90).start()
                    forwardKey(keycode, 0)
                    true
                }
                else -> false
            }
        }
        return view
    }


    /** 疾跑开关（按住 Ctrl，配合方向键前进触发疾跑）。 */
    private fun sprintToggle(): View {
        val view = baseButton("疾跑", small = true)
        view.setOnClickListener { toggleSprint(view as TextView) }
        return view
    }

    /** v0.2.41：疾跑 toggle 动作（经典按钮与 JSON special:sprint 共用）。 */
    private fun toggleSprint(tv: TextView) {
        sprinting = !sprinting
        tv.text = if (sprinting) "疾跑中" else "疾跑"
        tv.background = keyStyle(active = sprinting)
        tv.animate().scaleX(if (sprinting) 0.96f else 1f).scaleY(if (sprinting) 0.96f else 1f).setDuration(80).start()
        forwardKey(KeyEvent.KEYCODE_CTRL_LEFT, if (sprinting) 1 else 0)
    }

    /** 中键（选取方块）。 */
    private fun pickButton(): View {
        val view = baseButton("取方", small = true)
        view.setOnClickListener { GameIpc.mouse(2, 1, 0); GameIpc.mouse(2, 0, 0) }
        return view
    }

    /** 热键栏数字键（按下发数字键 click）。 */
    private fun digitButton(n: Int): View {
        val view = baseButton(n.toString(), small = true)
        view.layoutParams = (view.layoutParams as LinearLayout.LayoutParams).apply {
            setMargins(dp(3), dp(3), dp(3), dp(3))
        }
        view.setOnClickListener {
            val glfw = GlfwKeys.toGlfwKey(KeyEvent.KEYCODE_0 + n)
            if (glfw != 0) {
                GameIpc.key(glfw, 0, 1, 0)
                GameIpc.key(glfw, 0, 0, 0)
            }
        }
        return view
    }

    /** 滚轮按钮（▲=上滚热键栏 +1，▼=-1；MC 滚轮方向：dy<0 为下一切换）。 */
    private fun wheelButton(label: String, dir: Double): View {
        val view = baseButton(label, small = true)
        view.setOnClickListener { GameIpc.scroll(0.0, dir) }
        return view
    }

    /** 「按住攻击」开关：开启期间持续按住左键（挖掘/攻击）。 */
    private fun holdButton(): View {
        val view = baseButton("攻击开", wide = true)
        view.setOnClickListener {
            holdLeft = !holdLeft
            (view as TextView).text = if (holdLeft) "攻击关" else "攻击开"
            GameIpc.mouse(0, if (holdLeft) 1 else 0, 0)
        }
        return view
    }

    /** 键盘开关：唤起/收起软键盘（聊天/合成台文本输入）。 */
    private fun imeButton(small: Boolean = false): View {
        val view = baseButton("键盘", small = small)
        view.setOnClickListener { toggleIme() }
        return view
    }

    /** v0.2.41：软键盘 toggle 动作（经典按钮与 JSON special:ime 共用）。 */
    private fun toggleIme() {
        val imm = context.getSystemService(Context.INPUT_METHOD_SERVICE) as? InputMethodManager
        if (hiddenInput.visibility == View.VISIBLE) {
            hiddenInput.visibility = View.GONE
            imm?.hideSoftInputFromWindow(hiddenInput.windowToken, 0)
        } else {
            hiddenInput.visibility = View.VISIBLE
            hiddenInput.requestFocus()
            imm?.showSoftInput(hiddenInput, InputMethodManager.SHOW_IMPLICIT)
        }
    }

    /** 灵敏度按钮（经典按钮与 JSON special:sensitivity 共用面板）。 */
    private fun sensButton(): View {
        val view = baseButton("灵敏度", small = true)
        view.setOnClickListener { showSensPanel() }
        return view
    }

    /** v0.2.41 灵敏度面板：视角 + 滚动双滑条（0.2-3.0），「完成」写回
     *  quartz-settings.json（GameView 启动时读同一文件——灵敏度不再重启丢）。 */
    private fun showSensPanel() {
        val gv = gameView
        // v0.2.45：SDL 模式（gameView=null）走 ControlLayoutStore 直读直写
        //（GameSdlActivity 里没有 GameView 实例）—— 面板可用，写回同文件，
        // 下次启动 GameView 读到新值。
        var lookVal = gv?.lookSensitivity ?: ControlLayoutStore.readSensitivity(context).first
        var cursorVal = gv?.cursorSensitivity ?: ControlLayoutStore.readSensitivity(context).second
        val lookLabel = TextView(context).apply {
            text = "视角灵敏度：%.2f".format(lookVal)
            setPadding(dp(24), dp(12), dp(24), 0)
        }
        val look = SeekBar(context).apply {
            max = 280
            progress = ((lookVal - 0.2f) / 2.8f * 280).toInt()
            setPadding(dp(24), dp(8), dp(24), 0)
        }
        look.setOnSeekBarChangeListener(object : SeekBar.OnSeekBarChangeListener {
            override fun onProgressChanged(sb: SeekBar?, p: Int, fromUser: Boolean) {
                lookVal = 0.2f + p / 280f * 2.8f
                gv?.lookSensitivity = lookVal
                onSensitivityChanged?.invoke(lookVal, cursorVal)
                lookLabel.text = "视角灵敏度：%.2f".format(lookVal)
            }
            override fun onStartTrackingTouch(sb: SeekBar?) {}
            override fun onStopTrackingTouch(sb: SeekBar?) {}
        })
        val scrollLabel = TextView(context).apply {
            text = "滚动灵敏度：%.2f".format(cursorVal)
            setPadding(dp(24), dp(16), dp(24), 0)
        }
        val scroll = SeekBar(context).apply {
            max = 280
            progress = ((cursorVal - 0.2f) / 2.8f * 280).toInt()
            setPadding(dp(24), dp(8), dp(24), 0)
        }
        scroll.setOnSeekBarChangeListener(object : SeekBar.OnSeekBarChangeListener {
            override fun onProgressChanged(sb: SeekBar?, p: Int, fromUser: Boolean) {
                cursorVal = 0.2f + p / 280f * 2.8f
                gv?.cursorSensitivity = cursorVal
                onSensitivityChanged?.invoke(lookVal, cursorVal)
                scrollLabel.text = "滚动灵敏度：%.2f".format(cursorVal)
            }
            override fun onStartTrackingTouch(sb: SeekBar?) {}
            override fun onStopTrackingTouch(sb: SeekBar?) {}
        })
        AlertDialog.Builder(context)
            .setTitle("触控设置")
            .setView(LinearLayout(context).apply {
                orientation = LinearLayout.VERTICAL
                addView(lookLabel)
                addView(look)
                addView(scrollLabel)
                addView(scroll)
            })
            .setPositiveButton("完成") { _, _ ->
                if (gv != null) {
                    ControlLayoutStore.writeSensitivity(context, gv.lookSensitivity, gv.cursorSensitivity)
                } else {
                    // v0.2.45 SDL 模式（gameView=null）：写回滑条值
                    ControlLayoutStore.writeSensitivity(context, lookVal, cursorVal)
                }
            }
            .show()
    }

    private fun forwardKey(keycode: Int, action: Int) {
        val glfw = GlfwKeys.toGlfwKey(keycode)
        if (glfw != 0) {
            GameIpc.key(glfw, 0, action, 0)
        }
    }

    // =====================================================================
    // v0.3.0 游戏内悬浮球 + FCL / ZL2 融合极简描边菜单
    // =====================================================================

    private fun bringMenuViewsToFront() {
        if (::menuBackdrop.isInitialized) menuBackdrop.bringToFront()
        if (::menuPanel.isInitialized) menuPanel.bringToFront()
        if (::menuBall.isInitialized) menuBall.bringToFront()
    }

    private fun applyControlsOpacity() {
        val factor = ballConfig.controlsOpacity.coerceIn(0.15f, 1.0f)
        if (layoutButtons.isNotEmpty()) {
            for (entry in layoutButtons) {
                val base = layoutBaseAlphas[entry.view] ?: 1.0f
                entry.view.alpha = (base * factor).coerceIn(0.1f, 1.0f)
            }
        } else {
            for (v in classicViews) {
                v.alpha = factor
            }
        }
    }

    /** 悬浮球安全区可移动范围（容器绝对坐标，扣除刘海/状态栏/手势条）。 */
    private fun safeBallBounds(): RectF {
        val ballSize = dp(44).toFloat()
        val margin = dp(8).toFloat()
        val minX = paddingLeft + margin
        val maxX = (width - paddingRight - margin - ballSize).coerceAtLeast(minX)
        val minY = paddingTop + margin
        val maxY = (height - paddingBottom - margin - ballSize).coerceAtLeast(minY)
        return RectF(minX, minY, maxX, maxY)
    }

    /** 按归一化安全区坐标 (0..1) 精确放置悬浮球（彻底解决 insets / 旋转偏移）。 */
    private fun applyBallNormalizedPosition(animate: Boolean) {
        if (!::menuBall.isInitialized || width <= 0 || height <= 0 || ballDragging) return
        val bounds = safeBallBounds()
        val absX = bounds.left + ballConfig.normX.coerceIn(0f, 1f) * (bounds.right - bounds.left)
        val absY = bounds.top + ballConfig.normY.coerceIn(0f, 1f) * (bounds.bottom - bounds.top)
        // LayoutParams 为 Gravity.TOP|START 且零边距 -> view.left=paddingLeft, view.top=paddingTop
        val targetTx = absX - paddingLeft
        val targetTy = absY - paddingTop
        menuBall.animate().cancel()
        if (animate) {
            menuBall.animate()
                .translationX(targetTx)
                .translationY(targetTy)
                .alpha(1f)
                .setDuration(200)
                .setInterpolator(DecelerateInterpolator())
                .start()
        } else {
            menuBall.translationX = targetTx
            menuBall.translationY = targetTy
        }
        ballTucked = false
    }

    private fun wakeBall() {
        ballIdleHandler.removeCallbacks(ballIdleRunnable)
        if (!::menuBall.isInitialized) return
        if (ballTucked || menuBall.alpha < 0.99f) {
            ballTucked = false
            applyBallNormalizedPosition(animate = true)
            menuBall.animate().alpha(1f).setDuration(140).start()
        }
    }

    private fun scheduleBallIdleHide() {
        ballIdleHandler.removeCallbacks(ballIdleRunnable)
        if (!ballConfig.autoHide || !::menuPanel.isInitialized || menuPanel.visibility == View.VISIBLE) return
        ballIdleHandler.postDelayed(ballIdleRunnable, 3200L)
    }

    private fun applyBallIdleHide() {
        if (!ballConfig.autoHide || ballDragging || !::menuBall.isInitialized) return
        if (::menuPanel.isInitialized && menuPanel.visibility == View.VISIBLE) return
        val bounds = safeBallBounds()
        val absX = bounds.left + ballConfig.normX.coerceIn(0f, 1f) * (bounds.right - bounds.left)
        val absY = bounds.top + ballConfig.normY.coerceIn(0f, 1f) * (bounds.bottom - bounds.top)
        val tuckOffset = when {
            ballConfig.normX <= 0.08f -> -dp(12).toFloat()
            ballConfig.normX >= 0.92f -> dp(12).toFloat()
            else -> 0f
        }
        ballTucked = true
        menuBall.animate()
            .translationX(absX - paddingLeft + tuckOffset)
            .translationY(absY - paddingTop)
            .alpha(0.42f)
            .setDuration(260)
            .setInterpolator(DecelerateInterpolator())
            .start()
    }

    /** 悬浮球（极简描边石英晶体图标；精确安全区拖拽 + 磁吸贴边 + 闲置半隐）。 */
    private fun makeMenuBall(): QuartzFloatingBallView {
        val ball = QuartzFloatingBallView(context).apply {
            layoutParams = LayoutParams(dp(44), dp(44), Gravity.TOP or Gravity.START)
            elevation = dp(14).toFloat()
            isLocked = ballConfig.locked
            isControlsHidden = guiHidden
        }
        var downRawX = 0f
        var downRawY = 0f
        var startAbsX = 0f
        var startAbsY = 0f
        var moved = false
        ball.setOnTouchListener { v, ev ->
            when (ev.actionMasked) {
                MotionEvent.ACTION_DOWN -> {
                    parent?.requestDisallowInterceptTouchEvent(true)
                    wakeBall()
                    downRawX = ev.rawX
                    downRawY = ev.rawY
                    startAbsX = paddingLeft + v.translationX
                    startAbsY = paddingTop + v.translationY
                    moved = false
                    v.animate().scaleX(0.92f).scaleY(0.92f).setDuration(80).start()
                    true
                }
                MotionEvent.ACTION_MOVE -> {
                    if (ballConfig.locked) return@setOnTouchListener true
                    val dx = ev.rawX - downRawX
                    val dy = ev.rawY - downRawY
                    if (moved || kotlin.math.abs(dx) > dp(6) || kotlin.math.abs(dy) > dp(6)) {
                        moved = true
                        ballDragging = true
                        val bounds = safeBallBounds()
                        val nx = (startAbsX + dx).coerceIn(bounds.left, bounds.right)
                        val ny = (startAbsY + dy).coerceIn(bounds.top, bounds.bottom)
                        v.translationX = nx - paddingLeft
                        v.translationY = ny - paddingTop
                        val spanX = (bounds.right - bounds.left).coerceAtLeast(1f)
                        val spanY = (bounds.bottom - bounds.top).coerceAtLeast(1f)
                        ballConfig = ballConfig.copy(
                            normX = ((nx - bounds.left) / spanX).coerceIn(0f, 1f),
                            normY = ((ny - bounds.top) / spanY).coerceIn(0f, 1f),
                        )
                    }
                    true
                }
                MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                    v.animate().scaleX(1f).scaleY(1f).setDuration(100).start()
                    if (!moved) {
                        ballDragging = false
                        toggleMenuPanel()
                    } else {
                        ballDragging = false
                        if (ballConfig.autoSnap) {
                            val snappedX = if (ballConfig.normX < 0.5f) 0f else 1f
                            ballConfig = ballConfig.copy(normX = snappedX)
                        }
                        applyBallNormalizedPosition(animate = true)
                        ControlLayoutStore.writeFloatingBallConfig(context, ballConfig)
                        scheduleBallIdleHide()
                    }
                    true
                }
                else -> false
            }
        }
        return ball
    }

    /** 极简描边小标签样式（菜单内快捷按键 / 开关胶囊）。 */
    private fun menuPillStyle(active: Boolean = false, danger: Boolean = false): GradientDrawable =
        GradientDrawable().apply {
            cornerRadius = dp(10).toFloat()
            val fill = when {
                danger -> 0x33EF4444
                active -> 0x3838BDF8
                else -> 0xCC161922.toInt()
            }
            val stroke = when {
                danger -> 0xAAEF4444.toInt()
                active -> 0xCC38BDF8.toInt()
                else -> 0x33FFFFFF
            }
            setColor(fill)
            setStroke((1.0f * resources.displayMetrics.density).toInt().coerceAtLeast(1), stroke)
        }

    private fun makeMenuSectionTitle(title: String): TextView =
        TextView(context).apply {
            text = title
            textSize = 10.5f
            letterSpacing = 0.08f
            setTextColor(0xFF8B95A8.toInt())
            typeface = Typeface.create("sans-serif-medium", Typeface.BOLD)
            setPadding(dp(2), dp(8), dp(2), dp(4))
        }

    private fun makeMenuPill(
        label: String,
        active: Boolean = false,
        danger: Boolean = false,
        heightDp: Int = 34,
        onClick: () -> Unit
    ): TextView =
        TextView(context).apply {
            text = label
            gravity = Gravity.CENTER
            textSize = 11.5f
            maxLines = 1
            setTextColor(
                when {
                    danger -> 0xFFFCA5A5.toInt()
                    active -> 0xFFE0F2FE.toInt()
                    else -> 0xFFE2E8F0.toInt()
                }
            )
            typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
            background = menuPillStyle(active = active, danger = danger)
            setPadding(dp(6), 0, dp(6), 0)
            layoutParams = LinearLayout.LayoutParams(0, dp(heightDp), 1f).apply {
                setMargins(dp(3), dp(3), dp(3), dp(3))
            }
            setOnClickListener { onClick() }
        }

    private fun styleMenuPill(tv: TextView?, label: String, active: Boolean, danger: Boolean = false) {
        tv ?: return
        tv.text = label
        tv.background = menuPillStyle(active = active, danger = danger)
        tv.setTextColor(
            when {
                danger -> 0xFFFCA5A5.toInt()
                active -> 0xFFE0F2FE.toInt()
                else -> 0xFFE2E8F0.toInt()
            }
        )
    }

    private fun tapGlfwKey(glfw: Int) {
        GameIpc.key(glfw, 0, 1, 0)
        GameIpc.key(glfw, 0, 0, 0)
    }

    private fun layoutMenuPanel() {
        if (!::menuPanel.isInitialized || width <= 0 || height <= 0) return
        val contentW = (width - paddingLeft - paddingRight).coerceAtLeast(dp(220))
        val contentH = (height - paddingTop - paddingBottom).coerceAtLeast(dp(180))
        val targetW = minOf(dp(360), contentW - dp(24)).coerceAtLeast(dp(220))
        val maxH = (contentH - dp(24)).coerceAtLeast(dp(180))
        val lp = menuPanel.layoutParams as? LayoutParams ?: return
        if (lp.width != targetW) {
            lp.width = targetW
            menuPanel.layoutParams = lp
        }
        val scroll = menuPanel.getChildAt(1)
        if (scroll is ScrollView) {
            val slp = scroll.layoutParams as? LinearLayout.LayoutParams
            val scrollMaxH = (maxH - dp(54)).coerceAtLeast(dp(120))
            if (slp != null && slp.height != scrollMaxH) {
                slp.height = scrollMaxH
                scroll.layoutParams = slp
            }
        }
    }

    /** FCL + ZL2 融合极简描边悬浮菜单（居中自适应 + 内部滚动，适配所有横竖屏）。 */
    private fun buildMenuPanel(): LinearLayout {
        val panel = LinearLayout(context).apply {
            orientation = LinearLayout.VERTICAL
            background = GradientDrawable().apply {
                cornerRadius = dp(16).toFloat()
                setColor(0xF0101116.toInt())
                setStroke((1.1f * resources.displayMetrics.density).toInt().coerceAtLeast(1), 0x3DFFFFFF)
            }
            setPadding(dp(12), dp(10), dp(12), dp(10))
            layoutParams = LayoutParams(dp(348), ViewGroup.LayoutParams.WRAP_CONTENT, Gravity.CENTER)
            elevation = dp(13).toFloat()
            visibility = View.GONE
            isClickable = true
        }

        // 顶栏：极简标题 + 实时模式徽标 + 关闭按钮
        val header = LinearLayout(context).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(2), 0, dp(2), dp(6))
        }
        val title = TextView(context).apply {
            text = "Quartz 悬浮菜单"
            textSize = 13.5f
            setTextColor(0xFFF8FAFC.toInt())
            typeface = Typeface.create("sans-serif-medium", Typeface.BOLD)
            layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f)
        }
        val modeBadge = TextView(context).apply {
            text = "菜单模式"
            textSize = 10.5f
            setTextColor(0xFF7DD3FC.toInt())
            background = GradientDrawable().apply {
                cornerRadius = dp(8).toFloat()
                setColor(0x2638BDF8)
                setStroke(1, 0x6638BDF8)
            }
            setPadding(dp(8), dp(2), dp(8), dp(2))
        }
        menuModeBadge = modeBadge
        val closeBtn = TextView(context).apply {
            text = "✕"
            gravity = Gravity.CENTER
            textSize = 13f
            setTextColor(0xFF94A3B8.toInt())
            layoutParams = LinearLayout.LayoutParams(dp(28), dp(28)).apply {
                leftMargin = dp(8)
            }
            setOnClickListener { setMenuPanelOpen(false) }
        }
        header.addView(title)
        header.addView(modeBadge)
        header.addView(closeBtn)
        panel.addView(header)

        // 中部可滚动内容区
        val scroll = ScrollView(context).apply {
            isVerticalScrollBarEnabled = false
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                dp(260)
            )
        }
        val body = LinearLayout(context).apply {
            orientation = LinearLayout.VERTICAL
        }

        // 1. FCL/ZL2 快捷按键条（两行 8 键）
        body.addView(makeMenuSectionTitle("快捷按键"))
        body.addView(row().apply {
            addView(makeMenuPill("Esc 暂停") { setMenuPanelOpen(false); tapGlfwKey(256) })
            addView(makeMenuPill("F3 调试") { setMenuPanelOpen(false); tapGlfwKey(292) })
            addView(makeMenuPill("F5 视角") { setMenuPanelOpen(false); tapGlfwKey(294) })
            addView(makeMenuPill("Tab 列表") { setMenuPanelOpen(false); tapGlfwKey(258) })
        })
        body.addView(row().apply {
            addView(makeMenuPill("F1 藏HUD") { setMenuPanelOpen(false); tapGlfwKey(290) })
            addView(makeMenuPill("F2 截图") { setMenuPanelOpen(false); tapGlfwKey(291) })
            addView(makeMenuPill("聊天+键盘") {
                setMenuPanelOpen(false)
                tapGlfwKey(84)
                postDelayed({ toggleIme() }, 90L)
            })
            addView(makeMenuPill("软键盘") { setMenuPanelOpen(false); toggleIme() })
        })

        // 2. 操控与模式开关（FCL + ZL2 常用功能）
        body.addView(makeMenuSectionTitle("操控与模式"))
        body.addView(row().apply {
            menuHideBtn = makeMenuPill("隐藏按键") {
                guiHidden = !guiHidden
                menuBall.isControlsHidden = guiHidden
                refreshButtonVisibilities()
                refreshMenuPanelState()
            }
            menuVmBtn = makeMenuPill("虚拟鼠标") {
                toggleVirtualMouse()
                refreshMenuPanelState()
            }
            menuGrabBtn = makeMenuPill("切换模式") {
                setGrabbed(!isGrabbedState)
                refreshMenuPanelState()
            }
            addView(menuHideBtn)
            addView(menuVmBtn)
            addView(menuGrabBtn)
        })
        body.addView(row().apply {
            menuSprintBtn = makeMenuPill("自动疾跑") {
                sprinting = !sprinting
                forwardKey(KeyEvent.KEYCODE_CTRL_LEFT, if (sprinting) 1 else 0)
                refreshMenuPanelState()
            }
            menuHoldBtn = makeMenuPill("持续攻击") {
                holdLeft = !holdLeft
                GameIpc.mouse(0, if (holdLeft) 1 else 0, 0)
                refreshMenuPanelState()
            }
            addView(menuSprintBtn)
            addView(menuHoldBtn)
            addView(makeMenuPill("切换布局") { showLayoutPickerDialog() })
        })

        // 3. 实时参数滑块（灵敏度 + 按键透明度）
        body.addView(makeMenuSectionTitle("实时调节"))
        fun addInlineSlider(
            labelPrefix: String,
            maxSteps: Int,
            onProgress: (Int) -> Unit,
            onStop: () -> Unit
        ): Pair<TextView, SeekBar> {
            val lbl = TextView(context).apply {
                text = labelPrefix
                textSize = 11f
                setTextColor(0xFFCBD5E1.toInt())
                setPadding(dp(4), dp(4), dp(4), 0)
            }
            val sb = SeekBar(context).apply {
                max = maxSteps
                thumbTintList = ColorStateList.valueOf(0xFF38BDF8.toInt())
                progressTintList = ColorStateList.valueOf(0xFF38BDF8.toInt())
                progressBackgroundTintList = ColorStateList.valueOf(0x33FFFFFF)
                setPadding(dp(8), dp(2), dp(8), dp(4))
                setOnSeekBarChangeListener(object : SeekBar.OnSeekBarChangeListener {
                    override fun onProgressChanged(seekBar: SeekBar?, progress: Int, fromUser: Boolean) {
                        if (fromUser) onProgress(progress)
                    }
                    override fun onStartTrackingTouch(seekBar: SeekBar?) {}
                    override fun onStopTrackingTouch(seekBar: SeekBar?) { onStop() }
                })
            }
            body.addView(lbl)
            body.addView(sb)
            return lbl to sb
        }

        val (lookLbl, lookSb) = addInlineSlider(
            "视角灵敏度：1.00x", 280,
            onProgress = { p ->
                val v = 0.2f + p / 280f * 2.8f
                val cur = gameView?.cursorSensitivity ?: ControlLayoutStore.readSensitivity(context).second
                gameView?.lookSensitivity = v
                onSensitivityChanged?.invoke(v, cur)
                menuLookLabel?.text = "视角灵敏度：%.2fx".format(v)
            },
            onStop = {
                val lv = 0.2f + (menuLookSeek?.progress ?: 80) / 280f * 2.8f
                val cv = 0.2f + (menuCursorSeek?.progress ?: 80) / 280f * 2.8f
                ControlLayoutStore.writeSensitivity(context, lv, cv)
            }
        )
        menuLookLabel = lookLbl
        menuLookSeek = lookSb

        val (curLbl, curSb) = addInlineSlider(
            "光标灵敏度：1.00x", 280,
            onProgress = { p ->
                val v = 0.2f + p / 280f * 2.8f
                val look = gameView?.lookSensitivity ?: ControlLayoutStore.readSensitivity(context).first
                gameView?.cursorSensitivity = v
                onSensitivityChanged?.invoke(look, v)
                menuCursorLabel?.text = "光标灵敏度：%.2fx".format(v)
            },
            onStop = {
                val lv = 0.2f + (menuLookSeek?.progress ?: 80) / 280f * 2.8f
                val cv = 0.2f + (menuCursorSeek?.progress ?: 80) / 280f * 2.8f
                ControlLayoutStore.writeSensitivity(context, lv, cv)
            }
        )
        menuCursorLabel = curLbl
        menuCursorSeek = curSb

        val (opLbl, opSb) = addInlineSlider(
            "按键透明度：100%", 85,
            onProgress = { p ->
                val op = (0.15f + p / 100f).coerceIn(0.15f, 1.0f)
                ballConfig = ballConfig.copy(controlsOpacity = op)
                applyControlsOpacity()
                menuOpacityLabel?.text = "按键透明度：${(op * 100).toInt()}%"
            },
            onStop = {
                ControlLayoutStore.writeFloatingBallConfig(context, ballConfig)
            }
        )
        menuOpacityLabel = opLbl
        menuOpacitySeek = opSb

        // 4. 悬浮球体验开关
        body.addView(makeMenuSectionTitle("悬浮球设置"))
        body.addView(row().apply {
            menuSnapBtn = makeMenuPill("贴边吸附") {
                ballConfig = ballConfig.copy(autoSnap = !ballConfig.autoSnap)
                if (ballConfig.autoSnap) {
                    ballConfig = ballConfig.copy(normX = if (ballConfig.normX < 0.5f) 0f else 1f)
                    applyBallNormalizedPosition(animate = true)
                }
                ControlLayoutStore.writeFloatingBallConfig(context, ballConfig)
                refreshMenuPanelState()
            }
            menuAutoHideBtn = makeMenuPill("闲置半隐") {
                ballConfig = ballConfig.copy(autoHide = !ballConfig.autoHide)
                ControlLayoutStore.writeFloatingBallConfig(context, ballConfig)
                refreshMenuPanelState()
            }
            menuLockBtn = makeMenuPill("锁定位置") {
                ballConfig = ballConfig.copy(locked = !ballConfig.locked)
                menuBall.isLocked = ballConfig.locked
                ControlLayoutStore.writeFloatingBallConfig(context, ballConfig)
                refreshMenuPanelState()
            }
            addView(menuSnapBtn)
            addView(menuAutoHideBtn)
            addView(menuLockBtn)
            addView(makeMenuPill("归位") {
                ballConfig = ballConfig.copy(normX = 1.0f, normY = 0.28f)
                applyBallNormalizedPosition(animate = true)
                ControlLayoutStore.writeFloatingBallConfig(context, ballConfig)
            })
        })

        // 5. 会话与系统工具
        body.addView(makeMenuSectionTitle("会话与工具"))
        body.addView(row().apply {
            addView(makeMenuPill("联机状态") { showMpPanel() })
            addView(makeMenuPill("返回启动器") {
                setMenuPanelOpen(false)
                if (GameIpc.sdlDirect || GameIpc.sunriseDirect) {
                    try {
                        val i = android.content.Intent(context, MainActivity::class.java).apply {
                            addFlags(
                                android.content.Intent.FLAG_ACTIVITY_NEW_TASK or
                                    android.content.Intent.FLAG_ACTIVITY_REORDER_TO_FRONT
                            )
                        }
                        context.startActivity(i)
                    } catch (_: Throwable) {}
                } else {
                    MainActivity.minimizeGameSurfaceStatic()
                }
            })
            addView(makeMenuPill("结束游戏", danger = true) {
                AlertDialog.Builder(context)
                    .setTitle("结束当前游戏？")
                    .setMessage("建议先在游戏内保存进度，确认强制退出游戏进程吗？")
                    .setPositiveButton("确认结束") { _, _ ->
                        setMenuPanelOpen(false)
                        GameIpc.stopGame()
                    }
                    .setNegativeButton("取消", null)
                    .show()
            })
        })

        scroll.addView(body)
        panel.addView(scroll)
        return panel
    }

    private fun refreshMenuPanelState() {
        val vmOn = gameView?.virtualMouseEnabled
            ?: virtualMouseOverride
            ?: ControlLayoutStore.readVirtualMouseEnabled(context)
        val engineTag = if (GameIpc.sunriseDirect) "Sunrise · " else ""
        menuModeBadge?.text = engineTag + if (isGrabbedState) "游戏操控" else "菜单光标"
        styleMenuPill(menuHideBtn, if (guiHidden) "按键·已藏" else "按键·显示", active = guiHidden)
        styleMenuPill(menuVmBtn, if (vmOn) "虚拟鼠标·开" else "虚拟鼠标·关", active = vmOn)
        styleMenuPill(menuGrabBtn, if (isGrabbedState) "切菜单态" else "切操控态", active = isGrabbedState)
        styleMenuPill(menuSprintBtn, if (sprinting) "疾跑·锁定" else "自动疾跑", active = sprinting)
        styleMenuPill(menuHoldBtn, if (holdLeft) "攻击·锁定" else "持续攻击", active = holdLeft)
        styleMenuPill(menuSnapBtn, if (ballConfig.autoSnap) "贴边·开" else "贴边·关", active = ballConfig.autoSnap)
        styleMenuPill(menuAutoHideBtn, if (ballConfig.autoHide) "半隐·开" else "半隐·关", active = ballConfig.autoHide)
        styleMenuPill(menuLockBtn, if (ballConfig.locked) "位置·锁" else "锁定位置", active = ballConfig.locked)

        val (savedLook, savedCursor) = ControlLayoutStore.readSensitivity(context)
        val lookVal = gameView?.lookSensitivity ?: savedLook
        val cursorVal = gameView?.cursorSensitivity ?: savedCursor
        menuLookLabel?.text = "视角灵敏度：%.2fx".format(lookVal)
        menuLookSeek?.progress = ((lookVal - 0.2f) / 2.8f * 280f).toInt().coerceIn(0, 280)
        menuCursorLabel?.text = "光标灵敏度：%.2fx".format(cursorVal)
        menuCursorSeek?.progress = ((cursorVal - 0.2f) / 2.8f * 280f).toInt().coerceIn(0, 280)
        val opPct = (ballConfig.controlsOpacity * 100f).toInt().coerceIn(15, 100)
        menuOpacityLabel?.text = "按键透明度：${opPct}%"
        menuOpacitySeek?.progress = (opPct - 15).coerceIn(0, 85)
    }

    private fun showLayoutPickerDialog() {
        val layouts = ControlLayoutStore.listAvailableLayouts(context)
        val currentId = ControlLayoutStore.readActiveLayoutId(context)
        val names = layouts.map { (id, label) -> if (id == currentId) "✓ $label" else label }.toTypedArray()
        AlertDialog.Builder(context)
            .setTitle("切换控件布局")
            .setItems(names) { _, which ->
                val (selectedId, _) = layouts[which]
                ControlLayoutStore.writeActiveLayoutId(context, selectedId)
                reloadControlLayoutFromDisk()
                setMenuPanelOpen(false)
            }
            .setNegativeButton("取消", null)
            .show()
    }

    private fun reloadControlLayoutFromDisk() {
        val layout = ControlLayoutStore.loadActiveLayout(context) ?: defaultBedrockLayout()
        val buttons = ControlLayoutStore.parseButtons(layout)
        if (buttons.isEmpty()) return
        val canvas = layout.optJSONArray("canvas")
        layoutCanvasW = canvas?.optInt(0, 1280)?.coerceAtLeast(320) ?: 1280
        layoutCanvasH = canvas?.optInt(1, 720)?.coerceAtLeast(200) ?: 720
        layerVisible.clear()
        layerVisible.putAll(ControlLayoutStore.parseLayerDefaults(layout))
        activeLayout = layout
        viewportExact = false
        lastResolvedW = 0
        lastResolvedH = 0
        resolveLayoutForCurrentViewport()
        renderLayoutButtons()
    }

    private fun setMenuPanelOpen(open: Boolean) {
        if (open) {
            wakeBall()
            layoutMenuPanel()
            refreshMenuPanelState()
            bringMenuViewsToFront()
            menuBackdrop.visibility = View.VISIBLE
            menuPanel.visibility = View.VISIBLE
            menuPanel.alpha = 0f
            menuPanel.scaleX = 0.94f
            menuPanel.scaleY = 0.94f
            menuPanel.animate().alpha(1f).scaleX(1f).scaleY(1f).setDuration(150).start()
            menuBall.isMenuOpen = true
        } else {
            menuBackdrop.visibility = View.GONE
            menuPanel.visibility = View.GONE
            menuBall.isMenuOpen = false
            scheduleBallIdleHide()
        }
    }

    private fun toggleMenuPanel() {
        setMenuPanelOpen(menuPanel.visibility != View.VISIBLE)
    }

    /** 联机面板：读 game_root/multiplayer-status.json（Rust start/stop/心跳
     *  与 multiplayer_status 查询时刷新）展示组网状态与游戏内直连地址。 */
    private fun showMpPanel() {
        val status = try {
            val f = java.io.File(ControlLayoutStore.gameRoot(context), "multiplayer-status.json")
            org.json.JSONObject(f.takeIf { it.isFile }?.readText() ?: "{}")
        } catch (_: Exception) {
            org.json.JSONObject("{}")
        }
        val running = status.optBoolean("running", false)
        val peers = status.optInt("peers", 0)
        val forwarded = status.optBoolean("forwarded", false)
        val localPort = status.optInt("localPort", 0)
        val error = status.optString("error", "")
        val addr = if (localPort in 1..65535) "127.0.0.1:$localPort" else "未配置"
        val msg = buildString {
            appendLine("联机内核：" + if (running) "运行中" else "已停止")
            appendLine("组网对端：${peers} 个")
            appendLine("端口转发：" + if (forwarded) "已就位" else "未就位")
            appendLine("游戏内直连地址：$addr")
            if (running && !forwarded) appendLine("提示：转发尚未就位，稍候几秒再试")
            if (!running) appendLine("提示：请先在启动器「联机」页开启组网")
            if (error.isNotEmpty()) appendLine("最近错误：$error")
        }
        AlertDialog.Builder(context)
            .setTitle("联机（EasyTier）")
            .setMessage(msg)
            .setPositiveButton("复制直连地址") { _, _ ->
                val cm = context.getSystemService(Context.CLIPBOARD_SERVICE) as? android.content.ClipboardManager
                cm?.setPrimaryClip(android.content.ClipData.newPlainText("quartz-mp", addr))
            }
            .setNegativeButton("关闭", null)
            .show()
    }
}

/**
 * v0.2.42 虚拟摇杆（FCL/ZL2 同款，用户裁定「默认控件 wasd 改成摇杆」）：
 * - 底盘半透明圆环 + 可拖拽拇指圆点，回中弹簧；
 * - 拖拽方向合成 W/A/S/D（GLFW 87/65/83/68）按下/抬起，越阈触发、回阈释放，
 *   对角线两键同按（如 W+D 前右）；
 * - 经典模式（GameControls 内置）与 JSON 布局 kind:"joystick" 共用本视图；
 * - 触摸事件不透传 GameView（避免拖拽时转动视角）。
 */
class JoystickView(context: Context) : View(context) {
    private val ring = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        color = 0x99202A3C.toInt()
        style = Paint.Style.FILL
    }
    private val ringEdge = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        color = 0x66FFFFFF
        style = Paint.Style.STROKE
        strokeWidth = 3f
    }
    private val thumb = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        color = 0xCC9FC2D6.toInt()
        style = Paint.Style.FILL
    }
    private var thumbX = 0f
    private var thumbY = 0f
    private val pressed = mutableSetOf<Int>() // GLFW 键码
    /** 方向触发阈值（归一化半径比例）。 */
    private val threshold = 0.35f
    /** 向前推满自动锁定奔跑（Pojav/FCL/ZL2 同款）。 */
    var forwardLockEnabled = true
    private var forwardLocked = false

    init {
        elevation = 6f
    }

    /** v0.2.43：默认底盘直径 128dp —— 经典模式 WRAP_CONTENT 时不再铺满全屏
     *  （View.getDefaultSize 对 AT_MOST 返回 specSize 导致的 bug）；JSON 模式
     *  EXACTLY 尺寸不受影响，编辑器拖拽缩放走外层 LayoutParams。 */
    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        val def = dp(128).toInt()
        setMeasuredDimension(
            resolveStickMeasure(def, widthMeasureSpec),
            resolveStickMeasure(def, heightMeasureSpec)
        )
    }

    private fun resolveStickMeasure(def: Int, spec: Int): Int =
        when (MeasureSpec.getMode(spec)) {
            MeasureSpec.EXACTLY -> MeasureSpec.getSize(spec)
            MeasureSpec.AT_MOST ->
                minOf(def, MeasureSpec.getSize(spec)).coerceAtLeast(dp(64).toInt())
            else -> def
        }

    override fun onSizeChanged(w: Int, h: Int, oldw: Int, oldh: Int) {
        super.onSizeChanged(w, h, oldw, oldh)
        thumbX = 0f
        thumbY = 0f
    }

    override fun onDraw(canvas: Canvas) {
        super.onDraw(canvas)
        val cx = width / 2f
        val cy = height / 2f
        val r = minOf(cx, cy) * 0.86f
        val padCorner = maxOf(dp(12), r * 0.24f)
        canvas.drawRoundRect(cx - r, cy - r, cx + r, cy + r, padCorner, padCorner, ring)
        canvas.drawRoundRect(cx - r, cy - r, cx + r, cy + r, padCorner, padCorner, ringEdge)
        // 方向标记（N/E/S/W 四个浅点，基岩 MCPE 方向定位）
        canvas.drawCircle(cx, cy - r * 0.72f, dp(3), ringEdge)
        canvas.drawCircle(cx, cy + r * 0.72f, dp(3), ringEdge)
        canvas.drawCircle(cx - r * 0.72f, cy, dp(3), ringEdge)
        canvas.drawCircle(cx + r * 0.72f, cy, dp(3), ringEdge)
        val tx = cx + thumbX
        val ty = cy + thumbY
        val tr = r * 0.34f
        val thumbCorner = maxOf(dp(8), tr * 0.36f)
        canvas.drawRoundRect(tx - tr, ty - tr, tx + tr, ty + tr, thumbCorner, thumbCorner, thumb)
    }

    private fun dp(v: Int): Float = v * resources.displayMetrics.density

    override fun onTouchEvent(ev: MotionEvent): Boolean {
        val cx = width / 2f
        val cy = height / 2f
        val r = (minOf(cx, cy) * 0.86f).coerceAtLeast(1f)
        when (ev.actionMasked) {
            MotionEvent.ACTION_DOWN, MotionEvent.ACTION_MOVE -> {
                if (ev.actionMasked == MotionEvent.ACTION_DOWN && forwardLocked) {
                    forwardLocked = false
                    setKey(341, false)
                }
                val parent = parent as? ViewGroup
                parent?.requestDisallowInterceptTouchEvent(true)
                var dx = ev.x - cx
                var dy = ev.y - cy
                val dist = kotlin.math.hypot(dx.toDouble(), dy.toDouble()).toFloat()
                if (dist > r) {
                    dx = dx / dist * r
                    dy = dy / dist * r
                }
                thumbX = dx
                thumbY = dy
                val nx = dx / r
                val ny = dy / r
                setKey(87, ny < -threshold) // W 前
                setKey(83, ny > threshold)  // S 后
                setKey(65, nx < -threshold) // A 左
                setKey(68, nx > threshold)  // D 右
                invalidate()
                return true
            }
            MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                val ny = thumbY / r
                if (ev.actionMasked == MotionEvent.ACTION_UP && forwardLockEnabled && ny < -0.88f && kotlin.math.abs(thumbX / r) < 0.45f) {
                    // 前推满松手 → 锁定 W + Ctrl 自动疾跑，再次轻触摇杆解除
                    forwardLocked = true
                    thumbX = 0f
                    thumbY = -r * 0.85f
                    setKey(87, true)
                    setKey(341, true)
                    setKey(83, false)
                    setKey(65, false)
                    setKey(68, false)
                } else {
                    forwardLocked = false
                    thumbX = 0f
                    thumbY = 0f
                    for (k in pressed.toList()) GameIpc.key(k, 0, 0, 0)
                    pressed.clear()
                }
                invalidate()
                return true
            }
        }
        return super.onTouchEvent(ev)
    }

    private fun setKey(glfw: Int, on: Boolean) {
        val has = glfw in pressed
        if (on && !has) {
            pressed.add(glfw)
            GameIpc.key(glfw, 0, 1, 0)
        } else if (!on && has) {
            pressed.remove(glfw)
            GameIpc.key(glfw, 0, 0, 0)
        }
    }
}

/** 虚拟鼠标箭头（白描边黑填充，经典指针形状）。 */
class CursorArrow(context: Context) : View(context) {
    private val fill = Paint(Paint.ANTI_ALIAS_FLAG).apply { color = Color.WHITE }
    private val stroke = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        color = Color.BLACK
        style = Paint.Style.STROKE
        strokeWidth = 2f
    }
    private val path = Path()

    override fun onDraw(canvas: Canvas) {
        super.onDraw(canvas)
        val w = width.toFloat()
        val h = height.toFloat()
        path.reset()
        path.moveTo(w * 0.18f, h * 0.06f)
        path.lineTo(w * 0.18f, h * 0.72f)
        path.lineTo(w * 0.40f, h * 0.56f)
        path.lineTo(w * 0.54f, h * 0.90f)
        path.lineTo(w * 0.66f, h * 0.84f)
        path.lineTo(w * 0.52f, h * 0.52f)
        path.lineTo(w * 0.78f, h * 0.50f)
        path.close()
        canvas.drawPath(path, fill)
        canvas.drawPath(path, stroke)
    }
}

/** Android keycode -> GLFW 键码映射（覆盖 MC 常用键位）。 */
object GlfwKeys {
    fun toGlfwKey(keycode: Int): Int = when (keycode) {
        in KeyEvent.KEYCODE_A..KeyEvent.KEYCODE_Z -> keycode + 36 // A=29..Z=54 -> 65..90
        in KeyEvent.KEYCODE_0..KeyEvent.KEYCODE_9 -> keycode + 41 // 0=7..9=16 -> 48..57
        KeyEvent.KEYCODE_SPACE -> 32
        KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_NUMPAD_ENTER -> 257
        KeyEvent.KEYCODE_ESCAPE -> 256
        KeyEvent.KEYCODE_DEL -> 259
        KeyEvent.KEYCODE_FORWARD_DEL -> 261
        KeyEvent.KEYCODE_TAB -> 258
        KeyEvent.KEYCODE_SHIFT_LEFT -> 340
        KeyEvent.KEYCODE_SHIFT_RIGHT -> 344
        KeyEvent.KEYCODE_CTRL_LEFT -> 341
        KeyEvent.KEYCODE_CTRL_RIGHT -> 345
        KeyEvent.KEYCODE_ALT_LEFT -> 342
        KeyEvent.KEYCODE_ALT_RIGHT -> 346
        KeyEvent.KEYCODE_DPAD_UP -> 265
        KeyEvent.KEYCODE_DPAD_DOWN -> 264
        KeyEvent.KEYCODE_DPAD_LEFT -> 263
        KeyEvent.KEYCODE_DPAD_RIGHT -> 262
        in KeyEvent.KEYCODE_F1..KeyEvent.KEYCODE_F12 -> keycode - 131 + 290
        KeyEvent.KEYCODE_MINUS -> 45
        KeyEvent.KEYCODE_EQUALS -> 61
        KeyEvent.KEYCODE_COMMA -> 44
        KeyEvent.KEYCODE_PERIOD -> 46
        KeyEvent.KEYCODE_SLASH -> 47
        KeyEvent.KEYCODE_SEMICOLON -> 59
        KeyEvent.KEYCODE_APOSTROPHE -> 39
        KeyEvent.KEYCODE_BACKSLASH -> 92
        KeyEvent.KEYCODE_GRAVE -> 96
        KeyEvent.KEYCODE_LEFT_BRACKET -> 91
        KeyEvent.KEYCODE_RIGHT_BRACKET -> 93
        else -> 0
    }

    fun mods(meta: Int): Int {
        var m = 0
        if (meta and KeyEvent.META_SHIFT_ON != 0) m = m or 0x1
        if (meta and KeyEvent.META_CTRL_ON != 0) m = m or 0x2
        if (meta and KeyEvent.META_ALT_ON != 0) m = m or 0x4
        return m
    }

    /**
     * v0.2.45 SDL 直连反查：GLFW 键码 → Android KeyCode（toGlfwKey 的逆）。
     * GameControls 出口全是 GLFW 键码语义（toGlfwKey 后转发），SDL 模式
     * SDLActivity.onNativeKeyDown/Up 需要的是 Android KeyCode（SDL Android
     * 后端内部再转 SDL scancode）。无映射返回 0（GameIpc 侧丢弃）。
     */
    fun androidFromGlfw(glfw: Int): Int = when (glfw) {
        in 65..90 -> glfw - 36                       // A..Z
        in 48..57 -> glfw - 41                       // 0..9
        32 -> KeyEvent.KEYCODE_SPACE
        257 -> KeyEvent.KEYCODE_ENTER
        256 -> KeyEvent.KEYCODE_ESCAPE
        259 -> KeyEvent.KEYCODE_DEL
        261 -> KeyEvent.KEYCODE_FORWARD_DEL
        258 -> KeyEvent.KEYCODE_TAB
        340 -> KeyEvent.KEYCODE_SHIFT_LEFT
        344 -> KeyEvent.KEYCODE_SHIFT_RIGHT
        341 -> KeyEvent.KEYCODE_CTRL_LEFT
        345 -> KeyEvent.KEYCODE_CTRL_RIGHT
        342 -> KeyEvent.KEYCODE_ALT_LEFT
        346 -> KeyEvent.KEYCODE_ALT_RIGHT
        265 -> KeyEvent.KEYCODE_DPAD_UP
        264 -> KeyEvent.KEYCODE_DPAD_DOWN
        263 -> KeyEvent.KEYCODE_DPAD_LEFT
        262 -> KeyEvent.KEYCODE_DPAD_RIGHT
        in 290..301 -> glfw - 290 + KeyEvent.KEYCODE_F1   // F1..F12
        45 -> KeyEvent.KEYCODE_MINUS
        61 -> KeyEvent.KEYCODE_EQUALS
        44 -> KeyEvent.KEYCODE_COMMA
        46 -> KeyEvent.KEYCODE_PERIOD
        47 -> KeyEvent.KEYCODE_SLASH
        59 -> KeyEvent.KEYCODE_SEMICOLON
        39 -> KeyEvent.KEYCODE_APOSTROPHE
        92 -> KeyEvent.KEYCODE_BACKSLASH
        96 -> KeyEvent.KEYCODE_GRAVE
        91 -> KeyEvent.KEYCODE_LEFT_BRACKET
        93 -> KeyEvent.KEYCODE_RIGHT_BRACKET
        else -> 0
    }

    /**
     * v0.2.78 Sunrise 直连：GLFW 键码 → 引擎键名（sunrise_embed_key 收
     * `key.keyboard.*` 全名 —— third_party/sunrise
     * sunrise-client-input/src/keybinds.rs 的 control::key_code KEYS 表
     * 只认全名，短名（"w"/"esc"）查不到返回 unknown key，按下无反应）。
     * 无映射返回 null（GameIpc 侧丢弃）。F1..F12 同段直转。
     */
    fun toSunriseName(glfw: Int): String? = when (glfw) {
        in 65..90 -> "key.keyboard." + (glfw + 32).toChar()       // A..Z → a..z
        in 48..57 -> "key.keyboard." + (glfw - 48)                // '0'=48 → 0..9
        32 -> "key.keyboard.space"
        257 -> "key.keyboard.enter"
        256 -> "key.keyboard.escape"
        259 -> "key.keyboard.backspace"
        261 -> "key.keyboard.delete"
        258 -> "key.keyboard.tab"
        340 -> "key.keyboard.left.shift"
        344 -> "key.keyboard.right.shift"
        341 -> "key.keyboard.left.control"
        345 -> "key.keyboard.right.control"
        342 -> "key.keyboard.left.alt"
        346 -> "key.keyboard.right.alt"
        265 -> "key.keyboard.up"
        264 -> "key.keyboard.down"
        263 -> "key.keyboard.left"
        262 -> "key.keyboard.right"
        280 -> "key.keyboard.page.up"
        281 -> "key.keyboard.page.down"
        268 -> "key.keyboard.home"
        269 -> "key.keyboard.end"
        in 290..301 -> "key.keyboard.f" + (glfw - 289)            // 290=F1 .. 301=F12
        45 -> "key.keyboard.minus"
        61 -> "key.keyboard.equal"
        44 -> "key.keyboard.comma"
        46 -> "key.keyboard.period"
        47 -> "key.keyboard.slash"
        59 -> "key.keyboard.semicolon"
        39 -> "key.keyboard.apostrophe"
        92 -> "key.keyboard.backslash"
        96 -> "key.keyboard.grave.accent"
        91 -> "key.keyboard.left.bracket"
        93 -> "key.keyboard.right.bracket"
        else -> null
    }
}

/**
 * v0.3.0 极简描边悬浮球视图（黑曜石半透底 + 细描边石英晶体矢量图标）：
 * - 常规态：绘制几何线框石英晶体；
 * - 展开态：切换为极简细描边 × 关闭图标 + 冰蓝描边环；
 * - 状态指示点：锁定位置显示琥珀小点，按键隐藏显示冰蓝小点。
 */
class QuartzFloatingBallView(context: Context) : View(context) {
    var isMenuOpen: Boolean = false
        set(value) {
            if (field != value) {
                field = value
                invalidate()
            }
        }
    var isLocked: Boolean = false
        set(value) {
            if (field != value) {
                field = value
                invalidate()
            }
        }
    var isControlsHidden: Boolean = false
        set(value) {
            if (field != value) {
                field = value
                invalidate()
            }
        }

    private val density = resources.displayMetrics.density
    private val bgPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        color = 0xD9101116.toInt()
        style = Paint.Style.FILL
    }
    private val ringPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.STROKE
        strokeWidth = 1.25f * density
    }
    private val iconPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.STROKE
        strokeWidth = 1.55f * density
        strokeCap = Paint.Cap.ROUND
        strokeJoin = Paint.Join.ROUND
    }
    private val facetPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        color = 0x7794A3B8
        style = Paint.Style.STROKE
        strokeWidth = 1.0f * density
        strokeCap = Paint.Cap.ROUND
    }
    private val dotPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.FILL
    }
    private val crystalPath = Path()

    override fun onDraw(canvas: Canvas) {
        super.onDraw(canvas)
        val cx = width / 2f
        val cy = height / 2f
        val r = minOf(cx, cy) - 1.5f * density

        // 黑曜石半透圆底 + 极简细描边外环
        canvas.drawCircle(cx, cy, r, bgPaint)
        ringPaint.color = if (isMenuOpen) 0xCC38BDF8.toInt() else 0x4DFFFFFF
        canvas.drawCircle(cx, cy, r, ringPaint)

        iconPaint.color = if (isMenuOpen) 0xFF7DD3FC.toInt() else 0xFFE2E8F0.toInt()
        if (isMenuOpen) {
            val d = r * 0.34f
            canvas.drawLine(cx - d, cy - d, cx + d, cy + d, iconPaint)
            canvas.drawLine(cx + d, cy - d, cx - d, cy + d, iconPaint)
        } else {
            // 极简几何线框石英晶体
            val rx = r * 0.42f
            val ry = r * 0.50f
            val midY = cy - ry * 0.14f
            crystalPath.reset()
            crystalPath.moveTo(cx, cy - ry)
            crystalPath.lineTo(cx + rx, midY)
            crystalPath.lineTo(cx + rx * 0.68f, cy + ry * 0.68f)
            crystalPath.lineTo(cx, cy + ry)
            crystalPath.lineTo(cx - rx * 0.68f, cy + ry * 0.68f)
            crystalPath.lineTo(cx - rx, midY)
            crystalPath.close()
            canvas.drawPath(crystalPath, iconPaint)
            // 内部细棱线
            canvas.drawLine(cx, cy - ry, cx, cy + ry, facetPaint)
            canvas.drawLine(cx - rx, midY, cx + rx, midY, facetPaint)
        }

        // 右上角微状态点（锁定=琥珀，隐藏按键=冰蓝）
        if (isLocked || isControlsHidden) {
            dotPaint.color = if (isLocked) 0xFFF59E0B.toInt() else 0xFF38BDF8.toInt()
            canvas.drawCircle(cx + r * 0.56f, cy - r * 0.56f, 2.6f * density, dotPaint)
        }
    }
}
