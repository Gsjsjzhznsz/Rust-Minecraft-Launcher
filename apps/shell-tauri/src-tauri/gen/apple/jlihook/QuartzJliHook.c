// QuartzJliHook.c —— libquartzjlihook.dylib 源码（v0.2.64 Java 版启动闪退根修）
//
// 背景：libjli（openjdk/mobile java_md_macosx.m）的 apple_main 线程启动 JVM 的
// 唯一路径是 dlsym(RTLD_DEFAULT, "main") 重入宿主入口（非 STATIC_BUILD 构建，
// 失败即 JLI_ReportErrorMessageSys("error locating main entrypoint") exit(1)
// —— launch-1796489375.log 实锤闪退根因）。
//
// dyld4 语义（DyldAPIs.cpp dlsym / Loader.cpp hasExportedSymbol，dyld-1132 对读）：
//   dlsym(RTLD_DEFAULT) 按加载序遍历全部 image，对每个 image 只查其【导出 trie】；
//   仅当 image 无 trie 时才回退查符号表（forEachGlobalSymbol）。主可执行文件一旦
//   存在 trie（Swift 元数据符号即可撑起一个 trie），符号表回退被永久短路。
//   ld-prime（Xcode 15+ 新链接器）默认不导出可执行文件普通全局符号 —— 我们的
//   二进制 trie 里只有 Swift 元数据 + __mh_execute_header，无 _main；
//   -exported_symbols_list / -exported_symbol 首轮 CI 实测均不生效（run #65/#67，
//   Ld 命令含 flag 但产物 trie 无 _main）。参照系 Prisma/Amethyst：CMake
//   -fuse-ld=lld，lld 默认导出全部全局符号 → _main 在 trie → dlsym 命中。
//
// 本 dylib 的角色：主二进制导出 trie 缺 _main 的确定性兜底命中点 —— 壳层在
// 首遍 JLI_Launch 之前以 RTLD_GLOBAL dlopen 本 dylib，apple_main 的
// dlsym(RTLD_DEFAULT, "main") 按加载序扫到本 image 即命中下方导出 _main
// trampoline，转发 JLI_Launch 二遍（MacOSXStartup started 标志直接返回，
// ContinueInNewThread → JavaMain 跑主类）。加载序：主可执行文件在前但无
// _main，本 dylib 命中 —— 与 Prisma 主二进制命中语义完全等价。
//
// 构建/签名/拷贝：ios.yml 打包步骤（clang -dynamiclib + ldid -S + 进 .app 根）；
// 桥接装载：QuartzIosBridge.m quartz_launch_with_jli（dlopen RTLD_GLOBAL +
// quartz_jlihook_set 传 JLI_Launch 指针）。

#include <stdint.h>
#include <unistd.h>
#include <stddef.h>

// jni.h 在 iOS SDK 不存在；与 QuartzIosBridge.m 同款最小定义。
typedef unsigned char quartz_hook_jboolean;
typedef int32_t quartz_hook_jint;

// JLI_Launch 函数指针类型（对齐 QuartzIosBridge.m 头注释签名，逐参一致）。
typedef quartz_hook_jint (*quartz_hook_jli_t)(int argc, const char **argv,
                                              int jargc, const char **jargv,
                                              int appclassc, const char **appclassv,
                                              const char *fullversion, const char *dotversion,
                                              const char *pname, const char *lname,
                                              quartz_hook_jboolean javaargs, quartz_hook_jboolean cpwildcard,
                                              quartz_hook_jboolean javaw, quartz_hook_jint ergo);

// 首遍 JLI_Launch 前由桥接层写入（launch 串行路径写、apple_main 线程读 ——
// happens-after：apple_main 在 jli() 内部 spawn，晚于本次写入，无锁安全）。
static volatile quartz_hook_jli_t gQuartzHookJli = NULL;

__attribute__((visibility("default")))
void quartz_jlihook_set(void *fn) {
    gQuartzHookJli = (quartz_hook_jli_t)fn;
}

// apple_main 的 dlsym(RTLD_DEFAULT, "main") 命中点。argc/argv 为 MacOSXStartup
// 原样回传的 java 命令行（argv[0]="java"）；固定参数与首遍 JLI_Launch 完全一致。
// 成功路径本函数不返回（JVM 终结即 apple_main exit(rc) 进程退出）。
__attribute__((visibility("default")))
int main(int argc, char *argv[]) {
    quartz_hook_jli_t fn = gQuartzHookJli;
    if (fn == NULL) {
        return -6; // 桥接层未就绪（理论不可达：set 先于 jli() 首遍调用）
    }
    static const char enter[]="Q6 JLI hook reentry\n";
    write(2,enter,sizeof enter-1);
    int result=fn(argc, (const char **)argv,
              0, NULL, 0, NULL,
              "", "", "java", "java",
              (quartz_hook_jboolean)0, (quartz_hook_jboolean)0,
              (quartz_hook_jboolean)0, (quartz_hook_jint)0);
    static const char leave[]="Q6 JLI hook returned\n";
    write(2,leave,sizeof leave-1);
    return result;
}
