#include "QuartzJVM.h"
#include <limits.h>
#include <stdatomic.h>
#include <stdlib.h>
#include <string.h>

// The Apple JLI startup thread re-enters main while the first call is still live.
static _Atomic(JLI_Launch_t) entry;
int quartzJvmUsed(void) { return atomic_load(&entry)!=NULL; }
static int invoke(JLI_Launch_t fn,int argc,const char **argv) {
    return fn(argc,argv,0,NULL,0,NULL,"","","java","java",0,0,0,0);
}
int quartzJvmStart(JLI_Launch_t fn,QuartzArgs *args) {
    JLI_Launch_t empty=NULL;
    if(!fn || !args || !args->count || !atomic_compare_exchange_strong(&entry,&empty,fn)) return -6;
    return invoke(fn,args->count,args->values);
}
int quartzJvmReenter(int argc,const char **argv) {
    JLI_Launch_t fn=atomic_load(&entry);
    return fn ? invoke(fn,argc,argv) : -6;
}
void quartzFreeArgs(QuartzArgs *args) {
    for(int i=0;i<args->count;i++) free((void *)args->values[i]);
    free(args->values);
    *args=(QuartzArgs){0};
}
static int append(QuartzArgs *args,const char *value) {
    if(!value) return 0;
    size_t n=strlen(value)+1;
    char *owned=malloc(n);
    if(!owned) return 0;
    memcpy(owned,value,n);
    args->values[args->count++]=owned;
    return 1;
}
int quartzBuildArgs(QuartzArgs *out,QuartzStrings vm,QuartzStrings cp,const char *mainClass,
                    QuartzStrings game,QuartzArgAt get) {
    if(!out || !get || !mainClass || !*mainClass || vm.count>INT_MAX/3 ||
       cp.count>INT_MAX/3 || game.count>INT_MAX/3) return 0;
    *out=(QuartzArgs){0,calloc(vm.count+game.count+5,sizeof(char *))};
    if(!out->values) return 0;
    if(!append(out,"java")) goto fail;
    int explicitCp=0;
    for(size_t i=0;i<vm.count;i++) {
        const char *s=get(vm.list,i);
        if(!s || !*s) continue;
        if(!strcmp(s,"-cp") || !strcmp(s,"-classpath") || !strcmp(s,"--class-path") ||
           !strncmp(s,"--class-path=",13) || !strncmp(s,"-cp=",4)) explicitCp=1;
        if(!append(out,s)) goto fail;
    }
    if(!explicitCp && cp.count) {
        if(!append(out,"-cp")) goto fail;
        size_t length=0;
        for(size_t i=0;i<cp.count;i++) {
            const char *s=get(cp.list,i);
            if(!s || !*s || strlen(s)>=SIZE_MAX-length) goto fail;
            length+=strlen(s)+1;
        }
        char *path=malloc(length);
        if(!path) goto fail;
        out->values[out->count++]=path;
        for(size_t i=0;i<cp.count;i++) {
            const char *s=get(cp.list,i);
            size_t n=strlen(s);
            memcpy(path,s,n);
            path+=n;
            *path++=i+1==cp.count ? 0 : ':';
        }
    }
    if(!append(out,mainClass)) goto fail;
    for(size_t i=0;i<game.count;i++) if(!append(out,get(game.list,i))) goto fail;
    return 1;
fail:
    quartzFreeArgs(out);
    return 0;
}
