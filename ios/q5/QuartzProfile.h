#pragma once
#include <pthread.h>
#include <string.h>

// Single-use handoff from the selected Quartz account to the game entry point.
// No credentials in JLI arguments, environment, JVM properties or launch JSON.
typedef struct {
    int offline;
    char name[17], uuid[33], token[16385];
} QuartzProfile;

static pthread_mutex_t profileLock=PTHREAD_MUTEX_INITIALIZER;
static QuartzProfile pendingProfile;

static void quartzWipe(QuartzProfile *p) {
    volatile unsigned char *bytes=(volatile unsigned char *)p;
    for(size_t i=0;i<sizeof *p;i++) bytes[i]=0;
}

__attribute__((visibility("default")))
int quartzInstallProfile(const char *name,const char *uuid,const char *token,int offline) {
    pthread_mutex_lock(&profileLock);
    quartzWipe(&pendingProfile);
    int ok=0;
    if(name && uuid && token && *name && strlen(name)<sizeof pendingProfile.name &&
       strspn(name,"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789_")==strlen(name) &&
       strlen(uuid)==32 && strspn(uuid,"0123456789abcdefABCDEF")==32 &&
       (offline ? !strcmp(token,"0") : (*token && strcmp(token,"0"))) && strlen(token)<sizeof pendingProfile.token) {
        ok=1;
        for(const unsigned char *s=(const unsigned char *)token;*s;s++)
            if(*s<33 || *s>126) { ok=0; break; }
        if(ok) {
            pendingProfile.offline=offline;
            strcpy(pendingProfile.name,name);
            strcpy(pendingProfile.uuid,uuid);
            strcpy(pendingProfile.token,token);
        }
    }
    pthread_mutex_unlock(&profileLock);
    return ok;
}

static int quartzTakeProfile(QuartzProfile *profile) {
    pthread_mutex_lock(&profileLock);
    *profile=pendingProfile;
    quartzWipe(&pendingProfile);
    pthread_mutex_unlock(&profileLock);
    return profile->name[0]!=0;
}
