// QuartzDyldLVBypass.m —— TXM / UniversalJIT26Extension 握手 + dyld Library
// Validation bypass 实现（v0.2.84）。
//
// 移植来源（Prisma-Minecraft-iOS-Launcher2 @ main，逐段对照）：
//   ① dyld 补丁主体      ← Natives/dyld_bypass_validation.m
//      （xpn/sec blog 同源：patch shellcode + mmap/fcntl 签名搜索 +
//       redirectFunctionDirect/Mirrored + Dopamine fcntl 兜底 +
//       hooked_mmap / hooked___fcntl）
//   ② JIT26 裸函数族     ← Natives/utils.m
//      （JIT26CreateRegionLegacy brk #0x69；PrepareRegion/SendScript/
//       SetDetachAfterFirstBr/PrepareRegionForPatching brk #0xf00d 通道；
//       SIGTRAP 安全网 JIT26TrapCatch + sigsetjmp；DeviceCanCreateRXMap；
//       DeviceHasTXMReal + MobileGestalt 启发式；JITFlags 缓存 + JIT_FLAGS 覆写）
//   ③ 握手编排           ← Natives/JavaLauncher.m launchJVM
//      （Task302 死调试器残留端口清扫 → Task301 有界看门狗探针区域 →
//       0x690000E0 legacy 检测 → UniversalJIT26Extension.js 下发 →
//       SetDetachAfterFirstBr(NO) → 异常端口整备 → init bypass；
//       SIGBUS：补丁期 SIG_IGN，补丁完成后恢复 SIG_DFL —— 见下文时序注）
//
// 与 Prisma 的三处刻意偏离（均有注）：
//   A. redirectFunctionHWBreakpoint（iOS 26+ 无 TXM 的 FORCE_MIRRORED 角落）
//      未移植：其生效依赖 Prisma main_hook.m 的线程硬件断点装置（debug
//      寄存器装配 + EXC_BREAKPOINT 服务循环），Quartz 桥层无该基础设施。
//      该角落在本仓回落 Direct 变体并告警 —— vm_protect(RX) 在 iOS 26+ 被
//      TXM 拦截时补丁失败 → 返回码 4 明示，不静默装死。
//   B. Task304 JIT 深链申请/等待环未移植：Quartz 已有同职责的
//      quartz_ios_ensure_jit_ready（Rust 壳层 launch 前调用，含 LiveContainer
//      宿主 bundle-id 解析与 stikdebug script=UniversalJIT26.js 指派），
//      本入口只做「JIT 已就绪之后」的握手与补丁。
//   C. SIGBUS 恢复点前移：Prisma 在 JLI_Launch 前统一恢复 SIG_DFL；
//      Quartz 在【补丁完成即恢复】（用户指定语义）。安全性依据：补丁期
//      之后不再有对 RX 页的直接写 —— redirectFunctionMirrored 写镜像页、
//      hooked_mmap 镜像路径同样只写 RW 镜像，SIGBUS 不再可能出现。
//
// 线程契约：prepare 内部区域创建放后台线程 + 信号量有界等待（Task301 口径），
// 其余步骤在调用线程同步执行；调用方（launch_game / renderer_load）均为
// 串行启动路径，os_unfair_lock 护幂等缓存。

#import "QuartzDyldLVBypass.h"
#include <fcntl.h>
#include <pthread.h>
#include <string.h>
#include <unistd.h>

static pthread_mutex_t gQuartzLogLock = PTHREAD_MUTEX_INITIALIZER;
static char gQuartzLogPath[1024] = {0};

void quartz_ios_set_log_file(const char *path) {
    pthread_mutex_lock(&gQuartzLogLock);
    if (path && path[0]) {
        strlcpy(gQuartzLogPath, path, sizeof(gQuartzLogPath));
    } else {
        gQuartzLogPath[0] = '\0';
    }
    pthread_mutex_unlock(&gQuartzLogLock);
}

void quartz_ios_log_line(NSString *msg) {
    if (!msg) return;
    NSLog(@"%@", msg);
    pthread_mutex_lock(&gQuartzLogLock);
    if (gQuartzLogPath[0]) {
        int fd = open(gQuartzLogPath, O_WRONLY | O_CREAT | O_APPEND, 0644);
        if (fd >= 0) {
            const char *utf8 = msg.UTF8String;
            if (utf8) {
                (void)write(fd, utf8, strlen(utf8));
                (void)write(fd, "\n", 1);
            }
            close(fd);
        }
    }
    pthread_mutex_unlock(&gQuartzLogLock);
}

#define QLOG(fmt, ...) quartz_ios_log_line([NSString stringWithFormat:(fmt), ##__VA_ARGS__])

#include <ctype.h>
#include <dlfcn.h>
#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <libkern/OSCacheControl.h>
#include <mach-o/dyld_images.h>
#include <mach-o/loader.h>
#include <mach-o/nlist.h>
#include <mach/mach.h>
#include <mach/vm_page_size.h>
#include <os/lock.h>
#include <setjmp.h>
#include <string.h>
#include <stdlib.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <unistd.h>

// JITFlags（Prisma utils.h 同值域；JIT_FLAGS 环境变量可覆写，位义一致）
#define QJIT_FLAG_IS_IOS_26      (1 << 0)
#define QJIT_FLAG_FORCE_MIRRORED (1 << 1)
#define QJIT_FLAG_HAS_TXM        (1 << 2)

