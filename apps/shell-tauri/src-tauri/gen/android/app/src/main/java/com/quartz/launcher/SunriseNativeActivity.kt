package com.quartz.launcher

// android.app.NativeActivity / android.os.Bundle 不在 Kotlin 默认导入集
// （run 48238920066 实锤：缺 import → Unresolved reference 'NativeActivity'
// 连锁 9 错），与 MainActivity / GameSdlActivity 同款显式 import。
import android.app.NativeActivity
import android.os.Bundle

/**
 * Sunrise 26.3 引擎宿主 Activity（2026-12-08：与 Rust MC 的 android.app.NativeActivity
 * 声明并列 —— 框架 NativeActivity 从自身 ActivityInfo 的 meta-data
 * android.app.lib_name 读装载库名，一份声明只对应一个 lib，两套引擎（rustmc /
 * sunrise_native）必须各自声明子类）。
 *
 * 装载链：Manifest meta-data android.app.lib_name=sunrise_native → 框架
 * System.loadLibrary("sunrise_native") → crates/sunrise-native 的 android_main
 * （ANativeWindow 建面 + 触屏路由 + 引擎线程自驱渲染，rustmc 同款）。
 *
 * 静态实例引用仅供壳层 sunrise_native_stop 的 JNI finishInstance() 使用：
 * NativeActivity 无跨进程终止 ABI，finish() → onDestroy → 引擎停机卸载
 * cdylib，与系统返回键同路径（singleTask 保证至多一个实例）。
 */
class SunriseNativeActivity : NativeActivity() {
    companion object {
        @Volatile
        private var instance: SunriseNativeActivity? = null

        /** 壳层 sunrise_native_stop 命令经 JNI 调用；未运行时 no-op。 */
        @JvmStatic
        fun finishInstance() {
            instance?.finish()
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        instance = this
    }

    override fun onDestroy() {
        if (instance === this) {
            instance = null
        }
        super.onDestroy()
    }
}
