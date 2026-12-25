#pragma once
#include <stdio.h>
#include <string.h>

// Report only numeric/boolean graphics preferences. Never dump chat, servers or keybinds.
static inline int quartzGraphicsOption(char *line) {
    static const char *const keys[]={"graphicsMode","guiScale","maxFps","mipmapLevels",
        "renderDistance","simulationDistance","enableVsync","fullscreen","particles",
        "biomeBlendRadius","entityDistanceScaling","ao","renderClouds","fov"};
    line[strcspn(line,"\r\n")]=0;
    const char *sep=strchr(line,':');
    if(!sep || !sep[1]) return 0;
    const char *v=sep+1;
    if(strlen(v)>16 || (strcmp(v,"true") && strcmp(v,"false") &&
        strspn(v,"0123456789.-")!=strlen(v))) return 0;
    for(size_t i=0;i<sizeof keys/sizeof keys[0];i++)
        if(strlen(keys[i])==(size_t)(sep-line) && !strncmp(line,keys[i],sep-line)) return 1;
    return 0;
}

static inline void quartzReportGraphics(const char *path,void (*report)(const char *)) {
    FILE *file=path?fopen(path,"r"):NULL;
    if(!file){report("Q14F OPTIONS no readable saved preferences");return;}
    char line[512],message[560];
    while(fgets(line,sizeof line,file)){
        if(!strchr(line,'\n') && !feof(file)){
            int c;
            do { c=fgetc(file); } while(c!=EOF && c!='\n');
            continue;
        }
        if(quartzGraphicsOption(line)){
            snprintf(message,sizeof message,"Q14F OPTIONS saved %s",line);
            report(message);
        }
    }
    fclose(file);
}

// Undo the old forced pair only. Never create a new options file.
static inline size_t quartzRestoreSync(char *out,const char *src,size_t len) {
    int unlimited=0,off=0;
    size_t n=0;
    for(size_t i=0;i<len;) {
        const char *e=memchr(src+i,'\n',len-i);
        size_t count=e?(size_t)(e-src)+1-i:len-i;
        size_t line=count;
        while(line && (src[i+line-1]=='\r'||src[i+line-1]=='\n')) --line;
        if(line==10 && !memcmp(src+i,"maxFps:260",10)) {
            memcpy(out+n,"maxFps:120",10); n+=10; unlimited=1;
        } else if(line==17 && !memcmp(src+i,"enableVsync:false",17)) {
            memcpy(out+n,"enableVsync:true",16); n+=16; off=1;
        } else line=0;
        memcpy(out+n,src+i+line,count-line);
        n+=count-line;
        i+=count;
    }
    return unlimited && off ? n : 0;
}
