package com.quartz.launcher

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.SurfaceTexture
import android.view.MotionEvent
import android.view.Surface
import android.view.TextureView
import kotlin.math.abs

/**
 * 游戏 Surface 视图（TextureView + 双模式触摸/虚拟鼠标引擎）：
 *
 * - **未 grab（菜单 / 背包 / GUI）双模式（对标 Pojav / FCL / ZL2）**：
 *   1. **虚拟鼠标开启（`virtualMouseEnabled = true`，触控板相对拖动模式）**：
 *      - 显示虚拟鼠标箭头；
 *      - 单指滑动 = 相对位移拖动光标（按下时光标**不**瞬移、**不**立刻按左键）；
 *      - 单指轻点 = 在当前光标位置左键单击；
 *      - 双击按住拖动 = 左键按住拖拽（拖物品/滚动条），抬起释放；
 *      - 单指长按（>= 500ms 未移动） = 右键按住（分堆/快捷操作），抬起释放；
 *      - 双指上下滑动 = 滚轮；双指轻点 = 右键单击。
 *   2. **虚拟鼠标关闭（`virtualMouseEnabled = false`，直接触碰模式）**：
 *      - 隐藏虚拟鼠标箭头；
 *      - 按下即光标定位到手指位置并按下左键（直接点哪儿按哪儿、支持直接按住拖拽）；
 *      - 长按（>= 550ms 未移动）转右键；双指上下滑动 = 滚轮。
 * - **grab（游戏内第一人称）**：
 *   - 滑动 = 旋转视角（虚拟光标累加增量上报）；
 *   - 轻点 = 左键单击（攻击/交互）；第二指 = 右键。
 * - 支持虚拟按键 `passThrough`（触摸穿透）通过 `dispatchPassThroughDelta` 同步旋转视角或拖动光标。
 */
@SuppressLint("ViewConstructor")
class GameView(context: Context) : TextureView(context), TextureView.SurfaceTextureListener {

    /** 控制层引用（光标可视化/灵敏度面板由其承载；MainActivity 装配时注入）。 */
    var controls: GameControls? = null

    /**
     * 虚拟鼠标开关（持久化在 quartz-settings.json）：
     * - `true`：触控板式相对拖动移动光标 + 轻点点击（默认）；
     * - `false`：关闭虚拟鼠标，直接触碰点击。
     */
    var virtualMouseEnabled: Boolean = true
        set(value) {
            if (field == value) return
            field = value
            cancelLongPressTimer()
            if (leftDown) {
                GameIpc.mouse(0, 0, 0)
                leftDown = false
            }
            if (doubleTapDragging) {
                GameIpc.mouse(0, 0, 0)
                doubleTapDragging = false
            }
            if (longPressFired) {
                GameIpc.mouse(1, 0, 0)
                longPressFired = false
            }
            controls?.syncVirtualMouseState(value)
        }

    // grab 模式下的虚拟视角光标（持续累加增量）
    private var virtualX = 0.0
    private var virtualY = 0.0

    // 未 grab 虚拟鼠标的当前屏幕坐标（相对拖动模式下持久保留）
    private var menuCursorX = -1f
    private var menuCursorY = -1f

    // 触摸状态
    private var downX = 0f
    private var downY = 0f
    private var lastX = 0f
    private var lastY = 0f
    private var moved = false
    private var leftDown = false
    private var doubleTapDragging = false
    private var lastTapUpAt = 0L

    // 长按右键
    private var longPressFired = false
    private val longPressRunnable = Runnable {
        if (GameHost.grabbed) return@Runnable
        if (abs(lastX - downX) > 20f || abs(lastY - downY) > 20f) return@Runnable
        if (virtualMouseEnabled) {
            if (moved || doubleTapDragging) return@Runnable
            longPressFired = true
            ensureMenuCursorInitialized()
            GameIpc.cursor(menuCursorX, menuCursorY)
            GameIpc.mouse(1, 1, 0)
        } else {
            if (!leftDown) return@Runnable
            longPressFired = true
            GameIpc.mouse(0, 0, 0)
            leftDown = false
            GameIpc.mouse(1, 1, 0)
        }
    }

    // 未 grab 双指滚轮 / 双指轻点右键
    private var secondPointerId = -1
    private var secondAnchorY = 0f
    private var secondMoved = false

    // grab 模式
    private var anchorX = 0f
    private var anchorY = 0f
    private var rightHeld = false
    private var leftClickArmed = false

    /** 触摸 -> 视角灵敏度（px 增量放大系数）。 */
    var lookSensitivity = 1.0f

    /** 虚拟鼠标移动 & 滚动灵敏度倍率。 */
    var cursorSensitivity = 1.0f

    init {
        isOpaque = true
        alpha = 1.0f
        surfaceTextureListener = this
        setFocusable(true)
        setFocusableInTouchMode(true)
        val (look, cursor) = ControlLayoutStore.readSensitivity(context)
        lookSensitivity = look
        cursorSensitivity = cursor
        virtualMouseEnabled = ControlLayoutStore.readVirtualMouseEnabled(context)
    }