// ②段前置声明（①段补丁主体在实现中消费）
static BOOL qDeviceHasJITFlags(int flags);
static void *qJIT26PrepareRegion(void *addr, size_t len);
static void qJIT26PrepareRegionForPatching(void *addr, size_t size);

#pragma mark - ① dyld 补丁主体（dyld_bypass_validation.m 同源）

// ldr x8, value; br x8; value: .ascii "\x41\x42\x43\x44\x45\x46\x47\x48"
static char qPatch[] = {0x88,0x00,0x00,0x58,0x00,0x01,0x1f,0xd6,0x1f,0x20,0x03,0xd5,0x1f,0x20,0x03,0xd5,0x41,0x41,0x41,0x41,0x41,0x41,0x41,0x41};

// dyld 内 mmap/fcntl 系统调用桩的特征签名（svc 入口前序指令，逐字节同 Prisma）
static char qMmapSig[] = {0xB0, 0x18, 0x80, 0xD2, 0x01, 0x10, 0x00, 0xD4};
static char qFcntlSig[] = {0x90, 0x0B, 0x80, 0xD2, 0x01, 0x10, 0x00, 0xD4};
static char qSyscallSig[] = {0x01, 0x10, 0x00, 0xD4};

static int (*qOrigFcntl)(int fildes, int cmd, void *param) = 0;
static bool (*qRedirectFunction)(char *name, void *patchAddr, void *target) = NULL;

// 系统调用桩直入点（SDK 头不声明，Prisma dyld_bypass_validation.m 同款 extern）
extern void *__mmap(void *addr, size_t len, int prot, int flags, int fd, off_t offset);
extern int __fcntl(int fildes, int cmd, void *param);

// 补丁成败总旗标：fcntl（核心）补丁成功才置 YES —— prepare 返回码 4 的依据
static BOOL qBypassFcntlPatched = NO;

// 由于正在补丁 libsystem_kernel/dyld 的代码页，补丁自身必须避开其函数
static void qBuiltinMemcpy(char *target, char *source, size_t size) {
    for (size_t i = 0; i < size; i++) {
        target[i] = source[i];
    }
}

kern_return_t q_vm_protect(mach_port_name_t task, mach_vm_address_t address, mach_vm_size_t size, boolean_t set_max, vm_prot_t new_prot);
// Originated from _kernelrpc_mach_vm_protect_trap（svc 直调，避开被补丁的函数）
__asm__(".globl _q_vm_protect \n"
        "_q_vm_protect: \n"
        "mov x16, #-0xe \n"
        "svc #0x80 \n"
        "ret \n");

// redirectFunction for iOS 18 and below（vm_protect RWX 直改）
static bool qRedirectFunctionDirect(char *name, void *patchAddr, void *target) {
    kern_return_t kret = q_vm_protect(mach_task_self(), (vm_address_t)patchAddr, sizeof(qPatch), false, PROT_READ | PROT_WRITE | VM_PROT_COPY);
    if (kret != KERN_SUCCESS) {
        QLOG(@"[DyldLVBypass] vm_protect(RW) fails at line %d", __LINE__);
        return false;
    }

    qBuiltinMemcpy((char *)patchAddr, qPatch, sizeof(qPatch));
    *(void **)((char *)patchAddr + 16) = target;
    sys_icache_invalidate((void *)patchAddr, sizeof(qPatch));

    kret = q_vm_protect(mach_task_self(), (vm_address_t)patchAddr, sizeof(qPatch), false, PROT_READ | PROT_EXEC);
    if (kret != KERN_SUCCESS) {
        QLOG(@"[DyldLVBypass] vm_protect(RX) fails at line %d", __LINE__);
        return false;
    }

    QLOG(@"[DyldLVBypass] hook %s succeed!", name);
    return true;
}

// redirectFunction for iOS 26+ (TXM)：vm_remap 镜像页直写，不触碰原 RX 页。
// 补丁前的 JIT26PrepareRegionForPatching（brk #0xf00d）必须由 UniversalJIT26
// 调试器脚本应答 —— 这就是握手必须先于补丁、调试器必须保持挂载的原因。
static bool qRedirectFunctionMirrored(char *name, void *patchAddr, void *target) {
    if (qDeviceHasJITFlags(QJIT_FLAG_FORCE_MIRRORED | QJIT_FLAG_HAS_TXM)) {
        qJIT26PrepareRegionForPatching(patchAddr, sizeof(qPatch));
    }
    // mirror `addr` (rx, JIT applied) to `mirrored` (rw)
    vm_address_t mirrored = 0;
    vm_prot_t cur_prot, max_prot;
    kern_return_t ret = vm_remap(mach_task_self(), &mirrored, sizeof(qPatch), 0, VM_FLAGS_ANYWHERE, mach_task_self(), (vm_address_t)patchAddr, false, &cur_prot, &max_prot, VM_INHERIT_SHARE);
    if (ret != KERN_SUCCESS) {
        QLOG(@"[DyldLVBypass] vm_remap() fails at line %d", __LINE__);
        return false;
    }

    mirrored += (vm_address_t)patchAddr & PAGE_MASK;
    vm_protect(mach_task_self(), mirrored, sizeof(qPatch), NO,
               VM_PROT_READ | VM_PROT_WRITE);
    qBuiltinMemcpy((char *)mirrored, qPatch, sizeof(qPatch));
    *(void **)((char *)mirrored + 16) = target;
    sys_icache_invalidate((void *)patchAddr, sizeof(qPatch));

    QLOG(@"[DyldLVBypass] hook %s succeed!", name);

    vm_deallocate(mach_task_self(), mirrored, sizeof(qPatch));
    return true;
}

