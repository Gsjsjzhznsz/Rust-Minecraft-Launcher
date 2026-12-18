#define _POSIX_C_SOURCE 200809L
#ifdef __APPLE__
#define _DARWIN_C_SOURCE
#endif
#include "QuartzRuntimeInventory.h"
#include <dirent.h>
#include <fcntl.h>
#include <stdio.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

static int folder(int parent,const char *name) {
    return parent<0 ? -1 : openat(parent,name,O_RDONLY|O_DIRECTORY|O_NOFOLLOW|O_CLOEXEC);
}
static int present(int parent,const char *name) {
    struct stat st;
    return parent>=0 && !fstatat(parent,name,&st,AT_SYMLINK_NOFOLLOW) &&
           S_ISREG(st.st_mode) && st.st_size>0;
}
static unsigned majorVersion(int home) {
    if(!present(home,"release")) return 0;
    int fd=openat(home,"release",O_RDONLY|O_NOFOLLOW|O_NONBLOCK|O_CLOEXEC);
    if(fd<0) return 0;
    char data[8193];
    ssize_t n=read(fd,data,sizeof data-1);
    close(fd);
    if(n<=0) return 0;
    data[n]=0;
    char *state=NULL;
    for(char *line=strtok_r(data,"\n",&state);line;line=strtok_r(NULL,"\n",&state)) {
        unsigned version;
        if(sscanf(line,"JAVA_VERSION=\"1.%3u",&version)==1 ||
           sscanf(line,"JAVA_VERSION=\"%3u",&version)==1) return version;
    }
    return 0;
}
int quartzScanRuntimes(const char *documents,void (*report)(const char *)) {
    int docs=open(documents,O_RDONLY|O_DIRECTORY|O_CLOEXEC);
    if(docs<0) return -1;
    mkdirat(docs,"java_runtimes",0700);
    int fd=folder(docs,"java_runtimes");
    close(docs);
    if(fd<0) return -1;
    DIR *dir=fdopendir(fd);
    if(!dir) { close(fd); return -1; }
    int seen=0,complete=0;
    struct dirent *entry;
    while(seen<64 && (entry=readdir(dir))) {
        if(entry->d_name[0]=='.') continue;
        int home=folder(fd,entry->d_name);
        if(home<0) continue;
        int lib=folder(home,"lib"),server=folder(lib,"server"),jli=folder(lib,"jli");
        int launcher=present(lib,"libjli.dylib") || present(jli,"libjli.dylib");
        int vm=present(server,"libjvm.dylib"),modules=present(lib,"modules");
        unsigned major=majorVersion(home);
        ++seen;
        complete+=launcher && vm && modules;
        char msg[160];
        snprintf(msg,sizeof msg,"RUNTIME candidate=%d java=%u jli=%d jvm=%d modules=%d",seen,major,launcher,vm,modules);
        report(msg);
        if(jli>=0) close(jli);
        if(server>=0) close(server);
        if(lib>=0) close(lib);
        close(home);
    }
    closedir(dir);
    char summary[112];
    snprintf(summary,sizeof summary,"RUNTIME scanned=%d complete=%d active=bundled-17",seen,complete);
    report(summary);
    return complete;
}
