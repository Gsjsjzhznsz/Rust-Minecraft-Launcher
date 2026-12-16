package com.quartz.launcher

import android.content.Context
import android.util.Log
import org.json.JSONArray
import org.json.JSONObject
import java.io.File

/**
 * 控件布局库 / 灵敏度 / 虚拟鼠标模式持久化的 Kotlin 读侧。
 * Rust 侧 quartz_core::controls 是布局库唯一权威（编辑器与通用导入器经 Tauri 命令写文件），
 * 这里负责读取布局、高级按钮校验容错，以及同步读写灵敏度与虚拟鼠标开关。
 */
object ControlLayoutStore {

        private const val TAG = "ControlLayoutStore"

    private var nativeReady = false
    init {
        nativeReady = try {
            System.loadLibrary("quartz_shell_lib")
            true
        } catch (_: Throwable) {
            false
        }
    }

    @JvmStatic
    private external fun nativeResolveActiveJson(
        gameRoot: String,
        width: Float,
        height: Float,
        density: Float,
        safeLeft: Float,
        safeTop: Float,
        safeRight: Float,
        safeBottom: Float,
    ): String?

    /** 按真机物理分辨率与安全区实时求值当前激活布局；返回 (layoutJson, viewportExact)。 */
    fun loadActiveLayoutForViewport(
        context: Context,
        width: Int,
        height: Int,
        density: Float,
        safeLeft: Int,
        safeTop: Int,
        safeRight: Int,
        safeBottom: Int,
    ): Pair<JSONObject, Boolean>? {
        if (nativeReady && width >= 320 && height >= 200) {
            try {
                val raw = nativeResolveActiveJson(
                    gameRoot(context).absolutePath,
                    width.toFloat(),
                    height.toFloat(),
                    density.coerceAtLeast(1f),
                    safeLeft.toFloat(),
                    safeTop.toFloat(),
                    safeRight.toFloat(),
                    safeBottom.toFloat(),
                )
                if (!raw.isNullOrBlank()) {
                    return Pair(JSONObject(raw), true)
                }
            } catch (e: Throwable) {
                Log.w(TAG, "nativeResolveActiveJson fallback: ${e.message}")
            }
        }
        val fallback = loadActiveLayout(context) ?: return null
        return Pair(fallback, false)
    }

    private val SPECIAL_ACTIONS = setOf(
        "ime",
        "sensitivity",
        "sprint",
        "pick",
        "mouse_toggle",
        "gui_toggle",
        "menu",
        "send_text",
        "layer_toggle",
    )

    fun gameRoot(context: Context): File {
        val marker = File(context.filesDir, "quartz-root.txt")
        val text = marker.takeIf { it.isFile }?.readText()?.trim()
        if (!text.isNullOrEmpty()) {
            val f = File(text)
            if (f.isDirectory) return f
        }
        return context.getExternalFilesDir(null) ?: context.filesDir
    }

    /** 当前 active 布局 JSON（无/解析失败/classic → null）。 */
    fun loadActiveLayout(context: Context): JSONObject? {
        return try {
            val dir = File(gameRoot(context), "controls")
            val ptr = File(dir, "active.json")
            if (!ptr.isFile) return null
            val id = JSONObject(ptr.readText()).optString("id")
            if (id.isNullOrEmpty() || id == "classic") return null
            val resolved = File(dir, "$id.resolved.json")
            if (resolved.isFile) return JSONObject(resolved.readText())
            val f = File(dir, "$id.json")
            if (!f.isFile) return null
            JSONObject(f.readText())
        } catch (e: Exception) {
            Log.w(TAG, "loadActiveLayout failed, fallback classic: ${e.message}")
            null
        }
    }

    /** 灵敏度（视角/光标），设置文件缺失或字段缺省 → 1.0。 */
    fun readSensitivity(context: Context): Pair<Float, Float> {
        return try {
            val f = File(File(gameRoot(context), ".minecraft/config"), "quartz-settings.json")
            val o = JSONObject(f.readText())
            Pair(
                o.optDouble("lookSensitivity", 1.0).toFloat().coerceIn(0.2f, 3.0f),
                o.optDouble("cursorSensitivity", 1.0).toFloat().coerceIn(0.2f, 3.0f),
            )
        } catch (e: Exception) {
            Pair(1.0f, 1.0f)
        }
    }