static bool qSearchAndPatch(char *name, char *base, char *signature, int length, void *target) {
    char *patchAddr = NULL;
    for (int i = 0; i < 0x80000; i += 4) {
        if (base[i] == signature[0] && memcmp(base + i, signature, length) == 0) {
            patchAddr = base + i;
            break;
        }
    }

    if (patchAddr == NULL) {
        QLOG(@"[DyldLVBypass] hook %s fails line %d", name, __LINE__);
        return false;
    }

    QLOG(@"[DyldLVBypass] found %s at %p", name, patchAddr);
    return qRedirectFunction(name, patchAddr, target);
}

static void *qGetDyldBase(void) {
    struct task_dyld_info dyld_info;
    mach_vm_address_t image_infos;
    struct dyld_all_image_infos *infos;

    mach_msg_type_number_t count = TASK_DYLD_INFO_COUNT;
    kern_return_t ret = task_info(mach_task_self(), TASK_DYLD_INFO,
                                  (task_info_t)&dyld_info, &count);
    if (ret != KERN_SUCCESS) {
        return NULL;
    }

    image_infos = dyld_info.all_image_info_addr;
    infos = (struct dyld_all_image_infos *)image_infos;
    return (void *)infos->dyldImageLoadAddress;
}

static void *qHookedMmap(void *addr, size_t len, int prot, int flags, int fd, off_t offset) {
    // this is to avoid a legacy codepath checking if process is allowed to
    // map RWX which never worked properly
    if (flags & MAP_JIT) {
        errno = EINVAL;
        return MAP_FAILED;
    }

    void *map = __mmap(addr, len, prot, flags, fd, offset);
    if (fd == -1 || (prot & PROT_EXEC) == 0) {
        return map;
    }

    // Handle some cases where it will still map but without executable permission
    if (mprotect(map, len, prot) == -1) {
        munmap(map, len);
        map = MAP_FAILED;
    }
    if (map == MAP_FAILED) {
        map = __mmap(addr, len, prot, flags | MAP_PRIVATE | MAP_ANON, 0, 0);
        if (qDeviceHasJITFlags(QJIT_FLAG_FORCE_MIRRORED | QJIT_FLAG_HAS_TXM)) {
            qJIT26PrepareRegion(map, len);
        }

        void *memoryLoadedFile = __mmap(NULL, len, PROT_READ, MAP_PRIVATE, fd, offset);
        if (qRedirectFunction == qRedirectFunctionDirect) {
            mprotect(map, len, PROT_READ | PROT_WRITE);
            memcpy(map, memoryLoadedFile, len);
            mprotect(map, len, prot);
        } else {
            // mirror `addr` (rx, JIT applied) to `mirrored` (rw)
            vm_address_t mirrored = 0;
            vm_prot_t cur_prot, max_prot;
            kern_return_t ret = vm_remap(mach_task_self(), &mirrored, len, 0, VM_FLAGS_ANYWHERE, mach_task_self(), (vm_address_t)map, false, &cur_prot, &max_prot, VM_INHERIT_SHARE);
            if (ret == KERN_SUCCESS) {
                vm_protect(mach_task_self(), mirrored, len, NO,
                           VM_PROT_READ | VM_PROT_WRITE);
                memcpy((void *)mirrored, memoryLoadedFile, len);
                sys_icache_invalidate(map, len);
                vm_deallocate(mach_task_self(), mirrored, len);
            } else {
                QLOG(@"[DyldLVBypass] qHookedMmap vm_remap failed (ret=%d len=%zu)", ret, len);
                munmap(memoryLoadedFile, len);
                munmap(map, len);
                errno = ENOMEM;
                return MAP_FAILED;
            }
        }
        munmap(memoryLoadedFile, len);
    }
    return map;
}

static int qHookedFcntl(int fildes, int cmd, void *param) {
    if (cmd == F_ADDFILESIGS_RETURN) {
#if !(TARGET_OS_MACCATALYST || TARGET_OS_SIMULATOR)
        // attempt to attach code signature on iOS only as the binaries may
        // have been signed on macOS; ignoreFcntl = TXM 设备且 JIT enforcement
        // 未强制镜像时的特例（Prisma vphone / TXM 直映通道）
        BOOL ignoreFcntl = qDeviceHasJITFlags(QJIT_FLAG_IS_IOS_26 | QJIT_FLAG_HAS_TXM) &&
                           !qDeviceHasJITFlags(QJIT_FLAG_FORCE_MIRRORED);
        if (!ignoreFcntl) {
            qOrigFcntl(fildes, cmd, param);
        }
#endif
        fsignatures_t *fsig = (fsignatures_t *)param;
        // called to check that cert covers file.. so we'll make it cover everything ;)
        fsig->fs_file_start = 0xFFFFFFFF;
        return 0;
    }

    // Signature sanity check by dyld —— 直接放行（下载 dylib 无签名即靠本桩）
    else if (cmd == F_CHECK_LV) {
        return 0;
    }

    // If for another command or file, we pass through
    return qOrigFcntl(fildes, cmd, param);
}

