#import "HzrCppBridge.h"
#include "hzr_cpp.h"

static NSError *QuartzHzrMakeError(const char *msg, NSInteger code) {
    NSString *text = (msg && msg[0] != '\0')
        ? [NSString stringWithUTF8String:msg]
        : @"hzr-cpp operation failed";
    return [NSError errorWithDomain:@"com.quartz.launcher.hzr-cpp"
                               code:code
                           userInfo:@{NSLocalizedDescriptionKey: text}];
}

@implementation QuartzHzrCppBridge

+ (NSString *)version {
    return [NSString stringWithUTF8String:hzr_cpp_version()];
}

+ (BOOL)assembleBundleAtPath:(NSString *)bundlePath
                   clientJar:(NSString *)clientJarPath
                  assetIndex:(NSString *)assetIndexPath
                  objectsDir:(NSString *)objectsDirPath
                      outDir:(NSString *)outDirPath
                       error:(NSError * _Nullable * _Nullable)error
{
    hzr_assembled_stats_t stats{};
    char err[1024] = {0};
    int rc = hzr_cpp_assemble_bundle_clean(
        bundlePath.UTF8String,
        clientJarPath.UTF8String,
        assetIndexPath.UTF8String,
        objectsDirPath.UTF8String,
        outDirPath.UTF8String,
        &stats,
        err,
        sizeof(err));
    if (rc != 0) {
        if (error) *error = QuartzHzrMakeError(err, rc);
        return NO;
    }
    return YES;
}

+ (BOOL)verifyResourceTreeAtPath:(NSString *)outDirPath
                           error:(NSError * _Nullable * _Nullable)error
{
    hzr_verified_stats_t verified{};
    char err[1024] = {0};
    int rc = hzr_cpp_verify_resource_tree(outDirPath.UTF8String, &verified, err, sizeof(err));
    if (rc != 0) {
        if (error) *error = QuartzHzrMakeError(err, rc);
        return NO;
    }
    return YES;
}

+ (BOOL)writeSunriseManifestsAtPath:(NSString *)outDirPath
                   minecraftVersion:(NSString *)minecraftVersion
                              error:(NSError * _Nullable * _Nullable)error
{
    char err[1024] = {0};
    int rc = hzr_cpp_write_sunrise_manifests_and_compat(
        outDirPath.UTF8String,
        minecraftVersion.UTF8String,
        err,
        sizeof(err));
    if (rc != 0) {
        if (error) *error = QuartzHzrMakeError(err, rc);
        return NO;
    }
    return YES;
}

@end