    private fun ensureMenuCursorInitialized() {
        if (menuCursorX < 0f || menuCursorY < 0f) {
            menuCursorX = (width / 2f).coerceAtLeast(0f)
            menuCursorY = (height / 2f).coerceAtLeast(0f)
        }
    }

    private fun clampMenuCursor() {
        val maxW = width.toFloat().coerceAtLeast(1f)
        val maxH = height.toFloat().coerceAtLeast(1f)
        menuCursorX = menuCursorX.coerceIn(0f, maxW)
        menuCursorY = menuCursorY.coerceIn(0f, maxH)
    }

    /** 供 `passThrough` 触摸穿透按钮转发滑动增量（游戏内转视角 / 菜单内移动虚拟鼠标）。 */
    fun dispatchPassThroughDelta(dx: Float, dy: Float) {
        if (GameHost.grabbed) {
            virtualX += (dx * lookSensitivity).toDouble()
            virtualY += (dy * lookSensitivity).toDouble()
            GameIpc.cursor(virtualX.toFloat(), virtualY.toFloat())
        } else if (virtualMouseEnabled) {
            ensureMenuCursorInitialized()
            menuCursorX += dx * cursorSensitivity
            menuCursorY += dy * cursorSensitivity
            clampMenuCursor()
            controls?.moveCursor(menuCursorX, menuCursorY)
            GameIpc.cursor(menuCursorX, menuCursorY)
        }
    }

    override fun onSurfaceTextureAvailable(st: SurfaceTexture, width: Int, height: Int) {
        GameHost.surfaceSeq++
        GameIpc.sendSurface(Surface(st))
        GameIpc.size(width, height)
        if (menuCursorX < 0f || menuCursorY < 0f) {
            menuCursorX = width / 2f
            menuCursorY = height / 2f
        }
    }

    override fun onSurfaceTextureSizeChanged(st: SurfaceTexture, width: Int, height: Int) {
        if (height > width) {
            (context as? MainActivity)?.ensureGameLandscape("surfaceChanged ${width}x${height}")
        }
        st.setDefaultBufferSize(width, height)
        GameIpc.size(width, height)
        clampMenuCursor()
    }

    override fun onSurfaceTextureDestroyed(st: SurfaceTexture): Boolean {
        GameIpc.releaseSurface()
        if (GameHost.gameActive) {
            (context as? MainActivity)?.scheduleSurfaceRestore(GameHost.surfaceSeq)
        }
        return true
    }

    override fun onSurfaceTextureUpdated(st: SurfaceTexture) {}

    /** 重置虚拟光标（窗口尺寸变化后由 Activity 调用）。 */
    fun resetCursor() {
        virtualX = 0.0
        virtualY = 0.0
        menuCursorX = (width / 2f).coerceAtLeast(0f)
        menuCursorY = (height / 2f).coerceAtLeast(0f)
    }

    private fun cancelLongPressTimer() {
        removeCallbacks(longPressRunnable)
    }

