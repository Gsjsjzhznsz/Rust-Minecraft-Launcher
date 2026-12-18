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
    if(!file){report("Q11C OPTIONS no readable saved preferences");return;}
    char line[512],message[560];
    while(fgets(line,sizeof line,file)){
        if(!strchr(line,'\n') && !feof(file)){
            int c;
            do { c=fgetc(file); } while(c!=EOF && c!='\n');
            continue;
        }
        if(quartzGraphicsOption(line)){
            snprintf(message,sizeof message,"Q11C OPTIONS saved %s",line);
            report(message);
        }
    }
    fclose(file);
}