static void qInitBypassDyldLibValidation(void) {
    static BOOL bypassed;
    if (bypassed) {
        QLOG(@"[DyldLVBypass] init: already armed (fcntl patched=%d)", qBypassFcntlPatched);
        return;
    }
    bypassed = YES;

    QLOG(@"[DyldLVBypass] init");

    // 变体选择（Prisma Task507 根修同款位掩码语义 —— 原精确匹配会把
    // IS_IOS_26 + HAS_TXM 无 FORCE_MIRRORED 的设备漏进 Direct，
    // vm_protect(RX) 被 iOS 26 拦截留下半涂补丁 → SIGBUS 挂死）：
    //   HAS_TXM && (IS_IOS_26 || FORCE_MIRRORED) → Mirrored
    //   FORCE_MIRRORED（无 TXM）                 → Direct + 告警（偏离 A）
    //   其余                                     → Direct
    if (qDeviceHasJITFlags(QJIT_FLAG_HAS_TXM) &&
        (qDeviceHasJITFlags(QJIT_FLAG_IS_IOS_26) || qDeviceHasJITFlags(QJIT_FLAG_FORCE_MIRRORED))) {
        QLOG(@"[DyldLVBypass] Using redirectFunctionMirrored");
        qRedirectFunction = qRedirectFunctionMirrored;
    } else if (qDeviceHasJITFlags(QJIT_FLAG_FORCE_MIRRORED)) {
        // Prisma 此处走 redirectFunctionHWBreakpoint（main_hook 硬件断点装置）；
        // Quartz 无该基础设施（偏离 A），回落 Direct 并明示局限。
        QLOG(@"[DyldLVBypass] FORCE_MIRRORED without TXM: HWBreakpoint variant unavailable in Quartz -- falling back to Direct (vm_protect may fail on iOS 26+, status 4 will surface)");
        qRedirectFunction = qRedirectFunctionDirect;
    } else {
        QLOG(@"[DyldLVBypass] Using redirectFunctionDirect");
        qRedirectFunction = qRedirectFunctionDirect;
    }

    // 补丁窗口：修改执行中代码页可能触发 SIGBUS，先临时忽略
    //（用户指定语义：补丁完成后立即恢复 SIG_DFL，见函数尾）
    signal(SIGBUS, SIG_IGN);

    qOrigFcntl = __fcntl;
    char *dyldBase = qGetDyldBase();
    qSearchAndPatch("dyld_mmap", dyldBase, qMmapSig, sizeof(qMmapSig), qHookedMmap);
    qBypassFcntlPatched = qSearchAndPatch("dyld_fcntl", dyldBase, qFcntlSig, sizeof(qFcntlSig), qHookedFcntl);

    // https://github.com/LiveContainer/LiveContainer/commit/c978e62
    // dopamine already hooked it, try to find its hook instead
    if (!qBypassFcntlPatched) {
        char *fcntlAddr = 0;
        // search all syscalls and see if the instruction before it is a branch
        for (int i = 0; i < 0x80000; i += 4) {
            if (dyldBase[i] == qSyscallSig[0] && memcmp(dyldBase + i, qSyscallSig, 4) == 0) {
                char *syscallAddr = dyldBase + i;
                uint32_t *prev = (uint32_t *)(syscallAddr - 4);
                if (*prev >> 26 == 0x5) {
                    fcntlAddr = (char *)prev;
                    break;
                }
            }
        }

        if (fcntlAddr) {
            uint32_t *inst = (uint32_t *)fcntlAddr;
            int32_t offset = ((int32_t)((*inst) << 6)) >> 4;
            QLOG(@"[DyldLVBypass] Dopamine hook offset = %x", offset);
            qOrigFcntl = (void *)((char *)fcntlAddr + offset);
            qBypassFcntlPatched = qRedirectFunction("dyld_fcntl (Dopamine)", fcntlAddr, qHookedFcntl);
        } else {
            QLOG(@"[DyldLVBypass] Dopamine hook not found");
        }
    }

    // ★ 用户指定语义：补丁完成即恢复 SIGBUS 默认处理。
    //   此后不再有对 RX 页的直接写（Mirrored 路径只写镜像页、hooked_mmap
    //   同样只写 RW 镜像），SIGBUS 窗口已闭合；保留 SIG_IGN 反而会吞掉
    //   JVM/渲染器阶段的真 SIGBUS（Prisma 在 JLI_Launch 前恢复，本仓前置）。
    signal(SIGBUS, SIG_DFL);
    QLOG(@"[DyldLVBypass] init done: mmap patched (see above), fcntl patched=%d, SIGBUS restored to SIG_DFL", qBypassFcntlPatched);
}

#pragma mark - ② JIT26 裸函数族 + SIGTRAP 安全网（utils.m 同源）

