#include "QuartzRuntimeInventory.h"
#include <assert.h>
#include <stdio.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>
static int matched;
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
}
