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
    if(!file){report("Q12H OPTIONS no readable saved preferences");return;}
    char line[512],message[560];
    while(fgets(line,sizeof line,file)){
        if(!strchr(line,'\n') && !feof(file)){
            int c;
            do { c=fgetc(file); } while(c!=EOF && c!='\n');
            continue;
        }
        if(quartzGraphicsOption(line)){
            snprintf(message,sizeof message,"Q12H OPTIONS saved %s",line);
            report(message);
        }
    }
    fclose(file);
}

// Preserve arbitrary resource pack and keybind lines byte-for-byte. Output is
// at most input length + 64 bytes. 260 is vanilla's unlimited sentinel.
static inline size_t quartzFrameOptions(char *out,const char *src,size_t len,int java) {
    size_t n=0;
    if(!len) n=(size_t)sprintf(out,"version:%d\n",java==25?4903:java==21?4671:3465);
    for(size_t i=0;i<len;) {
        const char *e=memchr(src+i,'\n',len-i);
        size_t count=e?(size_t)(e-src)+1-i:len-i;
        if(!(count>=7 && !memcmp(src+i,"maxFps:",7)) &&
           !(count>=12 && !memcmp(src+i,"enableVsync:",12))) {
            memcpy(out+n,src+i,count);
            n+=count;
        }
        i+=count;
    }
    if(n && out[n-1]!='\n') out[n++]='\n';
    return n+(size_t)sprintf(out+n,"enableVsync:false\nmaxFps:260\n");
}

static inline int quartzWorldWorkers(int cores) {
    // Reserve headroom for render, integrated server and Metal compilation.
    return cores<4 ? 1 : cores>=8 ? 4 : cores/2;
}
