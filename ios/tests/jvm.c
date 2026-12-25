#include "QuartzFiles.h"
#include "QuartzJVM.h"
#include <assert.h>
#include <string.h>

static const char *at(const void *p,size_t i) { return ((const char *const *)p)[i]; }
static int calls;
static int32_t launch(int n,const char **v,int j,const char **jv,int c,const char **cv,
                      const char *full,const char *dot,const char *p,const char *l,
                      unsigned char a,unsigned char b,unsigned char w,int32_t e) {
    assert(quartzJvmUsed() && n==7 && !v[n] && !j && !c);
    assert(!strcmp(v[0],"java") && !strcmp(v[2],"-cp") && !strcmp(v[3],"one:two"));
    assert(!strcmp(v[4],"Main") && !strcmp(v[5],"") && !strcmp(v[6],"last"));
    if(++calls==1) return quartzJvmReenter(n,v);
    return 17;
}
int main(void) {
    assert(quartzSafeLibrary("pkg/x.jar") && !quartzSafeLibrary("pkg/../x.jar"));
    assert(quartzFileMatches(10,10) && !quartzFileMatches(0,10));
    const char *cp[]={"one","two"},*vm[]={"-Xmx256m","--class-path","given"},*game[]={"","last"};
    QuartzArgs args={0};
    assert(!quartzJvmUsed() && quartzJvmReenter(0,NULL)==-6);
    assert(quartzBuildArgs(&args,(QuartzStrings){vm,3},(QuartzStrings){cp,2},"Main",(QuartzStrings){game,2},at));
    assert(args.count==7 && !strcmp(args.values[3],"given"));
    quartzFreeArgs(&args);
    assert(quartzBuildArgs(&args,(QuartzStrings){vm,1},(QuartzStrings){cp,2},"Main",(QuartzStrings){game,2},at));
    assert(quartzJvmStart(launch,&args)==17 && calls==2);
    assert(quartzJvmStart(launch,&args)==-6);
    quartzFreeArgs(&args);
}
