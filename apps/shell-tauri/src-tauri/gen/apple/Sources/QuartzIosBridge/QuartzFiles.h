#pragma once
#include <stdint.h>
#include <sys/stat.h>
#include <string.h>

static inline int64_t quartzFileBytes(const char *path) {
    struct stat info;
    return path && stat(path,&info)==0 && S_ISREG(info.st_mode) ? (int64_t)info.st_size : -1;
}
static inline int quartzFileMatches(int64_t bytes,int64_t expected) {
    return bytes>0 && (expected<0 || bytes==expected);
}
static inline int quartzSafeLibrary(const char *name) {
    if(!name || !*name || *name=='/' || *name=='~' || strchr(name,':')) return 0;
    for(const char *part=name;part;) {
        const char *end=strchr(part,'/');
        size_t len=end ? (size_t)(end-part) : strlen(part);
        if(!len || (len==2 && !memcmp(part,"..",2))) return 0;
        part=end ? end+1 : NULL;
    }
    return 1;
}

// Match Maven coordinates, not a device or Minecraft version. The Java
// modules and the native dispatch ABI must be replaced together.
static inline unsigned quartzJnaModule(const char *path) {
    if(!path || strncmp(path,"net/java/dev/jna/",17)) return 0;
    path+=17;
    if(!strcmp(path,"jna/5.19.1-mojang/jna-5.19.1-mojang.jar")) return 1;
    if(!strcmp(path,"jna-platform/5.19.1-mojang/jna-platform-5.19.1-mojang.jar")) return 2;
    return 0;
}

enum QuartzLibrary { QuartzInvalid, QuartzDesktop, QuartzConditional, QuartzPortable };
static inline enum QuartzLibrary quartzLibraryKind(const char *path,int conditional) {
    if(!quartzSafeLibrary(path)) return QuartzInvalid;
    if(!strncmp(path,"org/lwjgl/",10)) return QuartzDesktop;
    return conditional ? QuartzConditional : QuartzPortable;
}
static inline int quartzAssetHash(const char *hash) {
    return hash && strlen(hash)==40 && strspn(hash,"0123456789abcdef")==40;
}
static inline int quartzAssetIndex(const char *indexID) {
    return indexID && *indexID && strspn(indexID,"0123456789")==strlen(indexID);
}