    @SuppressLint("ClickableViewAccessibility")
    override fun onTouchEvent(event: MotionEvent): Boolean {
        val grabbed = GameHost.grabbed
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                lastX = event.x
                lastY = event.y
                downX = event.x
                downY = event.y
                moved = false
                longPressFired = false
                doubleTapDragging = false
                secondPointerId = -1
                secondMoved = false

                if (grabbed) {
                    anchorX = event.x
                    anchorY = event.y
                    leftClickArmed = true
                    GameIpc.cursor(virtualX.toFloat(), virtualY.toFloat())
                } else if (virtualMouseEnabled) {
                    // 虚拟鼠标开启：触控板相对拖动模式（按下不跳光标、不立刻按左键）
                    ensureMenuCursorInitialized()
                    controls?.moveCursor(menuCursorX, menuCursorY)
                    GameIpc.cursor(menuCursorX, menuCursorY)
                    val now = System.currentTimeMillis()
                    if (now - lastTapUpAt in 1..260) {
                        // 双击并按住拖动 = 左键按住拖拽（拖物品/滚动条）
                        doubleTapDragging = true
                        GameIpc.mouse(0, 1, 0)
                        cancelLongPressTimer()
                    } else {
                        cancelLongPressTimer()
                        postDelayed(longPressRunnable, 500)
                    }
                } else {
                    // 虚拟鼠标关闭：直接触碰模式（点哪儿光标到哪儿并按下左键）
                    menuCursorX = event.x
                    menuCursorY = event.y
                    GameIpc.cursor(event.x, event.y)
                    GameIpc.mouse(0, 1, 0)
                    leftDown = true
                    cancelLongPressTimer()
                    postDelayed(longPressRunnable, 550)
                }
            }
            MotionEvent.ACTION_POINTER_DOWN -> {
                if (grabbed) {
                    if (event.pointerCount >= 2 && !rightHeld) {
                        rightHeld = true
                        leftClickArmed = false
                        GameIpc.mouse(1, 1, 0)
                    }
                } else if (event.pointerCount >= 2 && secondPointerId < 0) {
                    cancelLongPressTimer()
                    if (leftDown) {
                        GameIpc.mouse(0, 0, 0)
                        leftDown = false
                    }
                    if (doubleTapDragging) {
                        GameIpc.mouse(0, 0, 0)
                        doubleTapDragging = false
                    }
                    secondPointerId = event.getPointerId(event.actionIndex)
                    secondAnchorY = event.getY(event.actionIndex)
                    secondMoved = false
                }
            }
            MotionEvent.ACTION_MOVE -> {
                if (grabbed) {
                    val dx = event.x - anchorX
                    val dy = event.y - anchorY
                    anchorX = event.x
                    anchorY = event.y
                    virtualX += (dx * lookSensitivity).toDouble()
                    virtualY += (dy * lookSensitivity).toDouble()
                    GameIpc.cursor(virtualX.toFloat(), virtualY.toFloat())
                    if (abs(event.x - downX) > 20f || abs(event.y - downY) > 20f) {
                        moved = true
                    }
                } else if (secondPointerId >= 0) {
                    val idx = event.findPointerIndex(secondPointerId)
                    if (idx >= 0) {
                        val dy = event.getY(idx) - secondAnchorY
                        secondAnchorY = event.getY(idx)
                        if (abs(dy) >= 1f) {
                            secondMoved = true
                            GameIpc.scroll(0.0, (dy * 0.12 * cursorSensitivity).toDouble())
                        }
                    }
                    lastX = event.x
                    lastY = event.y
                } else if (virtualMouseEnabled) {
                    // 虚拟鼠标：手指相对位移推动光标
                    val dx = event.x - lastX
                    val dy = event.y - lastY
                    lastX = event.x
                    lastY = event.y
                    if (abs(event.x - downX) > 16f || abs(event.y - downY) > 16f) {
                        moved = true
                        cancelLongPressTimer()
                    }
                    if (dx != 0f || dy != 0f) {
                        ensureMenuCursorInitialized()
                        menuCursorX += dx * cursorSensitivity
                        menuCursorY += dy * cursorSensitivity
                        clampMenuCursor()
                        controls?.moveCursor(menuCursorX, menuCursorY)
                        GameIpc.cursor(menuCursorX, menuCursorY)
                    }
                } else {
                    // 关闭虚拟鼠标：直接触碰跟随手指
                    menuCursorX = event.x
                    menuCursorY = event.y
                    GameIpc.cursor(event.x, event.y)
                    if (abs(event.x - downX) > 20f || abs(event.y - downY) > 20f) {
                        moved = true
                        cancelLongPressTimer()
                    }
                    lastX = event.x
                    lastY = event.y
                }
            }
            MotionEvent.ACTION_POINTER_UP -> {
                if (grabbed) {
                    if (rightHeld && event.pointerCount <= 2) {
                        rightHeld = false
                        GameIpc.mouse(1, 0, 0)
                    }
                } else if (event.getPointerId(event.actionIndex) == secondPointerId) {
                    // 虚拟鼠标模式下双指轻点 = 右键单击
                    if (virtualMouseEnabled && !secondMoved) {
                        ensureMenuCursorInitialized()
                        GameIpc.cursor(menuCursorX, menuCursorY)
                        GameIpc.mouse(1, 1, 0)
                        GameIpc.mouse(1, 0, 0)
                    }
                    secondPointerId = -1
                    secondMoved = false
                }
            }
            MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                if (grabbed) {
                    if (rightHeld) {
                        rightHeld = false
                        GameIpc.mouse(1, 0, 0)
                    }
                    if (leftClickArmed && !moved && event.actionMasked == MotionEvent.ACTION_UP) {
                        GameIpc.mouse(0, 1, 0)
                        GameIpc.mouse(0, 0, 0)
                    }
                    leftClickArmed = false
                } else if (virtualMouseEnabled) {
                    cancelLongPressTimer()
                    if (doubleTapDragging) {
                        GameIpc.mouse(0, 0, 0)
                        doubleTapDragging = false
                        lastTapUpAt = 0L
                    } else if (longPressFired) {
                        GameIpc.mouse(1, 0, 0)
                        longPressFired = false
                        lastTapUpAt = 0L
                    } else if (!moved && event.actionMasked == MotionEvent.ACTION_UP) {
                        // 单指轻点 = 在虚拟光标当前位置左键单击
                        ensureMenuCursorInitialized()
                        GameIpc.cursor(menuCursorX, menuCursorY)
                        GameIpc.mouse(0, 1, 0)
                        GameIpc.mouse(0, 0, 0)
                        lastTapUpAt = System.currentTimeMillis()
                    }
                    secondPointerId = -1
                    secondMoved = false
                } else {
                    cancelLongPressTimer()
                    if (longPressFired) {
                        GameIpc.mouse(1, 0, 0)
                    } else {
                        if (leftDown) GameIpc.mouse(0, 0, 0)
                        if (event.actionMasked == MotionEvent.ACTION_UP) {
                            menuCursorX = event.x
                            menuCursorY = event.y
                            GameIpc.cursor(event.x, event.y)
                        }
                    }
                    longPressFired = false
                    leftDown = false
                    secondPointerId = -1
                    secondMoved = false
                }
            }
        }
        return true
    }
}
