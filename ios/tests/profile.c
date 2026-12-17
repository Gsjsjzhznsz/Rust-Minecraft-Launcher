#include "../q5/QuartzProfile.h"
#include <assert.h>
#include <stdio.h>

int main(void) {
    const char *id="1234567890abcdef1234567890abcdef";
    const char *sample="synthetic-session-for-unit-test";
    QuartzProfile p;
    assert(!quartzTakeProfile(&p));
    assert(!quartzInstallProfile(NULL,NULL,NULL,0));
    assert(!quartzInstallProfile("Test",id,"0",0));
    assert(!quartzInstallProfile("Test","missing-id",sample,0));
    assert(!quartzInstallProfile("Test",id,"synthetic-session\nline",0));
    assert(!quartzInstallProfile("TooLongForAUsername",id,sample,0));
    assert(quartzInstallProfile("Test_01",id,sample,0));
    assert(quartzTakeProfile(&p));
    assert(!strcmp(p.name,"Test_01") && !strcmp(p.uuid,id) && !strcmp(p.token,sample));
    quartzWipe(&p);
    for(size_t i=0;i<sizeof p;i++) assert(!((unsigned char *)&p)[i]);
    assert(!quartzTakeProfile(&p));
    assert(quartzInstallProfile("Test",id,sample,0));
    assert(!quartzInstallProfile(NULL,NULL,NULL,0));
    assert(!quartzTakeProfile(&p));
    assert(quartzInstallProfile("LocalPlayer",id,"0",1));
    assert(quartzTakeProfile(&p) && p.offline && !strcmp(p.token,"0"));
    assert(!quartzInstallProfile("LocalPlayer",id,sample,1));
    assert(quartzInstallProfile("Online",id,sample,0));
    assert(quartzTakeProfile(&p) && !p.offline && !strcmp(p.token,sample));
    puts("Profile handoff OK");
}
