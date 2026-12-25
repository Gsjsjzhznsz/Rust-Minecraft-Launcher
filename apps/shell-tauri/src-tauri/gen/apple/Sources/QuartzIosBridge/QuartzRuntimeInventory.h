#pragma once
typedef enum { QRReady, QRIncomplete, QRVersion, QRPlatform, QRSignature } QuartzRuntimeStatus;
typedef void (*QuartzRuntimeVisitor)(void *,const char *,unsigned,QuartzRuntimeStatus);
int quartzListRuntimes(const char *documents,void (*report)(const char *),QuartzRuntimeVisitor visit,void *context);
int quartzScanRuntimes(const char *documents,void (*report)(const char *));
void quartzProbeVmLibrary(const char *path,void (*report)(const char *));
unsigned quartzJavaVersion(const char *documents,const char *name);