// brk #0x69：向 JIT26 调试器脚本申请 JIT 区域（legacy 通道，兼容老脚本）
__attribute__((noinline, optnone, naked))
static void *qJIT26CreateRegionLegacy(size_t len) {
    __asm__("brk #0x69 \n"
            "ret \n");
}

// Task91：SIGTRAP 安全网 —— brk 无应答（JIT26 调试器未就绪/脚本未挂载）时
// 裸函数直接 SIGTRAP 致死，这里在调用窗口内捕获并返回 NULL，把必死崩溃转成
// 调用方的优雅报错；调试器正常应答时走调试器例外端口/ptrace，本处理器不触发。
static sigjmp_buf gQJit26TrapEnv;
static volatile sig_atomic_t gQJit26TrapArmed = 0;

static void qJIT26TrapCatch(int sig) {
    if (!gQJit26TrapArmed) {
        // 不属于本安全网的 SIGTRAP：恢复默认语义原样致死，不吞异常
        signal(sig, SIG_DFL);
        raise(sig);
        return;
    }
    gQJit26TrapArmed = 0;
    siglongjmp(gQJit26TrapEnv, 1);
}

static void *qJIT26CreateRegionLegacySafe(size_t len) {
    struct sigaction sa, oldsa;
    memset(&sa, 0, sizeof(sa));
    sa.sa_handler = qJIT26TrapCatch;
    sigemptyset(&sa.sa_mask);
    sa.sa_flags = SA_NODEFER;
    sigaction(SIGTRAP, &sa, &oldsa);

    void *result = NULL;
    if (sigsetjmp(gQJit26TrapEnv, 1) == 0) {
        gQJit26TrapArmed = 1;
        result = qJIT26CreateRegionLegacy(len);
        gQJit26TrapArmed = 0;
    } else {
        result = NULL;
    }
    sigaction(SIGTRAP, &oldsa, NULL);
    return result;
}

// ---- brk #0xf00d 扩展通道（x16 子命令号，UniversalJIT26Extension.js 应答）----
__attribute__((noinline, optnone, naked))
static void *qJIT26PrepareRegion(void *addr, size_t len) {
    __asm__("mov x16, #1 \n"
            "brk #0xf00d \n"
            "ret \n");
}
__attribute__((noinline, optnone, naked))
static void qBreakSendJITScript(char *script, size_t len) {
    __asm__("mov x16, #2 \n"
            "brk #0xf00d \n"
            "ret \n");
}
__attribute__((noinline, optnone, naked))
static void qJIT26SetDetachAfterFirstBr(BOOL value) {
    __asm__("mov x16, #3 \n"
            "brk #0xf00d \n"
            "ret \n");
}
__attribute__((noinline, optnone, naked))
static void qJIT26PrepareRegionForPatching(void *addr, size_t size) {
    __asm__("mov x16, #4 \n"
            "brk #0xf00d \n"
            "ret \n");
}

static void qJIT26SendJITScript(NSString *script) {
    NSCAssert(script, @"Script must not be nil");
    qBreakSendJITScript((char *)script.UTF8String, script.length);
}

#pragma mark - TXM 探测 + JITFlags（utils.m 同源）

static BOOL qDeviceCanCreateRXMap(void) {
    uint32_t *map = mmap(NULL, getpagesize(), PROT_READ | PROT_WRITE, MAP_ANONYMOUS | MAP_SHARED, -1, 0);
    if (map == MAP_FAILED) {
        QLOG(@"[DyldLVBypass] DeviceCanCreateRXMap: mmap failed: %s", strerror(errno));
        return NO;
    }
    *map = 0xFFFFFFFF;
    int ret = mprotect(map, getpagesize(), PROT_READ | PROT_EXEC) | mprotect(map, getpagesize(), PROT_READ | PROT_EXEC);
    munmap(map, getpagesize());
    return ret == 0;
}

// /private/preboot 在 iOS 26.6+ / 27 已不可读时的保守硬件/OS 启发式
//（Task274-f r2 同款；MGGetSInt64Answer 缺席则按 iOS 版本裁决）
static BOOL qTxmHeuristicFallback(void) {
    NSUInteger (*MGGetSInt64Answer)(NSString *) = dlsym(RTLD_DEFAULT, "MGGetSInt64Answer");
    if (MGGetSInt64Answer == NULL) {
        if (@available(iOS 19.0, *)) return YES;
        return NO;
    }
    NSUInteger chipID = MGGetSInt64Answer(@"ChipID");
    switch (chipID) {
        case 0x8020: // A12
        case 0x8027: // A12X/Z
            return NO;
        case 0x8030: // A13
        case 0x8101: // A14
        case 0x8103: // M1
            if (@available(iOS 27.0, *)) return YES;
            return NO;
        default:
            if (@available(iOS 19.0, *)) return YES;
            return NO;
    }
}

static BOOL qDeviceHasTXMReal(void) {
    DIR *d = opendir("/private/preboot");
    if (!d) {
        // /private/preboot is no longer readable on iOS 26.6 and iOS 27.
        return qTxmHeuristicFallback();
    }
    struct dirent *dir;
    char txmPath[PATH_MAX] = {0};
    BOOL found = NO;
    while ((dir = readdir(d)) != NULL) {
        if (strlen(dir->d_name) == 96) {
            snprintf(txmPath, sizeof(txmPath),
                     "/private/preboot/%s/usr/standalone/firmware/FUD/Ap,TrustedExecutionMonitor.img4",
                     dir->d_name);
            found = YES;
            break;
        }
    }
    closedir(d);
    if (!found) return qTxmHeuristicFallback();
    return access(txmPath, F_OK) == 0;
}

