package com.quartz.launcher

import android.annotation.SuppressLint
import android.content.Context
import android.view.MotionEvent
import android.view.View
import kotlin.math.abs

/**
 * Sunrise 游戏画面区触摸路由：与 Java 版 `GameView` 保持一致的「引擎锁定态 + 菜单双模式」：
 *
 * 1. **世界内锁定态（`engineGrabbed = true`，由引擎 `sunrise_embed_is_grabbed()` 自动同步）**：
 *    - 自动显示游戏内控件（摇杆/WASD/跳跃/攻击/放置/快捷栏）并隐藏虚拟鼠标光标；
 *    - 全屏任意位置单指拖动 = 转动视角（`nativeTurnJNI`，受 `lookSensitivity` 调节）；
 *    - 单指轻点 = 右键单击（交互/放置）；单指长按 = 左键按住（挖掘/攻击），抬起释放；
 *    - 双指上下滑动 = 滚轮切换快捷栏（`nativeScrollJNI`）。
 * 2. **菜单态 + 虚拟鼠标开启（`engineGrabbed = false, virtualMouseEnabled = true`）**：
 *    - 全屏作为触控板相对拖动光标（按下不瞬移、不立刻按下左键），发送 `PHASE_HOVER (4)`；
 *    - 单指轻点 = 在当前光标位置左键单击；
 *    - 双击按住拖动 = 左键按住拖拽（拖物品/滚动条），抬起释放；
 *    - 单指长按（>= 500ms 未移动）= 右键按住，抬起释放；
 *    - 双指轻点 = 右键单击；双指上下滑动 = 滚轮。
 * 3. **菜单态 + 虚拟鼠标关闭（`engineGrabbed = false, virtualMouseEnabled = false`，直触模式）**：
 *    - 隐藏虚拟鼠标箭头；
 *    - 全屏任意位置直接触碰鼠标（`PHASE_BEGAN/MOVED/ENDED`，点哪儿按哪儿）；
 *    - 并发第二指 = 纵向滚轮（`nativeScrollJNI`）。
 */
class SunriseGameView(context: Context) : View(context) {

    companion object {
        private const val PHASE_BEGAN = 0
        private const val PHASE_MOVED = 1
        private const val PHASE_ENDED = 2
        private const val PHASE_CANCELLED = 3
        private const val PHASE_HOVER = 4

        private const val ROLE_MOUSE = 0
        private const val ROLE_SCROLL = 2

        private const val TURN_DEG_PER_LOGICAL_PX = 0.5f
        private const val SCROLL_PX_PER_LINE = 48.0f
        private const val SCROLL_STEP_THRESHOLD = 0.25f
    }

    private var engineGrabbed: Boolean = false
    private var virtualMouseEnabled: Boolean = true
    private var lookSensitivity: Float = 1.0f
    private var cursorSensitivity: Float = 1.0f

    // 虚拟鼠标光标位置（物理像素）
    private var menuCursorX = -1f
    private var menuCursorY = -1f

    // 虚拟鼠标触控板 & 世界态单指共享状态
    private var primaryPointerId = -1
    private var downX = 0f
    private var downY = 0f
    private var trackLastX = 0f
    private var trackLastY = 0f
    private var moved = false
    private var doubleTapDragging = false
    private var lastTapUpAt = 0L
    private var longPressFired = false
    private var grabbedLeftHeld = false
    private var secondPointerId = -1
    private var secondAnchorY = 0f
    private var secondMoved = false

    // 菜单直触模式（engineGrabbed = false, virtualMouseEnabled = false）
    private val roles = mutableMapOf<Int, Int>()
    private val lastX = mutableMapOf<Int, Float>()
    private val lastY = mutableMapOf<Int, Float>()

    private var controls: GameControls? = null