    /** 写回灵敏度（保留其余字段；失败静默）。 */
    fun writeSensitivity(context: Context, look: Float, cursor: Float) {
        updateSettings(context) { o ->
            o.put("lookSensitivity", Math.round(look.toDouble() * 100) / 100.0)
            o.put("cursorSensitivity", Math.round(cursor.toDouble() * 100) / 100.0)
        }
    }

    /** 读取虚拟鼠标开关（默认 true：触控板相对拖动 + 轻点点击；false：直接触碰）。 */
    fun readVirtualMouseEnabled(context: Context): Boolean {
        return try {
            val f = File(File(gameRoot(context), ".minecraft/config"), "quartz-settings.json")
            val o = JSONObject(f.readText())
            o.optBoolean("virtualMouseEnabled", true)
        } catch (_: Exception) {
            true
        }
    }

    /** 写回虚拟鼠标开关。 */
    fun writeVirtualMouseEnabled(context: Context, enabled: Boolean) {
        updateSettings(context) { o ->
            o.put("virtualMouseEnabled", enabled)
        }
    }

    /** 悬浮球与按键体验配置（持久化在 quartz-settings.json）。 */
    data class FloatingBallConfig(
        val normX: Float = 1.0f,
        val normY: Float = 0.28f,
        val autoSnap: Boolean = true,
        val autoHide: Boolean = true,
        val locked: Boolean = false,
        val controlsOpacity: Float = 1.0f,
    )

    fun readFloatingBallConfig(context: Context): FloatingBallConfig {
        return try {
            val f = File(File(gameRoot(context), ".minecraft/config"), "quartz-settings.json")
            val o = JSONObject(f.readText())
            FloatingBallConfig(
                normX = o.optDouble("ballNormX", 1.0).toFloat().coerceIn(0f, 1f),
                normY = o.optDouble("ballNormY", 0.28).toFloat().coerceIn(0f, 1f),
                autoSnap = o.optBoolean("ballAutoSnap", true),
                autoHide = o.optBoolean("ballAutoHide", true),
                locked = o.optBoolean("ballLocked", false),
                controlsOpacity = o.optDouble("controlsOpacity", 1.0).toFloat().coerceIn(0.15f, 1.0f),
            )
        } catch (_: Exception) {
            FloatingBallConfig()
        }
    }

    fun writeFloatingBallConfig(context: Context, cfg: FloatingBallConfig) {
        updateSettings(context) { o ->
            o.put("ballNormX", Math.round(cfg.normX.coerceIn(0f, 1f).toDouble() * 1000) / 1000.0)
            o.put("ballNormY", Math.round(cfg.normY.coerceIn(0f, 1f).toDouble() * 1000) / 1000.0)
            o.put("ballAutoSnap", cfg.autoSnap)
            o.put("ballAutoHide", cfg.autoHide)
            o.put("ballLocked", cfg.locked)
            o.put("controlsOpacity", Math.round(cfg.controlsOpacity.coerceIn(0.15f, 1.0f).toDouble() * 100) / 100.0)
        }
    }

    /** 读取当前激活布局 ID（缺省为 classic）。 */
    fun readActiveLayoutId(context: Context): String {
        return try {
            val ptr = File(File(gameRoot(context), "controls"), "active.json")
            if (!ptr.isFile) return "classic"
            JSONObject(ptr.readText()).optString("id", "classic").ifBlank { "classic" }
        } catch (_: Exception) {
            "classic"
        }
    }