static int qDeviceGetJITFlags(BOOL refresh) {
    static os_unfair_lock cacheLock = OS_UNFAIR_LOCK_INIT;
    static int cachedFlags = 0;
    static BOOL cacheInitialized = NO;

    os_unfair_lock_lock(&cacheLock);
    if (refresh || !cacheInitialized) {
        int flags = 0;
        const char *s = getenv("JIT_FLAGS");
        if (s) {
            if (s[0] == '0' && tolower((unsigned char)s[1]) == 'b') {
                flags = (int)strtoul(s + 2, NULL, 2);
            } else {
                flags = (int)strtoul(s, NULL, 0);
            }
            QLOG(@"[JIT] Using overridden JIT flags: 0x%X", flags);
        } else {
            if (@available(iOS 26.0, *)) {
                flags |= QJIT_FLAG_IS_IOS_26;
                if (!qDeviceCanCreateRXMap()) {
                    flags |= QJIT_FLAG_FORCE_MIRRORED;
                }
            }
            if (qDeviceHasTXMReal()) {
                flags |= QJIT_FLAG_HAS_TXM;
            }
        }

        cachedFlags = flags;
        cacheInitialized = YES;
        QLOG(@"[DyldLVBypass] JIT flags=0x%X (ios26=%d mirrored=%d txm=%d)",
              cachedFlags,
              (cachedFlags & QJIT_FLAG_IS_IOS_26) != 0,
              (cachedFlags & QJIT_FLAG_FORCE_MIRRORED) != 0,
              (cachedFlags & QJIT_FLAG_HAS_TXM) != 0);
    }
    int result = cachedFlags;
    os_unfair_lock_unlock(&cacheLock);
    return result;
}

static BOOL qDeviceHasJITFlags(int flags) {
    return (qDeviceGetJITFlags(NO) & flags) == flags;
}

int quartz_ios_needs_mirrored_codecache(void) {
    return qDeviceHasJITFlags(QJIT_FLAG_FORCE_MIRRORED) ? 1 : 0;
}

// OpenJDK iOS 26 JIT26 patch looks up dlsym(RTLD_DEFAULT, "DeviceHasTXM") first,
// then falls back to getenv("XNU_HAS_TXM"). Export the exact symbol and set the env var.
__attribute__((visibility("default"), used))
BOOL DeviceHasTXM(void) {
    return qDeviceHasJITFlags(QJIT_FLAG_HAS_TXM);
}

#pragma mark - ③ 握手编排（JavaLauncher.m Task301/302/342 同源）

// Task302：死调试器残留异常端口清除 —— StikDebug 会话中途被杀后，其登记的
// task/thread 级断点/软件异常端口变成死名，brk #0x69 投递进死端口 mach_msg
// 永久等待（SIGTRAP 安全网收不到）。扫描命中死名即置空回收；活端口绝不触碰。
static void qClearStaleDebuggerPorts(void) {
    mach_port_t task = mach_task_self();
    exception_mask_t want = EXC_MASK_BREAKPOINT | EXC_MASK_SOFTWARE;
    exception_mask_t masks[EXC_TYPES_COUNT];
    mach_port_t ports[EXC_TYPES_COUNT];
    exception_behavior_t behaviors[EXC_TYPES_COUNT];
    thread_state_flavor_t flavors[EXC_TYPES_COUNT];
    mach_msg_type_number_t count = EXC_TYPES_COUNT;
    if (task_get_exception_ports(task, want, masks, &count, ports, behaviors, flavors) == KERN_SUCCESS) {
        for (mach_msg_type_number_t i = 0; i < count; i++) {
            if (ports[i] == MACH_PORT_NULL) continue;
            mach_port_type_t ptype = 0;
            kern_return_t kr = mach_port_type(task, ports[i], &ptype);
            if (kr == KERN_SUCCESS && (ptype & MACH_PORT_TYPE_DEAD_NAME)) {
                task_set_exception_ports(task, masks[i], MACH_PORT_NULL,
                                         behaviors[i], flavors[i]);
                QLOG(@"[QuartzDyldLV] stale TASK exception port cleared (mask=0x%x) -- brk falls back to SIGTRAP net",
                      masks[i]);
            } else if (kr == KERN_SUCCESS) {
                QLOG(@"[QuartzDyldLV] live debugger TASK port present (ptype=0x%x) -- untouched", ptype);
            }
        }
    }
    // 线程级清扫（debugserver 部分路径挂 thread 端口）
    thread_act_array_t threads = NULL;
    mach_msg_type_number_t tcount = 0;
    if (task_threads(task, &threads, &tcount) == KERN_SUCCESS) {
        for (mach_msg_type_number_t t = 0; t < tcount; t++) {
            mach_msg_type_number_t tn = EXC_TYPES_COUNT;
            exception_mask_t tm[EXC_TYPES_COUNT];
            mach_port_t tp[EXC_TYPES_COUNT];
            exception_behavior_t tb[EXC_TYPES_COUNT];
            thread_state_flavor_t tf[EXC_TYPES_COUNT];
            if (thread_get_exception_ports(threads[t], want, tm, &tn, tp, tb, tf) == KERN_SUCCESS) {
                for (mach_msg_type_number_t j = 0; j < tn; j++) {
                    if (tp[j] == MACH_PORT_NULL) continue;
                    mach_port_type_t tptype = 0;
                    kern_return_t tkr = mach_port_type(task, tp[j], &tptype);
                    if (tkr == KERN_SUCCESS && (tptype & MACH_PORT_TYPE_DEAD_NAME)) {
                        thread_set_exception_ports(threads[t], tm[j], MACH_PORT_NULL,
                                                   tb[j], tf[j]);
                        QLOG(@"[QuartzDyldLV] stale THREAD exception port cleared (thread=%u mask=0x%x)",
                              threads[t], tm[j]);
                    }
                }
            }
        }
        if (threads) {
            vm_deallocate(task, (vm_address_t)threads, tcount * sizeof(thread_act_t));
        }
    }
}

