package com.quartz.launcher

import android.annotation.SuppressLint
import android.content.Context
import android.view.MotionEvent
import android.view.View
import kotlin.math.abs

/**
 * Sunrise 游戏画面区触摸路由：与 Java 版 `GameView` 保持一致的双模式触控/虚拟鼠标：
 *
 * 1. **虚拟鼠标开启（`virtualMouseEnabled = true`，默认）**：
 *    - 全屏作为触控板相对拖动光标（按下不瞬移、不立刻按下左键），发送 `PHASE_HOVER (4)`；
 *    - 单指轻点 = 在当前光标位置左键单击；
 *    - 双击按住拖动 = 左键按住拖拽（拖物品/滚动条），抬起释放；
 *    - 单指长按（>= 500ms 未移动）= 右键按住，抬起释放；
 *    - 双指轻点 = 右键单击；双指上下滑动 = 滚轮。
 * 2. **虚拟鼠标关闭（`virtualMouseEnabled = false`，直触 + 视角模式）**：
 *    - 隐藏虚拟鼠标箭头；
 *    - 起点横坐标 < 50% → 直接触碰鼠标（`PHASE_BEGAN/MOVED/ENDED`，直接点哪儿按哪儿）；
 *    - 起点横坐标 >= 50% → 滑动转动视角（`nativeTurnJNI`，受 `lookSensitivity` 调节）；
 *    - 并发第二指 → 纵向滚轮（`nativeScrollJNI`）。
 */
class SunriseGameView(context: Context) : View(context) {

    companion object {
        private const val PHASE_BEGAN = 0
        private const val PHASE_MOVED = 1
        private const val PHASE_ENDED = 2
        private const val PHASE_CANCELLED = 3
        private const val PHASE_HOVER = 4

        private const val ROLE_MOUSE = 0
        private const val ROLE_TURN = 1
        private const val ROLE_SCROLL = 2

        private const val TURN_DEG_PER_LOGICAL_PX = 0.5f
        private const val SCROLL_PX_PER_LINE = 48.0f
        private const val SCROLL_STEP_THRESHOLD = 0.25f
    }

    private var virtualMouseEnabled: Boolean = true
    private var lookSensitivity: Float = 1.0f
    private var cursorSensitivity: Float = 1.0f

    // 虚拟鼠标光标位置（物理像素）
    private var menuCursorX = -1f
    private var menuCursorY = -1f

    // 虚拟鼠标触控板状态
    private var primaryPointerId = -1
    private var downX = 0f
    private var downY = 0f
    private var trackLastX = 0f
    private var trackLastY = 0f
    private var moved = false
    private var doubleTapDragging = false
    private var lastTapUpAt = 0L
    private var longPressFired = false
    private var secondPointerId = -1
    private var secondAnchorY = 0f
    private var secondMoved = false

    // 直触 + 视角模式（virtualMouseEnabled = false）
    private val roles = mutableMapOf<Int, Int>()
    private val lastX = mutableMapOf<Int, Float>()
    private val lastY = mutableMapOf<Int, Float>()

    private var controls: GameControls? = null

    private val longPressRunnable = Runnable {
        if (!virtualMouseEnabled || primaryPointerId < 0) return@Runnable
        if (moved || doubleTapDragging) return@Runnable
        if (abs(trackLastX - downX) > 20f || abs(trackLastY - downY) > 20f) return@Runnable
        longPressFired = true
        ensureCursorInitialized()
        GameSunriseActivity.nativeTouchJNI(menuCursorX, menuCursorY, PHASE_HOVER, 1L)
        GameSunriseActivity.nativeMouseJNI(1, 1)
    }

    init {
        val (look, cursor) = ControlLayoutStore.readSensitivity(context)
        lookSensitivity = look
        cursorSensitivity = cursor
        virtualMouseEnabled = ControlLayoutStore.readVirtualMouseEnabled(context)
    }

    fun attachControls(c: GameControls) {
        controls = c
        c.setGrabbed(!virtualMouseEnabled)
        c.syncVirtualMouseState(virtualMouseEnabled)
        c.onVirtualMouseChanged = { enabled ->
            setVirtualMouseEnabled(enabled)
        }
        c.onSensitivityChanged = { look, cursor ->
            lookSensitivity = look
            cursorSensitivity = cursor
        }
        if (virtualMouseEnabled) {
            post {
                ensureCursorInitialized()
                c.moveCursor(menuCursorX, menuCursorY)
            }
        }
    }

    fun setVirtualMouseEnabled(enabled: Boolean) {
        if (virtualMouseEnabled == enabled) return
        virtualMouseEnabled = enabled
        removeCallbacks(longPressRunnable)
        if (doubleTapDragging) {
            GameSunriseActivity.nativeMouseJNI(0, 0)
            doubleTapDragging = false
        }
        if (longPressFired) {
            GameSunriseActivity.nativeMouseJNI(1, 0)
            longPressFired = false
        }
        primaryPointerId = -1
        secondPointerId = -1
        roles.clear()
        lastX.clear()
        lastY.clear()
        controls?.setGrabbed(!enabled)
        controls?.syncVirtualMouseState(enabled)
        if (enabled) {
            ensureCursorInitialized()
            controls?.moveCursor(menuCursorX, menuCursorY)
            GameSunriseActivity.nativeTouchJNI(menuCursorX, menuCursorY, PHASE_HOVER, 1L)
        }
    }

