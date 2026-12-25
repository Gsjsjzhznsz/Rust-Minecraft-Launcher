#define _DARWIN_C_SOURCE 1
// Amethyst-iOS dyld library-validation bypass, adapted for Quartz.
// Source: Natives/dyld_bypass_validation.m at Amethyst f98c413.
// The upstream license is GPL-3.0; see ios/Amethyst-COPYING.
//
// The JIT/debug session allows patching dyld's internal dyld_mmap/dyld_fcntl
// entry points.  dyld_fcntl is made to report that a dylib's code signature
// covers the whole file (and that F_CHECK_LV succeeded); dyld_mmap is replaced
// so an executable mapping which iOS refuses is copied into JIT-created or
// mirrored executable memory.  This is why an external, differently-signed
// JRE can be loaded from Documents.  It is not an App Store compatible path.

#include "QuartzDyldBypass.h"
#include "QuartzLog.h"

#include <TargetConditionals.h>
#include <CoreFoundation/CoreFoundation.h>
#include <dlfcn.h>
#include <errno.h>
#include <stdint.h>
#include <stdbool.h>
#include <fcntl.h>
#include <sys/fcntl.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#include <dirent.h>
#include <limits.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <sys/sysctl.h>
#include <mach/mach.h>
#include <mach-o/dyld.h>
#include <mach-o/loader.h>
#include <mach-o/dyld_images.h>
#include <mach/task_info.h>
#include <libkern/OSCacheControl.h>

#ifndef F_ADDFILESIGS_RETURN
#error "F_ADDFILESIGS_RETURN is required for the dyld bypass"
#endif
#ifndef F_CHECK_LV
#error "F_CHECK_LV is required for the dyld bypass"
#endif
#ifndef VM_PROT_COPY
#define VM_PROT_COPY 0x10
#endif

#define QB_LOG(...) do { \
    char qb_message[768]; \
    snprintf(qb_message, sizeof qb_message, __VA_ARGS__); \
    quartzRenderLog(qb_message); \
} while (0)

typedef enum {
    QJIT_FLAG_IS_IOS_26 = 1 << 0,
    QJIT_FLAG_FORCE_MIRRORED = 1 << 1,
    QJIT_FLAG_HAS_TXM = 1 << 2,
} QJITFlags;

static int qb_os_major(void) {
    char version[64] = {0};
    size_t size = sizeof version;
    if (sysctlbyname("kern.osproductversion", version, &size, NULL, 0) != 0) return 0;
    return atoi(version);
}

static int qb_txm_real(void) {
    DIR *dir = opendir("/private/preboot");
    if (dir) {
        struct dirent *entry;
        char path[PATH_MAX];
        while ((entry = readdir(dir)) != NULL) {
            if (strlen(entry->d_name) != 96) continue;
            snprintf(path, sizeof path,
                     "/private/preboot/%s/usr/standalone/firmware/FUD/Ap,TrustedExecutionMonitor.img4",
                     entry->d_name);
            closedir(dir);
            return access(path, F_OK) == 0;
        }
        closedir(dir);
    }
    typedef uint64_t (*MGGetUInt64AnswerFn)(CFStringRef);
    MGGetUInt64AnswerFn answer = (MGGetUInt64AnswerFn)dlsym(RTLD_DEFAULT, "MGGetSInt64Answer");
    if (!answer) return 0;
    CFStringRef key = CFStringCreateWithCString(kCFAllocatorDefault, "ChipID", kCFStringEncodingUTF8);
    if (!key) return 0;
    uint64_t chip = answer(key);
    CFRelease(key);
    int major = qb_os_major();
    switch (chip) {
        case 0x8020: case 0x8027: return 0;
        case 0x8030: case 0x8101: case 0x8103: return major >= 27;
        default: return major >= 19;
    }
}

static int qb_can_create_rx_map(void) {
    void *map = mmap(NULL, (size_t)getpagesize(), PROT_READ | PROT_WRITE,
                     MAP_ANONYMOUS | MAP_SHARED, -1, 0);
    if (map == MAP_FAILED) return 0;
    *(uint32_t *)map = 0xFFFFFFFFU;
    int result = mprotect(map, (size_t)getpagesize(), PROT_READ | PROT_EXEC);
    result |= mprotect(map, (size_t)getpagesize(), PROT_READ | PROT_EXEC);
    munmap(map, (size_t)getpagesize());
    return result == 0;
}

