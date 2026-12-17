#include "QuartzLog.h"
#include <assert.h>
#include <errno.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>
#include <sys/stat.h>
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
    assert(mkdir("logs",0700)==0);
    quartzGameLogPaths(".",".");
    quartzCheckGameLogs(1);
    file=fopen("logs/latest.log","w");
    assert(file && fputs("test",file)>=0);
    fclose(file);
    quartzCheckGameLogs(120);
    file=fopen("quartz-probe.log","r");
    assert(file);
    int found=0;
    while(fgets(line,sizeof line,file)){
        if(strstr(line,"frame=1 instance_bytes=-")) found|=1;
        if(strstr(line,"frame=120 instance_bytes=4")) found|=2;
    }
    fclose(file);
    assert(found==3);
}
