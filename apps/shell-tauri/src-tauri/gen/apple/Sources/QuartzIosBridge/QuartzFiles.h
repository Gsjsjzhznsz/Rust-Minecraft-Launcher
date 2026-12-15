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