static QJITFlags qb_get_jit_flags(void) {
    static QJITFlags cached;
    static int initialized;
    if (initialized) return cached;
    initialized = 1;
    const char *override = getenv("JIT_FLAGS");
    if (override && *override) {
        if (override[0] == '0' && (override[1] == 'b' || override[1] == 'B'))
            cached = (QJITFlags)strtoul(override + 2, NULL, 2);
        else
            cached = (QJITFlags)strtoul(override, NULL, 0);
        QB_LOG("Q11F JIT flags override=%x", (unsigned)cached);
        return cached;
    }
    int major = qb_os_major();
    if (major >= 26) {
        cached |= QJIT_FLAG_IS_IOS_26;
        if (!qb_can_create_rx_map()) cached |= QJIT_FLAG_FORCE_MIRRORED;
    }
    if (qb_txm_real()) cached |= QJIT_FLAG_HAS_TXM;
    QB_LOG("Q11F JIT flags computed=%x os=%d txm=%d",
           (unsigned)cached, major, (cached & QJIT_FLAG_HAS_TXM) != 0);
    return cached;
}

static int qb_has_flags(QJITFlags flags) {
    return (qb_get_jit_flags() & flags) == flags;
}

// iOS 26 TXM rejects direct vm_protect on dyld even when the RX probe
// succeeds.  The Q11E script implements the required JIT26 patch command, so
// select the mirrored path for every iOS 26 TXM process.
static int qb_uses_mirrored(void) {
    QJITFlags flags = qb_get_jit_flags();
    return (flags & QJIT_FLAG_HAS_TXM) &&
           ((flags & QJIT_FLAG_FORCE_MIRRORED) || (flags & QJIT_FLAG_IS_IOS_26));
}

// ldr x8, value; br x8; value: .ascii "ABCDEFGH"
static unsigned char qb_patch[24] = {
    0x88, 0x00, 0x00, 0x58, 0x00, 0x01, 0x1f, 0xd6,
    0x1f, 0x20, 0x03, 0xd5, 0x1f, 0x20, 0x03, 0xd5,
    0x41, 0x41, 0x41, 0x41, 0x41, 0x41, 0x41, 0x41
};
static unsigned char qb_mmap_sig[] = {0xB0, 0x18, 0x80, 0xD2, 0x01, 0x10, 0x00, 0xD4};
static unsigned char qb_fcntl_sig[] = {0x90, 0x0B, 0x80, 0xD2, 0x01, 0x10, 0x00, 0xD4};
static unsigned char qb_syscall_sig[] = {0x01, 0x10, 0x00, 0xD4};

static int (*qb_orig_fcntl)(int fildes, int cmd, void *param);
static int (*qb_redirect_function)(const char *name, void *patch_addr, void *target) = NULL;

void *qb_jit26_prepare_region(void *addr, size_t len);
void qb_jit26_prepare_patching(void *addr, size_t len);

extern void *__mmap(void *addr, size_t len, int prot, int flags, int fd, off_t offset);
extern int __fcntl(int fildes, int cmd, void *param);

static void qb_memcpy(void *target, const void *source, size_t size) {
    unsigned char *d = target;
    const unsigned char *s = source;
    for (size_t i = 0; i < size; i++) d[i] = s[i];
}

kern_return_t qb_builtin_vm_protect(mach_port_name_t task, mach_vm_address_t address,
                                    mach_vm_size_t size, boolean_t set_max,
                                    vm_prot_t new_prot);
__asm__(
    "_qb_builtin_vm_protect:\n"
    "mov x16, #-0xe\n"
    "svc #0x80\n"
    "ret\n"
);

static int qb_redirect_direct(const char *name, void *patch_addr, void *target) {
    kern_return_t kr = qb_builtin_vm_protect(mach_task_self(), (mach_vm_address_t)patch_addr,
                                            sizeof qb_patch, false,
                                            PROT_READ | PROT_WRITE | VM_PROT_COPY);
    if (kr != KERN_SUCCESS) {
        QB_LOG("Q11F bypass vm_protect RW failed: %s kr=%d", name, (int)kr);
        return 0;
    }
    qb_memcpy(patch_addr, qb_patch, sizeof qb_patch);
    *(void **)((char *)patch_addr + 16) = target;
    sys_icache_invalidate(patch_addr, sizeof qb_patch);
    kr = qb_builtin_vm_protect(mach_task_self(), (mach_vm_address_t)patch_addr,
                               sizeof qb_patch, false, PROT_READ | PROT_EXEC);
    if (kr != KERN_SUCCESS) {
        QB_LOG("Q11F bypass vm_protect RX failed: %s kr=%d", name, (int)kr);
        return 0;
    }
    QB_LOG("Q11F bypass hook %s ok", name);
    return 1;
}

