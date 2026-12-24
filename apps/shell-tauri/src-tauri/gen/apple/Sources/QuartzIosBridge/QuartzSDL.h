#pragma once
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <dlfcn.h>
#include <string.h>
#include "QuartzLog.h"

// SDL 3.4 public event ABI. Keep the library loaded for LWJGL and only
// acquire the event subsystem here. UIKit/ANGLE still own the GLFW window.
typedef union { uint32_t type; uint64_t align[16]; } QuartzSDLEvent;
_Static_assert(sizeof(QuartzSDLEvent)==128,"SDL3 event size");
static inline void quartzSDLCheck(const char *path) {
    static void *lib;
    if(!path || lib) return;
    lib=dlopen(path,RTLD_NOW|RTLD_LOCAL);
    if(!lib) {
        const char *why=dlerror();
        quartzRenderLog(why?why:"Q14B SDL3 load failed");
        return;
    }
#define SDL_API(ret,name,...) ret (*name)(__VA_ARGS__)= (void *)dlsym(lib,#name); \
    if(!name){ quartzRenderLog("Q14B SDL3 missing " #name); return; }
    SDL_API(int,SDL_GetVersion,void)
    SDL_API(int,SDL_GetNumVideoDrivers,void)
    SDL_API(const char *,SDL_GetVideoDriver,int)
    SDL_API(void,SDL_SetMainReady,void)
    SDL_API(bool,SDL_InitSubSystem,uint32_t)
    SDL_API(void,SDL_QuitSubSystem,uint32_t)
    SDL_API(uint32_t,SDL_RegisterEvents,int)
    SDL_API(bool,SDL_PushEvent,QuartzSDLEvent *)
    SDL_API(int,SDL_PeepEvents,QuartzSDLEvent *,int,int,uint32_t,uint32_t)
    SDL_API(const char *,SDL_GetError,void)
#undef SDL_API
    int version=SDL_GetVersion(),uikit=0;
    if(version/1000000!=3){quartzRenderLog("Q14B SDL3 incompatible ABI");return;}
    for(int i=0,n=SDL_GetNumVideoDrivers();i<n;i++) {
        const char *driver=SDL_GetVideoDriver(i);
        if(driver && !strcmp(driver,"uikit")) uikit=1;
    }
    SDL_SetMainReady();
    const uint32_t events=0x4000;
    if(!SDL_InitSubSystem(events)){
        quartzRenderLog("Q14B SDL3 event init failed");
        quartzRenderLog(SDL_GetError());
        return;
    }
    // Only consume our reserved event. Never pump or drain UIKit input.
    uint32_t type=SDL_RegisterEvents(1);
    QuartzSDLEvent out={.type=type},in={0};
    int ok=type>=0x8000 && type<0xffff && SDL_PushEvent(&out) &&
        SDL_PeepEvents(&in,1,2,type,type)==1 && in.type==type;
    char line[160];
    snprintf(line,sizeof line,"Q14B SDL3 version=%d uikit=%d event_roundtrip=%d",version,uikit,ok);
    quartzRenderLog(line);
    if(!ok) quartzRenderLog(SDL_GetError());
    SDL_QuitSubSystem(events);
}
