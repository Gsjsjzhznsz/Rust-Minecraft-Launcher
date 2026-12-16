import java.util.Properties
import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("rust")
}

val tauriProperties = Properties().apply {
    val propFile = file("tauri.properties")
    if (propFile.exists()) {
        propFile.inputStream().use { load(it) }
    }
}

android {
    compileSdk = 36
    ndkVersion = "27.0.12077973"
    namespace = "com.quartz.launcher"
    // 沙箱内存有限：禁用 release lint vital（R8 lint 类加载器会 OOM 杀掉 gradle 守护进程）
    lint {
        checkReleaseBuilds = false
        abortOnError = false
    }
    defaultConfig {
        manifestPlaceholders["usesCleartextTraffic"] = "false"
        applicationId = "com.quartz.launcher"
        minSdk = 24
        // 固定 28（Pojav/Termux 同款约束），两个硬性理由：
        // 1) Android 10 起 targetSdk>=29 禁止 exec() 应用主目录文件，
        //    JVM pack 的 bin/java（M0 启动链路）将无法作为子进程拉起；
        // 2) targetSdk<=29 走旧存储模型：READ/WRITE_EXTERNAL_STORAGE 运行时授权
        //    即获得完整文件读写，游戏目录可用 /storage/emulated/0/Quartz/files。
        targetSdk = 28
        versionCode = tauriProperties.getProperty("tauri.android.versionCode", "1").toInt()
        versionName = tauriProperties.getProperty("tauri.android.versionName", "1.0")
    }
    buildTypes {
        getByName("debug") {
            manifestPlaceholders["usesCleartextTraffic"] = "true"
            isDebuggable = true
            isJniDebuggable = true
            isMinifyEnabled = false
            packaging {
                jniLibs.keepDebugSymbols.add("*/arm64-v8a/*.so")
                jniLibs.keepDebugSymbols.add("*/armeabi-v7a/*.so")
                jniLibs.keepDebugSymbols.add("*/x86/*.so")
                jniLibs.keepDebugSymbols.add("*/x86_64/*.so")
            }
        }
        getByName("release") {
            optimization {
               enable = true
            }
            proguardFiles(
                *fileTree(".") {
                  include("**/*.pro")
                  exclude("build/**")
                }.files.toTypedArray()
            )
        }
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_1_8
        targetCompatibility = JavaVersion.VERSION_1_8
    }
    buildFeatures {
        buildConfig = true
    }
    // libc++_shared.so 供养（v0.2.46 252 第三根治）：JRE 8/21/25 包（参照
    // 实现内置谱系）的 libjvm.so 等全部 DT_NEEDED libc++_shared.so（NDK C++
    // 运行时）——参照实现由 APK jniLibs 提供并落位 nativeLibraryDir（classloader
    // 命名空间搜索路径），依赖解析自动命中；本工程 Rust/Tauri 链路不引 C++
    // 运行时，历史构建不带该件。文件放 app/quartz-jni/（app/.gitignore 排除
    // src/main/jniLibs/**/*.so，专用目录不受 ignore 影响、可入库），经
    // sourceSets 并入打包；:game 侧 game_bridge.rs 5.6 节 soname 预载即命中，
    // 旧 JRE 包无需重下。
    sourceSets {
        getByName("main") {
            jniLibs.srcDir("quartz-jni")
        }
    }
    packaging {
        jniLibs.pickFirsts.add("**/libc++_shared.so")
    }
}

kotlin {
    compilerOptions {
        jvmTarget = JvmTarget.JVM_1_8
    }
}

rust {
    rootDirRel = "../../../"
}

dependencies {
    implementation("androidx.webkit:webkit:1.14.0")
    implementation("androidx.appcompat:appcompat:1.7.1")
    implementation("androidx.activity:activity-ktx:1.10.1")
    implementation("com.google.android.material:material:1.12.0")
    implementation("androidx.lifecycle:lifecycle-process:2.10.0")
    testImplementation("junit:junit:4.13.2")
    androidTestImplementation("androidx.test.ext:junit:1.1.4")
    androidTestImplementation("androidx.test.espresso:espresso-core:3.5.0")
}

apply(from = file("tauri.build.gradle.kts"))
