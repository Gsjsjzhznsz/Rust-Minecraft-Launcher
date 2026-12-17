#include "QuartzLog.h"
#include <assert.h>
#include <errno.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>
int main(int argc,char **argv) {
    assert(argc==2 && chdir(argv[1])==0);
    FILE *file=fopen("quartz-probe.log","w");
    assert(file && fseek(file,512*1024,SEEK_SET)==0);
    fputc('x',file);
    fclose(file);
    errno=EINVAL;
    quartzLogStart(".");
    quartzRenderLog("session");
    assert(errno==EINVAL && access("quartz-probe.log.old",F_OK)==0);
    file=fopen("quartz-probe.log","r");
    char line[256];
    assert(file && fgets(line,sizeof line,file));
    assert(strstr(line,"uptime=") && strstr(line,"tid=") && strstr(line,"session"));
    fclose(file);
}
