#define _POSIX_C_SOURCE 200809L
#ifdef __APPLE__
#define _DARWIN_C_SOURCE
#endif
#include "QuartzLog.h"
#include <errno.h>
#include <limits.h>
#include <pthread.h>
#include <stdint.h>
#include <stdio.h>
#include <sys/stat.h>
#include <time.h>

static pthread_mutex_t lock=PTHREAD_MUTEX_INITIALIZER;
static char path[PATH_MAX];
static FILE *stream;

// Prepare once before launching the UI. Keep one previous log for crash diagnosis.
void quartzLogStart(const char *directory) {
    int saved=errno;
    pthread_mutex_lock(&lock);
    if(directory && !path[0]) {
        int n=snprintf(path,sizeof path,"%s/quartz-probe.log",directory);
        if(n<0 || (size_t)n>=sizeof path) path[0]=0;
        else {
            struct stat info;
            if(!stat(path,&info) && info.st_size>512*1024) {
                char old[PATH_MAX+4];
                snprintf(old,sizeof old,"%s.old",path);
                rename(path,old);
            }
        }
    }
    pthread_mutex_unlock(&lock);
    errno=saved;
}

static double seconds(clockid_t clock) {
    struct timespec t={0};
    clock_gettime(clock,&t);
    return t.tv_sec+t.tv_nsec*1e-9;
}

void quartzRenderLog(const char *message) {
    int saved=errno;
    uint64_t tid=0;
#ifdef __APPLE__
    pthread_threadid_np(NULL,&tid);
#else
    tid=(uintptr_t)pthread_self();
#endif
    pthread_mutex_lock(&lock);
    if(!stream && path[0]) stream=fopen(path,"a");
    FILE *out=stream;
    fprintf(out?out:stderr,"%.3f uptime=%.3f tid=%llu %s\n",seconds(CLOCK_REALTIME),
            seconds(CLOCK_MONOTONIC),(unsigned long long)tid,message?message:"(null)");
    if(out && (fflush(out) || ferror(out))) { fclose(out); stream=NULL; }
    pthread_mutex_unlock(&lock);
    errno=saved;
}
