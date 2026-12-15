#import "QuartzRuntimeProbe.h"
#include "QuartzFiles.h"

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

static NSArray<NSString *> *inspect(NSString *mc,NSString **firstMissing) {
    NSString *base=[mc stringByAppendingPathComponent:@"versions/1.20.1/1.20.1"];
    NSString *metadata=[base stringByAppendingPathExtension:@"json"];
    NSDictionary *version=readJSON(metadata);
    long long bytes=fileSize([base stringByAppendingPathExtension:@"jar"]);
    NSDictionary *client=dict(dict(version[@"downloads"])[@"client"]);
    BOOL vanilla=[version[@"id"] isEqual:@"1.20.1"] &&
        [version[@"mainClass"] isEqual:@"net.minecraft.client.main.Main"];
    quartz_probe_event([NSString stringWithFormat:
        @"Q7G GAME version_json=%@ vanilla=%d client_bytes=%lld size_match=%d",
        version ? @"parsed" : (fileSize(metadata)<0 ? @"missing" : @"invalid"),
        vanilla,bytes,validSize(bytes,client[@"size"])]);
    if(firstMissing && (!vanilla || !validSize(bytes,client[@"size"]))) *firstMissing=@"1.20.1";
    if(!vanilla) return @[];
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
                @"Q7G LIB_MISMATCH file=%@ expected=%@ actual=%lld",
                relative.lastPathComponent,artifact[@"size"],fileSize(path)]);
        }
    }
    quartz_probe_event([NSString stringWithFormat:
        @"Q7G LIBRARIES present=%d missing_or_wrong_size=%d lwjgl=%d conditional=%d unknown=%d",
        present,missing,lwjgl,conditional,unknown]);

    if(firstMissing) return portable.array;
    NSString *indexID=dict(version[@"assetIndex"])[@"id"];
    if(![indexID isKindOfClass:NSString.class] || !quartzAssetIndex(indexID.UTF8String)) {
        quartz_probe_event(@"Q7G ASSETS invalid_index_id");
        return portable.array;
    }
    NSString *index=[mc stringByAppendingPathComponent:
        [NSString stringWithFormat:@"assets/indexes/%@.json",indexID]];
    NSDictionary *objects=dict(readJSON(index)[@"objects"]);
    int checked=0,missingAssets=0;
    for(id key in objects) {
        @autoreleasepool {
            NSDictionary *object=dict(objects[key]);
            NSString *hash=object[@"hash"];
            checked++;
            if(![hash isKindOfClass:NSString.class] || hash.length!=40 || !quartzAssetHash(hash.UTF8String)) { missingAssets++; continue; }
            NSString *path=[mc stringByAppendingPathComponent:
                [NSString stringWithFormat:@"assets/objects/%@/%@",[hash substringToIndex:2],hash]];
            if(!validSize(fileSize(path),object[@"size"])) missingAssets++;
        }
    }
    quartz_probe_event([NSString stringWithFormat:
        @"Q7G ASSETS index=%@ parsed=%d checked=%d missing_or_wrong_size=%d",
        indexID,objects!=nil,checked,missingAssets]);
    return portable.array;
}

NSArray<NSString *> *quartzInspectGame(NSString *mc) { return inspect(mc,NULL); }
NSString *quartzMissingLibrary(NSString *mc) {
    NSString *missing=nil;
    inspect(mc,&missing);
    return missing;
}
