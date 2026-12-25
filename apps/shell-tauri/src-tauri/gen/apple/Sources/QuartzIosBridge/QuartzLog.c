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
#include <string.h>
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

// Observe the files Log4j actually opened. A successful chdir alone does not
// establish that the instance log or either user-facing copy is writable.
#ifdef __APPLE__
#include <mach-o/dyld.h>
static char dependencyFile[PATH_MAX];
// Only image basenames from the application and its external runtime.
// A loaded image is evidence of mapping, not proof that every API was used.
static void reportImages(int frame) {
    if(!dependencyFile[0]) return;
    FILE *out=fopen(dependencyFile,"a");
    if(!out) return;
    uint32_t count=_dyld_image_count();
    for(uint32_t i=0;i<count;i++) {
        const char *image=_dyld_get_image_name(i);
        if(!image || (!strstr(image,".app/Frameworks/") && !strstr(image,"/java_runtimes/"))) continue;
        const char *name=strrchr(image,'/');
        if(name) fprintf(out,"LOADED_IMAGE frame=%d group=%s name=%s\n",frame,
            strstr(image,"/java_runtimes/")?"java":strstr(image,"/lwjgl341/")?"341":"app",name+1);
    }
    fclose(out);
}
#endif
static char targets[3][PATH_MAX];
static long long logBytes(const char *file) {
    struct stat info;
    if(!*file) return -EINVAL;
    if(stat(file,&info)!=0) return -errno;
    return S_ISREG(info.st_mode)?(long long)info.st_size:-EINVAL;
}

void quartzGameLogPaths(const char *docs,const char *game) {
#ifdef __APPLE__
    int written=snprintf(dependencyFile,sizeof dependencyFile,"%s/quartz-dependencies.log",docs);
    if(written<0 || (size_t)written>=sizeof dependencyFile) dependencyFile[0]=0;
#endif
    const char *roots[]={game,docs,docs};
    const char *suffix[]={"logs/latest.log","quartz-latest.log","quartz-game/logs/game-latest.log"};
    pthread_mutex_lock(&lock);
    for(int i=0;i<3;i++){
        int n=snprintf(targets[i],PATH_MAX,"%s/%s",roots[i],suffix[i]);
        if(n<0 || n>=PATH_MAX) targets[i][0]=0;
    }
    pthread_mutex_unlock(&lock);
    size_t len=strlen(docs);
    const char *relative=!strncmp(docs,game,len) && game[len]=='/'?game+len+1:"(external)";
    char line[PATH_MAX+100];
    snprintf(line,sizeof line,"GAME_LOG path=%s/logs/latest.log export=quartz-latest.log",relative);
    quartzRenderLog(line);
}

void quartzCheckGameLogs(int frame) {
    int saved=errno;
#ifdef __APPLE__
    reportImages(frame);
#endif
    char line[240];
    pthread_mutex_lock(&lock);
    snprintf(line,sizeof line,"GAME_LOG frame=%d instance_bytes=%lld files_bytes=%lld viewer_bytes=%lld",
        frame,logBytes(targets[0]),logBytes(targets[1]),logBytes(targets[2]));
    pthread_mutex_unlock(&lock);
    quartzRenderLog(line);
    errno=saved;
}