// Task301：brk 握手有界看门狗 —— 区域创建放后台线程，20s 有界等待；超时
// 再给 90s 收尾窗口（Quartz 无 Prisma 内置 JIT 轨，偏离 B：超时即判定
// 调试器未服务）。返回 NULL = 握手失败（调用方优雅中止）。
static void *qCreateRegionWithWatchdog(void) {
    qClearStaleDebuggerPorts();
    dispatch_semaphore_t done = dispatch_semaphore_create(0);
    __block void *region = NULL;
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
        region = qJIT26CreateRegionLegacySafe(getpagesize());
        dispatch_semaphore_signal(done);
    });
    if (dispatch_semaphore_wait(done, dispatch_time(DISPATCH_TIME_NOW, (int64_t)4 * NSEC_PER_SEC)) == 0) {
        return region;
    }
    QLOG(@"[QuartzDyldLV] brk handshake stalled >4s (no UniversalJIT26 script / dead debugger?) -- 4s grace before fast fail");
    if (dispatch_semaphore_wait(done, dispatch_time(DISPATCH_TIME_NOW, (int64_t)4 * NSEC_PER_SEC)) == 0) {
        QLOG(@"[QuartzDyldLV] stalled brk thread got serviced in grace window -- resuming");
        return region;
    }
    QLOG(@"[QuartzDyldLV] brk handshake did not complete in 8s total -- declaring debugger-not-servicing");
    return NULL;
}