    /** 列出可用控件布局（id -> 显示名称）。 */
    fun listAvailableLayouts(context: Context): List<Pair<String, String>> {
        val out = mutableListOf("classic" to "内置默认布局")
        try {
            val dir = File(gameRoot(context), "controls")
            val files = dir.listFiles()
                ?.filter { it.isFile && it.name.endsWith(".json") && it.name != "active.json" && !it.name.endsWith(".resolved.json") }
                ?.sortedBy { it.name.lowercase() }
                ?: emptyList()
            for (f in files) {
                val id = f.name.removeSuffix(".json")
                if (id.isBlank() || id == "classic") continue
                val label = try {
                    JSONObject(f.readText()).optString("name", id).ifBlank { id }
                } catch (_: Exception) {
                    id
                }
                out.add(id to label)
            }
        } catch (e: Exception) {
            Log.w(TAG, "listAvailableLayouts failed: ${e.message}")
        }
        return out
    }

    /** 写回当前激活布局 ID。 */
    fun writeActiveLayoutId(context: Context, id: String) {
        try {
            val dir = File(gameRoot(context), "controls")
            dir.mkdirs()
            val ptr = File(dir, "active.json")
            val obj = JSONObject().put("id", id)
            ptr.writeText(obj.toString(2))
        } catch (e: Exception) {
            Log.w(TAG, "writeActiveLayoutId failed: ${e.message}")
        }
    }

    private fun updateSettings(context: Context, mutate: (JSONObject) -> Unit) {
        try {
            val config = File(gameRoot(context), ".minecraft/config")
            config.mkdirs()
            val f = File(config, "quartz-settings.json")
            val o = if (f.isFile) JSONObject(f.readText()) else JSONObject()
            mutate(o)
            val tmp = File(config, "quartz-settings.json.tmp")
            tmp.writeText(o.toString(2))
            tmp.renameTo(f)
        } catch (e: Exception) {
            Log.w(TAG, "updateSettings failed: ${e.message}")
        }
    }

    /** 解析图层初始可见性表（layerId -> defaultVisible）。 */
    fun parseLayerDefaults(layout: JSONObject): Map<String, Boolean> {
        val out = mutableMapOf<String, Boolean>()
        val arr = layout.optJSONArray("layers") ?: return out
        for (i in 0 until arr.length()) {
            val l = arr.optJSONObject(i) ?: continue
            val id = l.optString("id")
            if (id.isNotEmpty()) {
                out[id] = l.optBoolean("defaultVisible", true)
            }
        }
        return out
    }

    /** 解析按钮的多键组合列表（支持 keys 数组与单 key 字段）。 */
    fun extractKeyCodes(b: JSONObject): List<Int> {
        val out = mutableListOf<Int>()
        val arr = b.optJSONArray("keys")
        if (arr != null) {
            for (i in 0 until arr.length()) {
                val k = arr.optInt(i, 0)
                if (k in 32..348 && k !in out) out.add(k)
            }
        }
        if (out.isEmpty()) {
            val single = b.optInt("key", 0)
            if (single in 32..348) out.add(single)
        }
        return out
    }

    /** 按钮数组解析容错（单条坏按钮跳过，不炸整层；支持全量高级类型）。 */
    fun parseButtons(layout: JSONObject): List<JSONObject> {
        val out = mutableListOf<JSONObject>()
        val arr = layout.optJSONArray("buttons") ?: return out
        for (i in 0 until arr.length()) {
            val b = arr.optJSONObject(i) ?: continue
            val kind = b.optString("kind")
            val ok = when (kind) {
                "key" -> extractKeyCodes(b).isNotEmpty()
                "mouse" -> b.optInt("mouseButton", -1) in 0..2
                "scroll" -> b.optDouble("scrollDelta", 0.0) != 0.0
                "special" -> {
                    val act = b.optString("action")
                    when (act) {
                        "send_text" -> b.optString("text").isNotBlank()
                        "layer_toggle" -> b.optString("targetLayer").isNotBlank()
                        else -> act in SPECIAL_ACTIONS
                    }
                }
                "drawer" -> b.optString("targetLayer").isNotBlank()
                "joystick" -> b.optInt("w", 0) >= 80 && b.optInt("h", 0) >= 80
                else -> false
            }
            if (ok) out.add(b)
        }
        return out
    }
}
