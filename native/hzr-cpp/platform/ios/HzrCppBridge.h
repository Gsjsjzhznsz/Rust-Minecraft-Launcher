#import <Foundation/Foundation.h>

NS_ASSUME_NONNULL_BEGIN

@interface QuartzHzrCppBridge : NSObject

+ (NSString *)version;

+ (BOOL)assembleBundleAtPath:(NSString *)bundlePath
                   clientJar:(NSString *)clientJarPath
                  assetIndex:(NSString *)assetIndexPath
                  objectsDir:(NSString *)objectsDirPath
                      outDir:(NSString *)outDirPath
                       error:(NSError * _Nullable * _Nullable)error;

+ (BOOL)verifyResourceTreeAtPath:(NSString *)outDirPath
                           error:(NSError * _Nullable * _Nullable)error;

+ (BOOL)writeSunriseManifestsAtPath:(NSString *)outDirPath
                   minecraftVersion:(NSString *)minecraftVersion
                              error:(NSError * _Nullable * _Nullable)error;

@end

NS_ASSUME_NONNULL_END