    private val menuLongPressRunnable = Runnable {
        if (engineGrabbed || !virtualMouseEnabled || primaryPointerId < 0) return@Runnable
        if (moved || doubleTapDragging) return@Runnable
        if (abs(trackLastX - downX) > 20f || abs(trackLastY - downY) > 20f) return@Runnable
        longPressFired = true
        ensureCursorInitialized()
        syncAndHoverCursor()
        GameSunriseActivity.nativeMouseJNI(1, 1)
    }

    private val grabbedLongPressRunnable = Runnable {
        if (!engineGrabbed || primaryPointerId < 0) return@Runnable
        if (moved || secondPointerId != -1) return@Runnable
        if (abs(trackLastX - downX) > 20f || abs(trackLastY - downY) > 20f) return@Runnable
        grabbedLeftHeld = true
        GameSunriseActivity.nativeMouseJNI(0, 1)
    }

    init {
        val (look, cursor) = ControlLayoutStore.readSensitivity(context)
        lookSensitivity = look
        cursorSensitivity = cursor
        virtualMouseEnabled = ControlLayoutStore.readVirtualMouseEnabled(context)
    }

    fun attachControls(c: GameControls) {
        controls = c
        c.setGrabbed(engineGrabbed)
        c.syncVirtualMouseState(virtualMouseEnabled)
        c.onVirtualMouseChanged = { enabled ->
            setVirtualMouseEnabled(enabled)
        }
        c.onSensitivityChanged = { look, cursor ->
            lookSensitivity = look
            cursorSensitivity = cursor
        }
        if (!engineGrabbed && virtualMouseEnabled) {
            post {
                ensureCursorInitialized()
                c.moveCursor(menuCursorX, menuCursorY)
                syncAndHoverCursor()
            }
        }
    }

    /** 由 GameSunriseActivity 定时轮询 sunrise_embed_is_grabbed() 后回调。 */
    fun syncEngineGrabbed(grabbed: Boolean) {
        if (engineGrabbed == grabbed) return
        resetActiveTouches()
        engineGrabbed = grabbed
        controls?.setGrabbed(grabbed)
        if (!grabbed && virtualMouseEnabled) {
            ensureCursorInitialized()
            controls?.moveCursor(menuCursorX, menuCursorY)
            syncAndHoverCursor()
        }
    }

    fun setVirtualMouseEnabled(enabled: Boolean) {
        if (virtualMouseEnabled == enabled) return
        resetActiveTouches()
        virtualMouseEnabled = enabled
        controls?.syncVirtualMouseState(enabled)
        if (!engineGrabbed && enabled) {
            ensureCursorInitialized()
            controls?.moveCursor(menuCursorX, menuCursorY)
            syncAndHoverCursor()
        }
    }

    private fun resetActiveTouches() {
        removeCallbacks(menuLongPressRunnable)
        removeCallbacks(grabbedLongPressRunnable)
        if (doubleTapDragging) {
            GameSunriseActivity.nativeTouchJNI(menuCursorX, menuCursorY, PHASE_ENDED, 1L)
            doubleTapDragging = false
        }
        if (grabbedLeftHeld) {
            GameSunriseActivity.nativeMouseJNI(0, 0)
            grabbedLeftHeld = false
        }
        if (longPressFired) {
            GameSunriseActivity.nativeMouseJNI(1, 0)
            longPressFired = false
        }
        primaryPointerId = -1
        secondPointerId = -1
        moved = false
        secondMoved = false
        roles.clear()
        lastX.clear()
        lastY.clear()
    }

    private fun ensureCursorInitialized() {
        if (menuCursorX < 0f || menuCursorY < 0f) {
            val w = if (width > 0) width else resources.displayMetrics.widthPixels
            val h = if (height > 0) height else resources.displayMetrics.heightPixels
            menuCursorX = (w / 2f).coerceAtLeast(0f)
            menuCursorY = (h / 2f).coerceAtLeast(0f)
        }
    }

