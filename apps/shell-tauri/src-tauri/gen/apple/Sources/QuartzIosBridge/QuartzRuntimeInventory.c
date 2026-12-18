#define _POSIX_C_SOURCE 200809L
#ifdef __APPLE__
#define _DARWIN_C_SOURCE
#endif
#include "QuartzRuntimeInventory.h"
#include <dirent.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdint.h>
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
// Thin little-endian arm64 Mach-O. A signature blob is not a trust decision:
// only dyld at launch can establish acceptance on the installed device.
static QuartzRuntimeStatus inspect(int parent,const char *name) {
    int fd=openat(parent,name,O_RDONLY|O_NOFOLLOW|O_CLOEXEC|O_NONBLOCK);
    if(fd<0) return QRIncomplete;
    struct stat st;
    uint32_t h[8],cmd[4];
    int ios=0,signedImage=0;
    QuartzRuntimeStatus status=QRPlatform;
    if(fstat(fd,&st) || !S_ISREG(st.st_mode) || read(fd,h,sizeof h)!=sizeof h ||
       h[0]!=0xfeedfacf || h[1]!=0x0100000c || h[3]!=6 || h[4]>2048 ||
       h[5]>1048576 || sizeof h+h[5]>(uint64_t)st.st_size) goto done;
    off_t pos=sizeof h,end=pos+h[5];
    for(uint32_t i=0;i<h[4];i++) {
        if(pos+16>end || pread(fd,cmd,sizeof cmd,pos)!=sizeof cmd ||
           cmd[1]<16 || pos+cmd[1]>end) goto done;
        if(cmd[0]==0x25 || (cmd[0]==0x32 && cmd[1]>=24 && cmd[2]==2)) ios=1;
        if(cmd[0]==0x1d && cmd[2]>=(uint64_t)end && cmd[3] &&
           (uint64_t)cmd[2]+cmd[3]<=(uint64_t)st.st_size) signedImage=1;
        pos+=cmd[1];
    }
    if(pos==end && ios) status=signedImage?QRReady:QRSignature;
done:
    close(fd);
    return status;
}

static int runtimeDirectory(const char *documents) {
    int docs=open(documents,O_RDONLY|O_DIRECTORY|O_CLOEXEC);
    if(docs<0) return -1;
    mkdirat(docs,"java_runtimes",0700);
    int fd=folder(docs,"java_runtimes");
    close(docs);
    if(fd<0) return -1;
    return fd;
}
static QuartzRuntimeStatus checkHome(int home,unsigned *version,int *flags) {
    int lib=folder(home,"lib"),server=folder(lib,"server"),jli=folder(lib,"jli");
    struct stat primary;
    int location=lib>=0 && !fstatat(lib,"libjli.dylib",&primary,AT_SYMLINK_NOFOLLOW)?lib:jli;
    int launcher=present(location,"libjli.dylib");
    int vm=present(server,"libjvm.dylib"),modules=present(lib,"modules");
    unsigned major=majorVersion(home);
    *version=major;
    if(flags) {flags[0]=launcher; flags[1]=vm; flags[2]=modules;}
    QuartzRuntimeStatus status=QRIncomplete;
    if(launcher && vm && modules) {
        status=QRVersion;
        if(major==17 || major==21 || major==25) {
            status=inspect(location,"libjli.dylib");
            if(status==QRReady) status=inspect(server,"libjvm.dylib");
        }
    }
    if(jli>=0) close(jli);
    if(server>=0) close(server);
    if(lib>=0) close(lib);
    return status;
}
unsigned quartzJavaVersion(const char *documents,const char *name) {
    if(!documents || !name || !*name || *name=='.' || strchr(name,'/')) return 0;
    int fd=runtimeDirectory(documents);
    if(fd<0) return 0;
    int home=folder(fd,name);
    close(fd);
    if(home<0) return 0;
    unsigned version=0;
    QuartzRuntimeStatus status=checkHome(home,&version,NULL);
    close(home);
    return status==QRReady?version:0;
}

int quartzScanRuntimes(const char *documents,void (*report)(const char *)) {
    return quartzListRuntimes(documents,report,NULL,NULL);
}
int quartzListRuntimes(const char *documents,void (*report)(const char *),QuartzRuntimeVisitor visit,void *context) {
    int fd=runtimeDirectory(documents);
    if(fd<0) return -1;
    DIR *dir=fdopendir(fd);
    if(!dir) { close(fd); return -1; }
    int seen=0,complete=0;
    struct dirent *entry;
    while(seen<64 && (entry=readdir(dir))) {
        if(entry->d_name[0]=='.') continue;
        int home=folder(fd,entry->d_name);
        if(home<0) continue;
        int flags[3];
        unsigned major;
        QuartzRuntimeStatus status=checkHome(home,&major,flags);
        ++seen;
        complete+=flags[0] && flags[1] && flags[2];
        if(visit) visit(context,entry->d_name,major,status);
        char msg[160];
        snprintf(msg,sizeof msg,"RUNTIME candidate=%d java=%u jli=%d jvm=%d modules=%d status=%d",seen,major,flags[0],flags[1],flags[2],status);
        report(msg);
        close(home);
    }
    closedir(dir);
    char summary[112];
    snprintf(summary,sizeof summary,"RUNTIME scanned=%d complete=%d",seen,complete);
    report(summary);
    return complete;
}

#include <dlfcn.h>
// After an external JLI failure, isolate the VM dependency without starting it.
void quartzProbeVmLibrary(const char *path,void (*report)(const char *)) {
    report("RUNTIME vm_probe=begin");
    void *lib=dlopen(path,RTLD_NOW|RTLD_LOCAL);
    if(!lib) {
        const char *err=dlerror();
        const char *reason="RUNTIME vm_probe=load_error";
        if(err && (strstr(err,"signature") || strstr(err,"Team ID"))) reason="RUNTIME vm_probe=signature";
        else if(err && strstr(err,"Library not loaded")) reason="RUNTIME vm_probe=dependency";
        if(err) fprintf(stderr,"Quartz VM loader: %s\n",err);
        report(reason);
        return;
    }
    report(dlsym(lib,"JNI_CreateJavaVM")?"RUNTIME vm_probe=symbol_ok":"RUNTIME vm_probe=symbol_missing");
    dlclose(lib);
}
