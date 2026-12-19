#import "QuartzLog.h"
#include "QuartzFiles.h"
#include "QuartzTarget.h"

// Read-only inventory of Quartz's canonical vanilla layout. No account or save data.
static long long fileSize(NSString *path) {
    return quartzFileBytes(path.fileSystemRepresentation);
}

static NSDictionary *readJSON(NSString *path) {
    long long size=fileSize(path);
    if(size<=0 || size>8*1024*1024) return nil;
    NSData *data=[NSData dataWithContentsOfFile:path];
    id value=data ? [NSJSONSerialization JSONObjectWithData:data options:0 error:nil] : nil;
    return [value isKindOfClass:NSDictionary.class] ? value : nil;
}

static NSDictionary *dict(id value) {
    return [value isKindOfClass:NSDictionary.class] ? value : nil;
}

static BOOL validSize(long long bytes,id expected) {
    return quartzFileMatches(bytes,[expected isKindOfClass:NSNumber.class] ? [expected longLongValue] : -1);
}

// Report local metadata only. No account fields, arguments or absolute paths.
static void reportInventory(NSString *mc, NSString *game, unsigned required,
                            NSDictionary *version, NSString *index, long long bytes) {
    NSString *docs=[mc.stringByDeletingLastPathComponent stringByDeletingLastPathComponent];
    NSString *destination=[docs stringByAppendingPathComponent:@"quartz-dependencies.log"];
    NSMutableString *r=[NSMutableString stringWithFormat:
        @"Quartz Q12J | target=%@ java_required=%u metadata_java=%@ index=%@\n"
         "CLIENT bytes=%lld expected=%@\n",game,required,dict(version[@"javaVersion"])[@"majorVersion"],
         index,bytes,dict(dict(version[@"downloads"])[@"client"])[@"size"]];
    NSString *libs=[mc stringByAppendingPathComponent:@"libraries"];
    NSArray *entries=version[@"libraries"];
    if(![entries isKindOfClass:NSArray.class]) entries=@[];
    unsigned failures=0;
    for(id item in entries) {
        NSDictionary *lib=dict(item), *a=dict(dict(lib[@"downloads"])[@"artifact"]);
        NSString *rel=a[@"path"];
        const char *name=[rel isKindOfClass:NSString.class]?rel.UTF8String:NULL;
        enum QuartzLibrary kind=quartzLibraryKind(name,lib[@"rules"] || lib[@"natives"]);
        if(kind==QuartzInvalid) { [r appendString:@"UNKNOWN invalid artifact path\n"]; continue; }
        if(kind!=QuartzPortable) {
            [r appendFormat:@"%@ %@\n",kind==QuartzDesktop?@"PLATFORM_REPLACED":@"RULE_FILTERED",rel.lastPathComponent];
            continue;
        }
        long long size=fileSize([libs stringByAppendingPathComponent:rel]);
        BOOL ok=validSize(size,a[@"size"]);
        if(!ok) failures++;
        [r appendFormat:@"%@ %@ bytes=%lld expected=%@ declared_sha1=%@\n",
            ok?@"SIZE_OK":@"REQUIRED_MISMATCH",rel.lastPathComponent,size,a[@"size"],a[@"sha1"]];
    }
    NSString *assets=[mc stringByAppendingPathComponent:@"assets"];
    NSDictionary *objects=dict(readJSON([assets stringByAppendingPathComponent:
        [NSString stringWithFormat:@"indexes/%@.json",index]])[@"objects"]);
    unsigned invalid=0;
    for(NSString *key in objects) {
        @autoreleasepool {
            NSDictionary *obj=dict(objects[key]);
            NSString *hash=obj[@"hash"];
            if(![hash isKindOfClass:NSString.class] || !quartzAssetHash(hash.UTF8String)) { invalid++; continue; }
            NSString *path=[assets stringByAppendingPathComponent:[NSString stringWithFormat:
                @"objects/%@/%@",[hash substringToIndex:2],hash]];
            long long size=fileSize(path);
            if(!validSize(size,obj[@"size"])) {
                if(++invalid<=128) [r appendFormat:@"ASSET_MISMATCH %@ hash=%@ bytes=%lld expected=%@\n",
                    key,hash,size,obj[@"size"]];
            }
        }
    }
    [r appendFormat:@"INVENTORY artifacts=%lu portable_errors=%u index=%@ objects=%lu object_errors=%u\n",
        (unsigned long)entries.count,failures,objects?@"parsed":@"unavailable",(unsigned long)objects.count,invalid];
    NSString *frameworks=NSBundle.mainBundle.privateFrameworksPath;
    for(NSString *sub in @[@"",@"lwjgl341"]) {
        NSString *dir=[frameworks stringByAppendingPathComponent:sub];
        for(NSString *entry in [NSFileManager.defaultManager contentsOfDirectoryAtPath:dir error:nil]) {
            NSString *file=entry;
            if([entry hasSuffix:@".framework"]) file=[entry stringByAppendingPathComponent:entry.stringByDeletingPathExtension];
            else if(![entry hasSuffix:@".dylib"]) continue;
            [r appendFormat:@"BUNDLED %@ bytes=%lld\n",[sub stringByAppendingPathComponent:file],
                fileSize([dir stringByAppendingPathComponent:file])];
        }
    }
    BOOL saved=[r writeToFile:destination atomically:YES encoding:NSUTF8StringEncoding error:nil];
    quartz_probe_event([NSString stringWithFormat:@"Q12J DEPENDENCIES report=%d library_errors=%u asset_errors=%u",saved,failures,invalid]);
}