    private fun ensureCursorInitialized() {
        if (menuCursorX < 0f || menuCursorY < 0f) {
            menuCursorX = (width / 2f).coerceAtLeast(0f)
            menuCursorY = (height / 2f).coerceAtLeast(0f)
        }
    }

    private fun clampCursor() {
        val maxW = width.toFloat().coerceAtLeast(1f)
        val maxH = height.toFloat().coerceAtLeast(1f)
        menuCursorX = menuCursorX.coerceIn(0f, maxW)
        menuCursorY = menuCursorY.coerceIn(0f, maxH)
    }

    @SuppressLint("ClickableViewAccessibility")
    override fun onTouchEvent(event: MotionEvent): Boolean {
        val density = resources.displayMetrics.density.coerceAtLeast(1f)
        if (virtualMouseEnabled) {
            return handleVirtualMouseTouch(event, density)
        }
        return handleDirectTouch(event, density)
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
                GameSunriseActivity.nativeTouchJNI(menuCursorX, menuCursorY, PHASE_HOVER, 1L)

                val now = System.currentTimeMillis()
                if (now - lastTapUpAt in 1..260) {
                    doubleTapDragging = true
                    GameSunriseActivity.nativeMouseJNI(0, 1)
                    removeCallbacks(longPressRunnable)
                } else {
                    removeCallbacks(longPressRunnable)
                    postDelayed(longPressRunnable, 500)
                }
            }
            MotionEvent.ACTION_POINTER_DOWN -> {
                if (event.pointerCount == 2 && secondPointerId == -1) {
                    val idx = event.actionIndex
                    secondPointerId = event.getPointerId(idx)
                    secondAnchorY = event.getY(idx)
                    secondMoved = false
                    removeCallbacks(longPressRunnable)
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
                        removeCallbacks(longPressRunnable)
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
                        GameSunriseActivity.nativeTouchJNI(menuCursorX, menuCursorY, PHASE_HOVER, 1L)
                    }
                }
            }
            MotionEvent.ACTION_POINTER_UP -> {
                val upId = event.getPointerId(event.actionIndex)
                if (upId == secondPointerId) {
                    if (!secondMoved && !moved) {
                        ensureCursorInitialized()
                        GameSunriseActivity.nativeTouchJNI(menuCursorX, menuCursorY, PHASE_HOVER, 1L)
                        GameSunriseActivity.nativeMouseJNI(1, 1)
                        GameSunriseActivity.nativeMouseJNI(1, 0)
                    }
                    secondPointerId = -1
                }
            }
            MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                removeCallbacks(longPressRunnable)
                if (longPressFired) {
                    GameSunriseActivity.nativeMouseJNI(1, 0)
                    longPressFired = false
                } else if (doubleTapDragging) {
                    GameSunriseActivity.nativeMouseJNI(0, 0)
                    doubleTapDragging = false
                    lastTapUpAt = 0L
                } else if (!moved && secondPointerId == -1) {
                    ensureCursorInitialized()
                    GameSunriseActivity.nativeTouchJNI(menuCursorX, menuCursorY, PHASE_HOVER, 1L)
                    GameSunriseActivity.nativeMouseJNI(0, 1)
                    GameSunriseActivity.nativeMouseJNI(0, 0)
                    lastTapUpAt = System.currentTimeMillis()
                }
                primaryPointerId = -1
                secondPointerId = -1
            }
        }
        return true
    }

    private fun handleDirectTouch(event: MotionEvent, density: Float): Boolean {
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN, MotionEvent.ACTION_POINTER_DOWN -> {
                val idx = event.actionIndex
                val id = event.getPointerId(idx)
                val x = event.getX(idx)
                val y = event.getY(idx)
                val concurrent = roles.isNotEmpty()
                val role = when {
                    concurrent -> ROLE_SCROLL
                    x < width / 2f -> ROLE_MOUSE
                    else -> ROLE_TURN
                }
                roles[id] = role
                lastX[id] = x
                lastY[id] = y
                if (role == ROLE_MOUSE) {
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
                            GameSunriseActivity.nativeTouchJNI(x, y, PHASE_MOVED, id.toLong())
                        }
                        ROLE_TURN -> {
                            val dx = x - (lastX[id] ?: x)
                            val dy = y - (lastY[id] ?: y)
                            if (dx != 0f || dy != 0f) {
                                GameSunriseActivity.nativeTurnJNI(
                                    dx / density * TURN_DEG_PER_LOGICAL_PX * lookSensitivity,
                                    -dy / density * TURN_DEG_PER_LOGICAL_PX * lookSensitivity
                                )
                            }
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
                        GameSunriseActivity.nativeTouchJNI(
                            event.getX(i), event.getY(i), phase, id.toLong()
                        )
                    }
                    lastX.remove(id)
                    lastY.remove(id)
                }
            }
        }
        return true
    }
}