// iOS 26+ TXM: ask the live JIT26 debugger to make the dyld page writable,
// mirror it, then write the branch through the shared mirror.
static int qb_redirect_mirrored(const char *name, void *patch_addr, void *target) {
    if (qb_uses_mirrored())
        qb_jit26_prepare_patching(patch_addr, sizeof qb_patch);
    vm_address_t mirrored = 0;
    vm_prot_t current = 0, maximum = 0;
    kern_return_t kr = vm_remap(mach_task_self(), &mirrored, sizeof qb_patch, 0,
                                VM_FLAGS_ANYWHERE, mach_task_self(),
                                (mach_vm_address_t)patch_addr, false,
                                &current, &maximum, VM_INHERIT_SHARE);
    if (kr != KERN_SUCCESS) {
        QB_LOG("Q11F bypass vm_remap failed: %s kr=%d", name, (int)kr);
        return 0;
    }
    mirrored += (vm_address_t)patch_addr & PAGE_MASK;
    vm_protect(mach_task_self(), mirrored, sizeof qb_patch, false,
               VM_PROT_READ | VM_PROT_WRITE);
    qb_memcpy((void *)mirrored, qb_patch, sizeof qb_patch);
    *(void **)((char *)mirrored + 16) = target;
    sys_icache_invalidate(patch_addr, sizeof qb_patch);
    vm_deallocate(mach_task_self(), mirrored, sizeof qb_patch);
    QB_LOG("Q11F bypass mirror hook %s ok", name);
    return 1;
}

// Amethyst JIT "syscalls": x16=1 prepares a mapping; x16=4 asks the
// Q11F script to prepare a dyld page for patching.
__attribute__((noinline, optnone, naked))
void *qb_jit26_prepare_region(void *addr, size_t len) {
    __asm__("mov x16, #1\nbrk #0xf00d\nret\n");
}
__attribute__((noinline, optnone, naked))
void qb_jit26_prepare_patching(void *addr, size_t len) {
    __asm__("mov x16, #4\nbrk #0xf00d\nret\n");
}

static int qb_search_and_patch(const char *name, char *base, unsigned char *sig,
                               int length, void *target) {
    char *address = NULL;
    for (int i = 0; i < 0x80000; i += 4) {
        if (base[i] == (char)sig[0] && memcmp(base + i, sig, (size_t)length) == 0) {
            address = base + i;
            break;
        }
    }
    if (!address) {
        QB_LOG("Q11F bypass hook %s not found", name);
        return 0;
    }
    QB_LOG("Q11F bypass found %s at %p", name, address);
    return qb_redirect_function ? qb_redirect_function(name, address, target) : 0;
}

static void *qb_dyld_base(void) {
    struct task_dyld_info info;
    mach_msg_type_number_t count = TASK_DYLD_INFO_COUNT;
    if (task_info(mach_task_self(), TASK_DYLD_INFO, (task_info_t)&info, &count) != KERN_SUCCESS)
        return NULL;
    struct dyld_all_image_infos *images = (struct dyld_all_image_infos *)info.all_image_info_addr;
    return (void *)images->dyldImageLoadAddress;
}

static void *qb_hooked_mmap(void *addr, size_t len, int prot, int flags, int fd, off_t offset) {
    if (flags & MAP_JIT) {
        errno = EINVAL;
        return MAP_FAILED;
    }
    void *map = __mmap(addr, len, prot, flags, fd, offset);
    if (fd == -1 || (prot & PROT_EXEC) == 0) return map;
    if (map == MAP_FAILED || mprotect(map, len, prot) == -1) {
        if (map != MAP_FAILED) munmap(map, len);
        map = __mmap(addr, len, prot, flags | MAP_PRIVATE | MAP_ANON, 0, 0);
        if (qb_uses_mirrored())
            qb_jit26_prepare_region(map, len);
        void *loaded = __mmap(NULL, len, PROT_READ, MAP_PRIVATE, fd, offset);
        if (loaded != MAP_FAILED) {
            if (qb_redirect_function == qb_redirect_direct) {
                mprotect(map, len, PROT_READ | PROT_WRITE);
                memcpy(map, loaded, len);
                mprotect(map, len, prot);
            } else {
                vm_address_t mirrored = 0;
                vm_prot_t current = 0, maximum = 0;
                if (vm_remap(mach_task_self(), &mirrored, len, 0, VM_FLAGS_ANYWHERE,
                             mach_task_self(), (mach_vm_address_t)map, false,
                             &current, &maximum, VM_INHERIT_SHARE) == KERN_SUCCESS) {
                    vm_protect(mach_task_self(), mirrored, len, false,
                               VM_PROT_READ | VM_PROT_WRITE);
                    memcpy((void *)mirrored, loaded, len);
                    vm_deallocate(mach_task_self(), mirrored, len);
                }
            }
            munmap(loaded, len);
        }
    }
    return map;
}

