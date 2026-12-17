#include "../q5/QuartzProfile.h"
#include <assert.h>
#include <stdio.h>

int main(void) {
    const char *id="1234567890abcdef1234567890abcdef";
    const char *sample="synthetic-session-for-unit-test";
    QuartzProfile p;
    assert(!quartzTakeProfile(&p));
    assert(!quartzInstallProfile(NULL,NULL,NULL));
    assert(!quartzInstallProfile("Test",id,"0"));
    assert(!quartzInstallProfile("Test","missing-id",sample));
    assert(!quartzInstallProfile("Test",id,"synthetic-session\nline"));
    assert(!quartzInstallProfile("TooLongForAUsername",id,sample));
    assert(quartzInstallProfile("Test_01",id,sample));
    assert(quartzTakeProfile(&p));
    assert(!strcmp(p.name,"Test_01") && !strcmp(p.uuid,id) && !strcmp(p.token,sample));
    quartzWipe(&p);
    for(size_t i=0;i<sizeof p;i++) assert(!((unsigned char *)&p)[i]);
    assert(!quartzTakeProfile(&p));
    assert(quartzInstallProfile("Test",id,sample));
    assert(!quartzInstallProfile(NULL,NULL,NULL));
    assert(!quartzTakeProfile(&p));
    puts("Profile handoff OK");
}
