package com.quartz.launcher

import android.content.Context
import android.util.Log
import org.json.JSONArray
import org.json.JSONObject
import java.io.File

/**
 * v0.2.41 控件布局库 / 灵敏度持久化的 Kotlin 读侧（用户裁定「参考 FCL 和 ZL2
 * 升级控件系统」）。Rust 侧 quartz_core::controls 是布局库唯一权威（编辑器
 * 经 Tauri 命令写文件），这里只读：
 *
 * - 布局：`<game_root>/controls/active.json`（`{"id":...}` 指针）→
 *   `<game_root>/controls/<id>.json`。id = "classic" 或任何读取失败 → null
 *   （GameControls 走内置经典流式布局，永不白屏）。
 * - 灵敏度：`<game_root>/.minecraft/config/quartz-settings.json` 的
 *   lookSensitivity / cursorSensitivity（Rust settings.rs 同一文件，字段缺省 1.0）。
 *
 * game_root 解析：内部 filesDir 的 quartz-root.txt（Rust init_storage 落盘，
 * 授权路径 / 内部回退两种模式都会写）→ 缺省 getExternalFilesDir(null)。
 */
object ControlLayoutStore {

    private const val TAG = "ControlLayoutStore"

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

    /** 写回灵敏度（保留其余字段；失败静默 —— 灵敏度不该卡住游戏）。 */
    fun writeSensitivity(context: Context, look: Float, cursor: Float) {
        try {
            val config = File(gameRoot(context), ".minecraft/config")
            config.mkdirs()
            val f = File(config, "quartz-settings.json")
            val o = if (f.isFile) JSONObject(f.readText()) else JSONObject()
            o.put("lookSensitivity", look.toDouble().let { Math.round(it * 100) / 100.0 })
            o.put("cursorSensitivity", cursor.toDouble().let { Math.round(it * 100) / 100.0 })
            val tmp = File(config, "quartz-settings.json.tmp")
            tmp.writeText(o.toString(2))
            tmp.renameTo(f)
        } catch (e: Exception) {
            Log.w(TAG, "writeSensitivity failed: ${e.message}")
        }
    }

    /** 按钮数组解析容错（单条坏按钮跳过，不炸整层）。 */
    fun parseButtons(layout: JSONObject): List<JSONObject> {
        val out = mutableListOf<JSONObject>()
        val arr = layout.optJSONArray("buttons") ?: return out
        for (i in 0 until arr.length()) {
            val b = arr.optJSONObject(i) ?: continue
            val kind = b.optString("kind")
            val ok = when (kind) {
                "key" -> b.optInt("key", 0) in 32..348
                "mouse" -> b.optInt("mouseButton", -1) in 0..2
                "scroll" -> b.optDouble("scrollDelta", 0.0) != 0.0
                "special" -> b.optString("action") in setOf("ime", "sensitivity", "sprint", "pick")
                "joystick" -> b.optInt("w", 0) >= 96 && b.optInt("h", 0) >= 96
                else -> false
            }
            if (ok) out.add(b)
        }
        return out
    }
}