static int qb_hooked_fcntl(int fildes, int cmd, void *param) {
    if (cmd == F_ADDFILESIGS_RETURN) {
#if !TARGET_OS_SIMULATOR
        int ignore = qb_has_flags(QJIT_FLAG_IS_IOS_26 | QJIT_FLAG_HAS_TXM) &&
                     !qb_has_flags(QJIT_FLAG_FORCE_MIRRORED);
        if (!ignore && qb_orig_fcntl) qb_orig_fcntl(fildes, cmd, param);
#endif
        fsignatures_t *signature = (fsignatures_t *)param;
        if (signature) signature->fs_file_start = (off_t)0xFFFFFFFF;
        return 0;
    }
    if (cmd == F_CHECK_LV) return 0;
    return qb_orig_fcntl ? qb_orig_fcntl(fildes, cmd, param) : -1;
}

int quartzDyldBypassInstall(void) {
    static int state = -1;
    if (state >= 0) return state;
    state = 0;

    QJITFlags flags = qb_get_jit_flags();
    QB_LOG("Q11F selection mirror=%d force=%d txm=%d rxprobe=%d",
           qb_uses_mirrored(),
           (flags & QJIT_FLAG_FORCE_MIRRORED) != 0,
           (flags & QJIT_FLAG_HAS_TXM) != 0,
           qb_can_create_rx_map());
    if (qb_uses_mirrored()) {
        QB_LOG("Q11F bypass using mirrored dyld patching");
        qb_redirect_function = qb_redirect_mirrored;
    } else if (flags & QJIT_FLAG_FORCE_MIRRORED) {
        QB_LOG("Q11F bypass unsupported: mirrored non-TXM path needs hardware breakpoints");
        return 0;
    } else {
        QB_LOG("Q11F bypass using direct dyld patching");
        qb_redirect_function = qb_redirect_direct;
    }

    signal(SIGBUS, SIG_IGN);
    qb_orig_fcntl = __fcntl;
    char *dyld = qb_dyld_base();
    if (!dyld) {
        QB_LOG("Q11F bypass dyld base unavailable");
        signal(SIGBUS, SIG_DFL);
        return 0;
    }
    int mmap_ok = qb_search_and_patch("dyld_mmap", dyld, qb_mmap_sig,
                                      sizeof qb_mmap_sig, qb_hooked_mmap);
    int fcntl_ok = qb_search_and_patch("dyld_fcntl", dyld, qb_fcntl_sig,
                                       sizeof qb_fcntl_sig, qb_hooked_fcntl);
    if (!fcntl_ok) {
        char *fcntl_addr = NULL;
        for (int i = 0; i < 0x80000; i += 4) {
            if (dyld[i] == (char)qb_syscall_sig[0] &&
                memcmp(dyld + i, qb_syscall_sig, 4) == 0) {
                uint32_t *prev = (uint32_t *)(dyld + i - 4);
                if ((*prev >> 26) == 0x5) {
                    fcntl_addr = dyld + i - 4;
                    break;
                }
            }
        }
        if (fcntl_addr) {
            uint32_t *instruction = (uint32_t *)fcntl_addr;
            int32_t offset = ((int32_t)((*instruction) << 6)) >> 4;
            qb_orig_fcntl = (void *)(fcntl_addr + offset);
            fcntl_ok = qb_redirect_function ? qb_redirect_function(
                "dyld_fcntl (pre-hooked)", fcntl_addr, qb_hooked_fcntl) : 0;
        }
    }
    signal(SIGBUS, SIG_DFL);
    state = (mmap_ok && fcntl_ok) ? 1 : 0;
    QB_LOG("Q11F bypass result mmap=%d fcntl=%d state=%d", mmap_ok, fcntl_ok, state);
    return state;
}