    private fun clampCursor() {
        val w = if (width > 0) width else resources.displayMetrics.widthPixels
        val h = if (height > 0) height else resources.displayMetrics.heightPixels
        val maxW = w.toFloat().coerceAtLeast(1f)
        val maxH = h.toFloat().coerceAtLeast(1f)
        menuCursorX = menuCursorX.coerceIn(0f, maxW)
        menuCursorY = menuCursorY.coerceIn(0f, maxH)
    }

    private fun syncAndHoverCursor() {
        GameIpc.syncCursor(menuCursorX, menuCursorY)
        GameSunriseActivity.nativeTouchJNI(menuCursorX, menuCursorY, PHASE_HOVER, 1L)
    }

    @SuppressLint("ClickableViewAccessibility")
    override fun onTouchEvent(event: MotionEvent): Boolean {
        val density = resources.displayMetrics.density.coerceAtLeast(1f)
        if (engineGrabbed) {
            return handleGrabbedTouch(event, density)
        }
        if (virtualMouseEnabled) {
            return handleVirtualMouseTouch(event, density)
        }
        return handleMenuDirectTouch(event, density)
    }

    /** 世界内锁定视角态：全屏滑动转视角，轻点右键交互，长按左键挖掘，双指滚轮切快捷栏。 */
    private fun handleGrabbedTouch(event: MotionEvent, density: Float): Boolean {
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                primaryPointerId = event.getPointerId(0)
                downX = event.getX(0)
                downY = event.getY(0)
                trackLastX = downX
                trackLastY = downY
                moved = false
                grabbedLeftHeld = false
                secondPointerId = -1
                secondMoved = false
                removeCallbacks(grabbedLongPressRunnable)
                postDelayed(grabbedLongPressRunnable, 350)
            }
            MotionEvent.ACTION_POINTER_DOWN -> {
                if (event.pointerCount == 2 && secondPointerId == -1) {
                    val idx = event.actionIndex
                    secondPointerId = event.getPointerId(idx)
                    secondAnchorY = event.getY(idx)
                    secondMoved = false
                    removeCallbacks(grabbedLongPressRunnable)
                }
            }
            MotionEvent.ACTION_MOVE -> {
                if (secondPointerId != -1) {
                    val idx = event.findPointerIndex(secondPointerId)
                    if (idx >= 0) {
                        val y = event.getY(idx)
                        val steps = (secondAnchorY - y) / density / SCROLL_PX_PER_LINE
                        if (abs(y - secondAnchorY) > 12f) {
                            secondMoved = true
                        }
                        if (abs(steps) >= SCROLL_STEP_THRESHOLD) {
                            GameSunriseActivity.nativeScrollJNI(width / 2f, height / 2f, steps)
                            secondAnchorY = y
                        }
                    }
                    return true
                }
                val idx = event.findPointerIndex(primaryPointerId)
                if (idx >= 0) {
                    val x = event.getX(idx)
                    val y = event.getY(idx)
                    if (abs(x - downX) > 12f || abs(y - downY) > 12f) {
                        moved = true
                        removeCallbacks(grabbedLongPressRunnable)
                    }
                    val dx = x - trackLastX
                    val dy = y - trackLastY
                    trackLastX = x
                    trackLastY = y
                    if (dx != 0f || dy != 0f) {
                        GameSunriseActivity.nativeTurnJNI(
                            dx / density * TURN_DEG_PER_LOGICAL_PX * lookSensitivity,
                            -dy / density * TURN_DEG_PER_LOGICAL_PX * lookSensitivity
                        )
                    }
                }
            }
            MotionEvent.ACTION_POINTER_UP -> {
                val upId = event.getPointerId(event.actionIndex)
                if (upId == secondPointerId) {
                    secondPointerId = -1
                }
            }
            MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                removeCallbacks(grabbedLongPressRunnable)
                if (grabbedLeftHeld) {
                    GameSunriseActivity.nativeMouseJNI(0, 0)
                    grabbedLeftHeld = false
                } else if (event.actionMasked == MotionEvent.ACTION_UP && !moved && secondPointerId == -1 && !secondMoved) {
                    // 短按轻点：右键单击（放置/交互）
                    GameSunriseActivity.nativeMouseJNI(1, 1)
                    postDelayed({ GameSunriseActivity.nativeMouseJNI(1, 0) }, 45)
                }
                primaryPointerId = -1
                secondPointerId = -1
                moved = false
                secondMoved = false
            }
        }
        return true
    }

    private fun handleVirtualMouseTouch(event: MotionEvent, density: Float): Boolean {
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                ensureCursorInitialized()
                primaryPointerId = event.getPointerId(0)
                downX = event.getX(0)
                downY = event.getY(0)
                trackLastX = downX
                trackLastY = downY
                moved = false
                longPressFired = false
                doubleTapDragging = false
                secondPointerId = -1
                secondMoved = false

                controls?.moveCursor(menuCursorX, menuCursorY)
                syncAndHoverCursor()

                val now = System.currentTimeMillis()
                if (now - lastTapUpAt in 1..260) {
                    doubleTapDragging = true
                    GameIpc.syncCursor(menuCursorX, menuCursorY)
                    GameSunriseActivity.nativeTouchJNI(menuCursorX, menuCursorY, PHASE_BEGAN, 1L)
                    removeCallbacks(menuLongPressRunnable)
                } else {
                    removeCallbacks(menuLongPressRunnable)
                    postDelayed(menuLongPressRunnable, 500)
                }
            }
            MotionEvent.ACTION_POINTER_DOWN -> {
                if (event.pointerCount == 2 && secondPointerId == -1) {
                    val idx = event.actionIndex
                    secondPointerId = event.getPointerId(idx)
                    secondAnchorY = event.getY(idx)
                    secondMoved = false
                    removeCallbacks(menuLongPressRunnable)
                }
            }
            MotionEvent.ACTION_MOVE -> {
                if (secondPointerId != -1) {
                    val idx = event.findPointerIndex(secondPointerId)
                    if (idx >= 0) {
                        val y = event.getY(idx)
                        val steps = (secondAnchorY - y) / density / SCROLL_PX_PER_LINE
                        if (abs(y - secondAnchorY) > 12f) {
                            secondMoved = true
                        }
                        if (abs(steps) >= SCROLL_STEP_THRESHOLD) {
                            GameSunriseActivity.nativeScrollJNI(menuCursorX, menuCursorY, steps)
                            secondAnchorY = y
                        }
                    }
                    return true
                }
                val idx = event.findPointerIndex(primaryPointerId)
                if (idx >= 0) {
                    val x = event.getX(idx)
                    val y = event.getY(idx)
                    if (abs(x - downX) > 12f || abs(y - downY) > 12f) {
                        moved = true
                        removeCallbacks(menuLongPressRunnable)
                    }
                    val dx = (x - trackLastX) * cursorSensitivity
                    val dy = (y - trackLastY) * cursorSensitivity
                    trackLastX = x
                    trackLastY = y
                    if (dx != 0f || dy != 0f) {
                        menuCursorX += dx
                        menuCursorY += dy
                        clampCursor()
                        controls?.moveCursor(menuCursorX, menuCursorY)
                        GameIpc.syncCursor(menuCursorX, menuCursorY)
                        GameSunriseActivity.nativeTouchJNI(
                            menuCursorX,
                            menuCursorY,
                            if (doubleTapDragging) PHASE_MOVED else PHASE_HOVER,
                            1L
                        )
                    }
                }
            }
            MotionEvent.ACTION_POINTER_UP -> {
                val upId = event.getPointerId(event.actionIndex)
                if (upId == secondPointerId) {
                    if (!secondMoved && !moved) {
                        ensureCursorInitialized()
                        syncAndHoverCursor()
                        GameSunriseActivity.nativeMouseJNI(1, 1)
                        postDelayed({ GameSunriseActivity.nativeMouseJNI(1, 0) }, 45)
                    }
                    secondPointerId = -1
                }
            }
            MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                removeCallbacks(menuLongPressRunnable)
                if (longPressFired) {
                    GameSunriseActivity.nativeMouseJNI(1, 0)
                    longPressFired = false
                } else if (doubleTapDragging) {
                    GameSunriseActivity.nativeTouchJNI(menuCursorX, menuCursorY, PHASE_ENDED, 1L)
                    doubleTapDragging = false
                    lastTapUpAt = 0L
                } else if (event.actionMasked == MotionEvent.ACTION_UP && !moved && secondPointerId == -1) {
                    ensureCursorInitialized()
                    val cx = menuCursorX
                    val cy = menuCursorY
                    GameIpc.syncCursor(cx, cy)
                    GameSunriseActivity.nativeTouchJNI(cx, cy, PHASE_BEGAN, 1L)
                    postDelayed({
                        GameSunriseActivity.nativeTouchJNI(cx, cy, PHASE_ENDED, 1L)
                    }, 35)
                    lastTapUpAt = System.currentTimeMillis()
                }
                primaryPointerId = -1
                secondPointerId = -1
            }
        }
        return true
    }

    /** 菜单直触模式：全屏任意位置直接点按/拖拽，第二指滚轮。 */
    private fun handleMenuDirectTouch(event: MotionEvent, density: Float): Boolean {
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN, MotionEvent.ACTION_POINTER_DOWN -> {
                val idx = event.actionIndex
                val id = event.getPointerId(idx)
                val x = event.getX(idx)
                val y = event.getY(idx)
                val role = if (roles.isNotEmpty()) ROLE_SCROLL else ROLE_MOUSE
                roles[id] = role
                lastX[id] = x
                lastY[id] = y
                if (role == ROLE_MOUSE) {
                    GameIpc.syncCursor(x, y)
                    GameSunriseActivity.nativeTouchJNI(x, y, PHASE_BEGAN, id.toLong())
                }
            }
            MotionEvent.ACTION_MOVE -> {
                for (i in 0 until event.pointerCount) {
                    val id = event.getPointerId(i)
                    val role = roles[id] ?: continue
                    val x = event.getX(i)
                    val y = event.getY(i)
                    when (role) {
                        ROLE_MOUSE -> {
                            GameIpc.syncCursor(x, y)
                            GameSunriseActivity.nativeTouchJNI(x, y, PHASE_MOVED, id.toLong())
                        }
                        ROLE_SCROLL -> {
                            val py = lastY[id] ?: y
                            val steps = (py - y) / density / SCROLL_PX_PER_LINE
                            if (abs(steps) >= SCROLL_STEP_THRESHOLD) {
                                GameSunriseActivity.nativeScrollJNI(x, y, steps)
                                lastY[id] = y
                            }
                        }
                    }
                    lastX[id] = x
                    lastY[id] = y
                }
            }
            MotionEvent.ACTION_POINTER_UP, MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                val phase = if (event.actionMasked == MotionEvent.ACTION_CANCEL) {
                    PHASE_CANCELLED
                } else {
                    PHASE_ENDED
                }
                val ids: List<Int> = if (event.actionMasked == MotionEvent.ACTION_CANCEL) {
                    roles.keys.toList()
                } else {
                    listOf(event.getPointerId(event.actionIndex))
                }
                for (id in ids) {
                    val role = roles.remove(id)
                    val i = event.findPointerIndex(id)
                    if (role == ROLE_MOUSE && i >= 0) {
                        val x = event.getX(i)
                        val y = event.getY(i)
                        GameIpc.syncCursor(x, y)
                        GameSunriseActivity.nativeTouchJNI(x, y, phase, id.toLong())
                    }
                    lastX.remove(id)
                    lastY.remove(id)
                }
            }
        }
        return true
    }
}