int quartz_dyldlv_prepare(void) {
    static os_unfair_lock lock = OS_UNFAIR_LOCK_INIT;
    static BOOL success = NO;
    os_unfair_lock_lock(&lock);
    if (success) {
        os_unfair_lock_unlock(&lock);
        return 0;
    }

    int status = 0;
    @autoreleasepool {
        qDeviceGetJITFlags(YES);
        // requiresTXMWorkaround（Prisma 口径 = FORCE_MIRRORED 与 HAS_TXM 同时
        // 成立）：RX 映射被 TXM 拦截 → dyld 补丁与 JIT 区域都要走调试器通道
        BOOL txmWorkaround = qDeviceHasJITFlags(QJIT_FLAG_FORCE_MIRRORED | QJIT_FLAG_HAS_TXM);
        BOOL hasTxm = qDeviceHasJITFlags(QJIT_FLAG_HAS_TXM);
        setenv("XNU_HAS_TXM", hasTxm ? "1" : "0", 1);
        QLOG(@"[QuartzDyldLV] prepare: txmWorkaround=%d hasTxm=%d (XNU_HAS_TXM=%s)", txmWorkaround, hasTxm, hasTxm ? "1" : "0");

        // UniversalJIT26.js 导出 Documents（StikDebug「Assign Script」手动指派
        // 的取证源；Prisma 每次启动导出同款，幂等覆盖）
        NSString *baseScript = [NSBundle.mainBundle pathForResource:@"UniversalJIT26" ofType:@"js"];
        NSString *extScript = [NSBundle.mainBundle pathForResource:@"UniversalJIT26Extension" ofType:@"js"];
        NSString *docsExport = [NSSearchPathForDirectoriesInDomains(NSDocumentDirectory, NSUserDomainMask, YES)
            firstObject];
        if (baseScript && docsExport) {
            NSString *dest = [docsExport stringByAppendingPathComponent:@"UniversalJIT26.js"];
            NSData *srcData = [NSData dataWithContentsOfFile:baseScript];
            NSData *dstData = [NSData dataWithContentsOfFile:dest];
            if (srcData.length > 0 && ![srcData isEqualToData:dstData]) {
                if ([srcData writeToFile:dest atomically:YES]) {
                    QLOG(@"[QuartzDyldLV] UniversalJIT26.js synced to Documents (for StikDebug manual assignment)");
                }
            }
        }

        if (txmWorkaround) {
            // 调试器必须保持挂载：redirectFunctionMirrored 内的
            // JIT26PrepareRegionForPatching 执行 brk #0xf00d，必须由
            // UniversalJIT26Extension（随 UniversalJIT26 基础脚本加载）应答；
            // 若首探后即 detach，后续 brk #0xf00d 直接致死。
            void *result = qCreateRegionWithWatchdog();
            if (!result) {
                QLOG(@"[QuartzDyldLV] JIT26 debugger not servicing brk -- aborting handshake gracefully (status 2)");
                os_unfair_lock_unlock(&lock);
                return 2;
            }
            // Task342：探针区域取证锚（与 libjvm 'Got JIT mapping' 行对拍）
            QLOG(@"[QuartzDyldLV] probe region: %p (1 page) -- brk0x69 channel alive", result);
            if ((uint32_t)(uintptr_t)result != 0x690000E0) {
                // legacy 脚本（只允许一次 breakpoint）：自动切 Universal
                munmap(result, getpagesize());
                NSString *lcAppInfoPath = [NSBundle.mainBundle.bundlePath
                    stringByAppendingPathComponent:@"LCAppInfo.plist"];
                NSMutableDictionary *lcAppInfo = [NSMutableDictionary dictionaryWithContentsOfFile:lcAppInfoPath];
                if (lcAppInfo && baseScript) {
                    // LiveContainer 内：自动分配 Universal 脚本并要求重启
                    lcAppInfo[@"jitLaunchScriptJs"] =
                        [[NSData dataWithContentsOfFile:baseScript] base64EncodedStringWithOptions:0];
                    if ([lcAppInfo writeToFile:lcAppInfoPath atomically:YES]) {
                        QLOG(@"[QuartzDyldLV] legacy JIT script detected -- jitLaunchScriptJs written to LCAppInfo.plist; restart LiveContainer required");
                    } else {
                        QLOG(@"[QuartzDyldLV] legacy JIT script detected -- LCAppInfo write FAILED");
                    }
                    status = 1;
                } else if (baseScript) {
                    // 非 LC：UniversalJIT26.js 已导出 Documents，提示手动指派
                    QLOG(@"[QuartzDyldLV] legacy JIT script detected -- assign UniversalJIT26.js (exported to Documents) in StikDebug, then relaunch");
                    status = 1;
                } else {
                    QLOG(@"[QuartzDyldLV] legacy JIT script detected but UniversalJIT26.js missing from bundle (status 3)");
                    status = 3;
                }
            } else {
                // Universal 脚本在场：探针页保留（Task342 取证锚，1 页无碍），
                // 下发 Extension 脚本并锁定调试器挂载
                if (!extScript) {
                    QLOG(@"[QuartzDyldLV] UniversalJIT26Extension.js missing from bundle -- brk #0xf00d channel unusable (status 3)");
                    status = 3;
                } else {
                    NSString *text = [NSString stringWithContentsOfFile:extScript
                                                               encoding:NSUTF8StringEncoding
                                                                  error:nil];
                    if (text.length == 0) {
                        QLOG(@"[QuartzDyldLV] UniversalJIT26Extension.js unreadable (status 3)");
                        status = 3;
                    } else {
                        qJIT26SendJITScript(text);
                        // always-attached（TXM 强制）：调试器要同时应答
                        // brk #0x69（HotSpot）与 brk #0xf00d（dyld 补丁）
                        qJIT26SetDetachAfterFirstBr(NO);
                        // make sure we don't get stuck in EXC_BAD_ACCESS
                        task_set_exception_ports(mach_task_self(), EXC_MASK_BAD_ACCESS, 0,
                            EXCEPTION_DEFAULT, MACHINE_THREAD_STATE);
                        // Only allow StikDebug to catch our breakpoints to prevent any stutters
                        task_set_exception_ports(mach_task_self(), EXC_MASK_ALL & ~EXC_MASK_BREAKPOINT, 0,
                            EXCEPTION_DEFAULT, THREAD_STATE_NONE);

                        // Always activate Library Validation bypass for external
                        // runtime and dylibs（JNA/下载 JRE/渲染器同受益；
                        // TXM 硬件断点通道 brk #0x69 与 dlopen 钩子不冲突）
                        qInitBypassDyldLibValidation();
                        if (!qBypassFcntlPatched) {
                            QLOG(@"[QuartzDyldLV] handshake OK but dyld fcntl patch failed (status 4)");
                            status = 4;
                        }
                    }
                }
            }
        } else {
            // 非 TXM 设备（TrollStore pmap 信任链 / 越狱 / iOS<26 调试 JIT）：
            // 无 brk 握手，直接 arm bypass（Direct 变体）
            qInitBypassDyldLibValidation();
            if (!qBypassFcntlPatched) {
                QLOG(@"[QuartzDyldLV] dyld fcntl patch failed on non-TXM device (status 4)");
                status = 4;
            }
        }

        QLOG(@"[QuartzDyldLV] prepare done: status=%d", status);
    }

    if (status == 0) success = YES; // 失败态不缓存：外部条件修复后可重试
    os_unfair_lock_unlock(&lock);
    return status;
}

BOOL quartz_dyld_prepare_rx_region_if_txm(void *addr, size_t len) {
    if (!addr || len == 0) return NO;
    if (!qDeviceHasJITFlags(QJIT_FLAG_FORCE_MIRRORED | QJIT_FLAG_HAS_TXM)) {
        return NO;
    }
    qJIT26PrepareRegion(addr, len);
    sys_icache_invalidate(addr, len);
    return YES;
}
