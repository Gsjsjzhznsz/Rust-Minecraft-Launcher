#import "QuartzLog.h"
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

NSArray<NSString *> *quartzInspectGame(NSString *mc,NSString **firstMissing) {
    NSString *base=[mc stringByAppendingPathComponent:@"versions/1.20.1/1.20.1"];
    NSString *metadata=[base stringByAppendingPathExtension:@"json"];
    NSDictionary *version=readJSON(metadata);
    long long bytes=fileSize([base stringByAppendingPathExtension:@"jar"]);
    NSDictionary *client=dict(dict(version[@"downloads"])[@"client"]);
    BOOL vanilla=[version[@"id"] isEqual:@"1.20.1"] &&
        [version[@"mainClass"] isEqual:@"net.minecraft.client.main.Main"];
    quartz_probe_event([NSString stringWithFormat:
        @"Q11B GAME version_json=%@ vanilla=%d client_bytes=%lld size_match=%d",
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
                @"Q11B LIB_MISMATCH file=%@ expected=%@ actual=%lld",
                relative.lastPathComponent,artifact[@"size"],fileSize(path)]);
        }
    }
    quartz_probe_event([NSString stringWithFormat:
        @"Q11B LIBRARIES present=%d missing_or_wrong_size=%d lwjgl=%d conditional=%d unknown=%d",
        present,missing,lwjgl,conditional,unknown]);

    // The shared Quartz launch_flow already checked and repaired the asset index.
    return portable.array;
}
