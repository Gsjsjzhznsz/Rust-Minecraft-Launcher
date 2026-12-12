package com.quartz.launcher

import android.annotation.SuppressLint
import android.content.Context
import android.view.MotionEvent
import android.view.View

/**
 * Sunrise 游戏画面区触摸路由（v0.2.78 宿主复用第三层）：NativeActivity
 * 路径里这段逻辑在 crates/sunrise-native routeTouch（引擎内 AInputQueue），
 * 宿主复用后输入权在 Java 视图层 —— 本 View 承担同款分区口径，逐条对齐
 * （crates/sunrise-native/src/lib.rs routeTouch / iOS QuartzSunriseUi.m
 * routeTouch）：
 * - 起点横坐标 < 50% 物理宽 → 鼠标指针：nativeTouch 完整相位直转（按下即
 *   左键、拖动移动指针 —— sunrise-embed PointerRouter 主指针语义，菜单/
 *   界面交互与桌面鼠标一致）；
 * - 起点横坐标 >= 50% → 视角：MOVE 增量（物理 px / density = 逻辑 px）×
 *   0.5 度/逻辑像素（QuartzRustMcUi.m dx*0.5f / -dy*0.5f 同系数，dy 取负
 *   —— 引擎 pitch 正=上，Android y 正=下）；
 * - 并发第二指 → 纵向滚轮：48 逻辑像素一行，步长阈值 0.25，向上拖=向上滚；
 * 坐标纪律：nativeTouch 传物理像素（sunrise_native 传 lx*scale 同口径）；
 * turn/scroll 增量传逻辑像素（灵敏度必须逐条一致）。
 *
 * 控件按钮不经过本 View（GameControls overlay 在上，触摸被按钮消费）；
 * 虚拟光标可视化：Mouse 角色移动时同步 GameControls.moveCursor（GameView
 * 菜单模式同款行为）。
 */
class SunriseGameView(context: Context) : View(context) {

    /** 角色常量（sunrise-native Role 枚举同语义）。 */
    private val ROLE_MOUSE = 0
    private val ROLE_TURN = 1
    private val ROLE_SCROLL = 2

    /** 视角：每逻辑像素 0.5 度（sunrise-native TURN_DEG_PER_LOGICAL_PX 同值）。 */
    private val TURN_DEG_PER_LOGICAL_PX = 0.5f

    /** 滚轮：48 逻辑像素一行（sunrise-native SCROLL_PX_PER_LINE 同值），阈值 0.25。 */
    private val SCROLL_PX_PER_LINE = 48.0f
    private val SCROLL_STEP_THRESHOLD = 0.25f

    /** pointerId → 角色（按下时定档，MOVE/UP 按档路由）。 */
    private val roles = mutableMapOf<Int, Int>()

    /** pointerId → 上一帧物理坐标（turn/scroll 增量基准）。 */
    private val lastX = mutableMapOf<Int, Float>()
    private val lastY = mutableMapOf<Int, Float>()

    /** 控件层引用（虚拟光标可视化同步；onCreate 装配时注入）。 */
    private var controls: GameControls? = null

    fun attachControls(c: GameControls) {
        controls = c
    }

    @SuppressLint("ClickableViewAccessibility")
    override fun onTouchEvent(event: MotionEvent): Boolean {
        val density = resources.displayMetrics.density
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN, MotionEvent.ACTION_POINTER_DOWN -> {
                val idx = event.actionIndex
                val id = event.getPointerId(idx)
                val x = event.getX(idx)
                val y = event.getY(idx)
                // 并发（已有手指未抬起）第二指 = 滚轮；否则按起点横坐标分
                // 鼠标/视角（物理半宽判定，sunrise-native 同口径）。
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
                    GameSunriseActivity.nativeTouchJNI(x, y, 0 /* PHASE_BEGAN */, id.toLong())
                    controls?.moveCursor(x, y)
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
                            GameSunriseActivity.nativeTouchJNI(x, y, 1 /* PHASE_MOVED */, id.toLong())
                            controls?.moveCursor(x, y)
                        }
                        ROLE_TURN -> {
                            val dx = x - (lastX[id] ?: x)
                            val dy = y - (lastY[id] ?: y)
                            if (dx != 0f || dy != 0f) {
                                // 物理 px → 逻辑 px（/density）→ 度；dy 取负。
                                GameSunriseActivity.nativeTurnJNI(
                                    dx / density * TURN_DEG_PER_LOGICAL_PX,
                                    -dy / density * TURN_DEG_PER_LOGICAL_PX
                                )
                            }
                        }
                        ROLE_SCROLL -> {
                            val py = lastY[id] ?: y
                            // (lastY - y)：向上拖 = 向上滚（sunrise-native 同向）。
                            val steps = (py - y) / density / SCROLL_PX_PER_LINE
                            if (kotlin.math.abs(steps) >= SCROLL_STEP_THRESHOLD) {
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
                    3 /* PHASE_CANCELLED */
                } else {
                    2 /* PHASE_ENDED */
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
                        // Up/Cancel 的动作指针坐标即该指末位（sunrise-native 同款）。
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
