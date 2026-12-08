#import <UIKit/UIKit.h>
#include <stdbool.h>
#include <signal.h>
#include <spawn.h>
#include <sys/wait.h>

#ifndef PT_TRACE_ME
#define PT_TRACE_ME 0
#endif
#ifndef PT_DETACH
#define PT_DETACH 11
#endif
extern int ptrace(int request, int pid, void *addr, int data);
extern char **environ;

extern int quartz_ios_cs_debugged(void);
extern bool quartz_ios_has_no_sandbox_ent(void);
extern int quartz_jvm_reentry_active(void);
extern int quartz_jvm_reentry_main(int argc, char *argv[]);

int main(int argc, char *argv[]) {
    @autoreleasepool {
        // libjli apple_main 重入：必须最先于一切初始化（Prisma/Amethyst 同款契约）。
        if (quartz_jvm_reentry_active()) {
            return quartz_jvm_reentry_main(argc, argv);
        }
        // JIT 自开轨：TrollStore/no-sandbox 渠道，posix_spawn 自身 + PT_TRACE_ME。
        if (argc == 2 && !quartz_ios_cs_debugged()) {
            return ptrace(PT_TRACE_ME, 0, 0, 0);
        }
        if (!quartz_ios_cs_debugged() && quartz_ios_has_no_sandbox_ent()) {
            pid_t pid = -1;
            char *child_argv[] = { argv[0], (char *)"", NULL };
            int rc = posix_spawnp(&pid, argv[0], NULL, NULL, child_argv, environ);
            if (rc == 0) {
                waitpid(pid, NULL, WUNTRACED);
                ptrace(PT_DETACH, pid, NULL, 0);
                kill(pid, SIGTERM);
                wait(NULL);
            }
        }
        return UIApplicationMain(argc, argv, nil, @"AppDelegate");
    }
}