NSArray<NSString *> *quartzInspectGame(NSString *mc,NSString *gameVersion,unsigned required,NSString **firstMissing) {
    NSString *base=[mc stringByAppendingPathComponent:[NSString stringWithFormat:@"versions/%@/%@",gameVersion,gameVersion]];
    NSString *metadata=[base stringByAppendingPathExtension:@"json"];
    NSDictionary *version=readJSON(metadata);
    long long bytes=fileSize([base stringByAppendingPathExtension:@"jar"]);
    NSDictionary *client=dict(dict(version[@"downloads"])[@"client"]);
    QuartzTarget target=quartzTarget(required);
    if(!target.assetIndex) return @[];
    NSString *index=[NSString stringWithUTF8String:target.assetIndex];
    reportInventory(mc,gameVersion,required,version,index,bytes);
    BOOL vanilla=[version[@"id"] isEqual:gameVersion] &&
        [dict(version[@"assetIndex"])[@"id"] isEqual:index] &&
        [dict(version[@"javaVersion"])[@"majorVersion"] isEqual:@(required)] &&
        !version[@"inheritsFrom"] &&
        [version[@"mainClass"] isEqual:@"net.minecraft.client.main.Main"];
    quartz_probe_event([NSString stringWithFormat:
        @"Q12J GAME version_json=%@ vanilla=%d client_bytes=%lld size_match=%d",
        version ? @"parsed" : (fileSize(metadata)<0 ? @"missing" : @"invalid"),
        vanilla,bytes,validSize(bytes,client[@"size"])]);
    if(firstMissing && (!vanilla || !validSize(bytes,client[@"size"]))) *firstMissing=gameVersion;
    if(!vanilla) return @[];
    NSString *assetPath=[mc stringByAppendingPathComponent:[NSString stringWithFormat:@"assets/indexes/%@.json",index]];
    BOOL assets=fileSize(assetPath)>0;
    quartz_probe_event([NSString stringWithFormat:@"Q12J TARGET version=%@ java=%u assets=%@ index_present=%d",gameVersion,required,index,assets]);
    if(!assets && firstMissing) *firstMissing=assetPath.lastPathComponent;
    NSMutableOrderedSet<NSString *> *portable=[NSMutableOrderedSet orderedSet];

    // Separate platform-specific artifacts and desktop LWJGL from portable libraries.
    int present=0,missing=0,lwjgl=0,conditional=0,unknown=0;
    NSString *libs=[mc stringByAppendingPathComponent:@"libraries"];
    NSArray *entries=version[@"libraries"];
    if(![entries isKindOfClass:NSArray.class]) entries=nil;
    for(id item in entries) {
        NSDictionary *lib=dict(item);
        NSDictionary *artifact=dict(dict(lib[@"downloads"])[@"artifact"]);
        NSString *relative=artifact[@"path"];
        const char *name=[relative isKindOfClass:NSString.class] ? relative.UTF8String : NULL;
        switch(quartzLibraryKind(name,lib[@"rules"] || lib[@"natives"])) {
            case QuartzInvalid: unknown++; continue;
            case QuartzDesktop: lwjgl++; continue;
            case QuartzConditional: conditional++; continue;
            case QuartzPortable: break;
        }
        NSString *path=[libs stringByAppendingPathComponent:relative];
        if(validSize(fileSize(path),artifact[@"size"])) {
            present++;
            if([relative.pathExtension isEqual:@"jar"] && portable.count<512)
                [portable addObject:path];
        }
        else {
            missing++;
            if(firstMissing && !*firstMissing) *firstMissing=relative.lastPathComponent;
            if(missing<=8) quartz_probe_event([NSString stringWithFormat:
                @"Q12J LIB_MISMATCH file=%@ expected=%@ actual=%lld",
                relative.lastPathComponent,artifact[@"size"],fileSize(path)]);
        }
    }
    quartz_probe_event([NSString stringWithFormat:
        @"Q12J LIBRARIES present=%d missing_or_wrong_size=%d lwjgl=%d conditional=%d unknown=%d",
        present,missing,lwjgl,conditional,unknown]);

    // The shared Quartz launch_flow already checked and repaired the asset index.
    return portable.array;
}
