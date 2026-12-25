#define _POSIX_C_SOURCE 200809L
#include "QuartzRuntimeInventory.h"
#include <assert.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>
static int matched;
static void visit(void *context,const char *name,unsigned major,QuartzRuntimeStatus status) {
    assert(!strcmp(name,"test") && major==21);
    *(int *)context=status;
}
static void image(const char *path,unsigned platform,unsigned signature) {
    uint32_t data[]={0xfeedfacf,0x0100000c,0,6,2,40,0,0,
        0x32,24,platform,0,0,0,0x1d,16,72,signature,0};
    FILE *f=fopen(path,"wb");
    assert(f && fwrite(data,sizeof data,1,f)==1 && !fclose(f));
}
static void report(const char *msg) {
    if(strstr(msg,"java=21 jli=1 jvm=1 modules=1")) matched++;
}
static void writeFile(const char *name,const char *content) {
    FILE *file=fopen(name,"w");
    assert(file && fputs(content,file)>=0 && !fclose(file));
}
int main(int argc,char **argv) {
    assert(argc==2 && !chdir(argv[1]));
    assert(quartzScanRuntimes(".",report)==0);
    assert(!mkdir("java_runtimes/test",0700));
    assert(!mkdir("java_runtimes/test/lib",0700));
    assert(!mkdir("java_runtimes/test/lib/jli",0700));
    assert(!mkdir("java_runtimes/test/lib/server",0700));
    writeFile("java_runtimes/test/release","JAVA_VERSION=\"21.0.2\"\n");
    writeFile("java_runtimes/test/lib/jli/libjli.dylib","x");
    writeFile("java_runtimes/test/lib/server/libjvm.dylib","x");
    assert(!quartzScanRuntimes(".",report));
    writeFile("java_runtimes/test/lib/modules","x");
    assert(quartzScanRuntimes(".",report)==1 && matched==1);
    int status=-1;
    const char *jli="java_runtimes/test/lib/jli/libjli.dylib";
    const char *vm="java_runtimes/test/lib/server/libjvm.dylib";
    image(jli,2,4); image(vm,1,4);
    assert(quartzListRuntimes(".",report,visit,&status)==1 && status==QRPlatform);
    image(vm,2,0);
    assert(quartzListRuntimes(".",report,visit,&status)==1 && status==QRSignature);
    image(vm,2,4);
    assert(quartzListRuntimes(".",report,visit,&status)==1 && status==QRReady);
    assert(quartzJavaVersion(".","test")==21);
    assert(!quartzJavaVersion(".","../java_runtimes/test"));
    assert(!quartzJavaVersion(".",".staging"));
    assert(!symlink("jli/libjli.dylib","java_runtimes/test/lib/libjli.dylib"));
    assert(!quartzListRuntimes(".",report,visit,&status) && status==QRIncomplete);
}
