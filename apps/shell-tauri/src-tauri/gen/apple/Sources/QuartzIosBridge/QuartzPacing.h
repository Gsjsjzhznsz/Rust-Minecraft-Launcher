#pragma once
void quartzSetInactive(int inactive);
void quartzWatchFrame(int mainResponsive);
void quartzConfigureUploads(const char *version);
void quartzPerfOpen(const char *docs,const char *version,unsigned java);
void quartzPerfOption(const char *line);
void quartzConfigureZink(const char *version);

// Stable values shared with the iOS settings picker. Snapshot before JLI.
enum { QuartzANGLE, QuartzZink, QuartzMG };
int quartzSelectForLaunch(void);
int quartzLaunchRenderer(void);
static inline const char *quartzGLLibrary(int backend) {
    if(backend==QuartzMG) return "libmobileglues.dylib";
    if(backend==QuartzZink) return "libOSMesa.8.dylib";
    return "libGLESv2.framework/libGLESv2";
}
