#pragma once
#include <stddef.h>
#include <stdint.h>

typedef int32_t (*JLI_Launch_t)(int,const char **,int,const char **,int,const char **,
    const char *,const char *,const char *,const char *,unsigned char,unsigned char,unsigned char,int32_t);
typedef struct { int count; const char **values; } QuartzArgs;
typedef const char *(*QuartzArgAt)(const void *,size_t);
typedef struct { const void *list; size_t count; } QuartzStrings;
int quartzBuildArgs(QuartzArgs *,QuartzStrings,QuartzStrings,const char *,QuartzStrings,QuartzArgAt);
void quartzFreeArgs(QuartzArgs *);
int quartzJvmUsed(void);
int quartzJvmStart(JLI_Launch_t,QuartzArgs *);
int quartzJvmReenter(int,const char **);
