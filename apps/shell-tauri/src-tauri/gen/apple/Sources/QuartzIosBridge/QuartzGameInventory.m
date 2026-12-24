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
static NSArray<NSString *> *reportInventory(NSString *mc, NSString *game, unsigned required,
                            NSDictionary *version, NSString *index, long long bytes, NSString **firstMissing) {
    NSString *docs=[mc.stringByDeletingLastPathComponent stringByDeletingLastPathComponent];
    NSString *destination=[docs stringByAppendingPathComponent:@"quartz-dependencies.log"];
    NSMutableString *r=[NSMutableString stringWithFormat:
        @"Quartz Q14B | target=%@ java_required=%u metadata_java=%@ index=%@\n"
         "CLIENT bytes=%lld expected=%@\n",game,required,dict(version[@"javaVersion"])[@"majorVersion"],
         index,bytes,dict(dict(version[@"downloads"])[@"client"])[@"size"]];
    NSString *libs=[mc stringByAppendingPathComponent:@"libraries"];
    NSArray *entries=version[@"libraries"];
    if(![entries isKindOfClass:NSArray.class]) entries=@[];
    // Report and build the classpath from the same stat and rule evaluation.
    NSMutableOrderedSet<NSString *> *portable=[NSMutableOrderedSet orderedSet];
    unsigned failures=0,present=0,lwjgl=0,conditional=0,unknown=0;
    unsigned jna=0;
    for(id item in entries) {
        NSDictionary *lib=dict(item), *a=dict(dict(lib[@"downloads"])[@"artifact"]);
        NSString *rel=a[@"path"];
        const char *name=[rel isKindOfClass:NSString.class]?rel.UTF8String:NULL;
        enum QuartzLibrary kind=quartzLibraryKind(name,lib[@"rules"] || lib[@"natives"]);
        if(kind==QuartzInvalid) { unknown++; [r appendString:@"UNKNOWN invalid artifact path\n"]; continue; }
        if(kind!=QuartzPortable) {
            if(kind==QuartzDesktop) lwjgl++; else conditional++;
            [r appendFormat:@"%@ %@\n",kind==QuartzDesktop?@"PLATFORM_REPLACED":@"RULE_FILTERED",rel.lastPathComponent];
            continue;
        }
        unsigned part=quartzJnaModule(name);
        if(part) {
            jna|=part;
            [r appendFormat:@"PLATFORM_REPLACED %@ -> JNA 5.13.0 / dispatch 6.1.6\n",rel.lastPathComponent];
            continue;
        }
        NSString *path=[libs stringByAppendingPathComponent:rel];
        long long size=fileSize(path);
        BOOL ok=validSize(size,a[@"size"]);
        if(ok) {
            present++;
            if([rel.pathExtension isEqual:@"jar"] && portable.count<512) [portable addObject:path];
        } else {
            failures++;
            if(firstMissing && !*firstMissing) *firstMissing=rel.lastPathComponent;
            if(failures<=8) quartz_probe_event([NSString stringWithFormat:
                @"Q14B LIB_MISMATCH file=%@ expected=%@ actual=%lld",rel.lastPathComponent,a[@"size"],size]);
        }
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
    if(jna) {
        for(NSString *file in @[@"jna-5.13.0.jar",@"jna-platform-5.13.0.jar"]) {
            NSString *path=[NSBundle.mainBundle.bundlePath stringByAppendingPathComponent:file];
            if(jna==3 && fileSize(path)>0) [portable addObject:path];
            else {
                failures++;
                [r appendFormat:@"JNA_PAIR_INCOMPLETE mask=%u file=%@\n",jna,file];
                if(firstMissing && !*firstMissing) *firstMissing=file;
            }
        }
    }
    NSString *frameworks=NSBundle.mainBundle.privateFrameworksPath;
    for(NSString *sub in @[@"",@"lwjgl341",@"jna613"]) {
        NSString *dir=[frameworks stringByAppendingPathComponent:sub];
        for(NSString *entry in [NSFileManager.defaultManager contentsOfDirectoryAtPath:dir error:nil]) {
            NSString *file=entry;
            if([entry hasSuffix:@".framework"]) file=[entry stringByAppendingPathComponent:entry.stringByDeletingPathExtension];
            else if(![entry hasSuffix:@".dylib"]) continue;
            [r appendFormat:@"BUNDLED %@ bytes=%lld\n",[sub stringByAppendingPathComponent:file],
                fileSize([dir stringByAppendingPathComponent:file])];
        }
    }
    quartz_probe_event([NSString stringWithFormat:
        @"Q14B LIBRARIES present=%u missing_or_wrong_size=%u lwjgl=%u conditional=%u unknown=%u",
        present,failures,lwjgl,conditional,unknown]);
    BOOL saved=[r writeToFile:destination atomically:YES encoding:NSUTF8StringEncoding error:nil];
    quartz_probe_event([NSString stringWithFormat:@"Q14B DEPENDENCIES report=%d library_errors=%u asset_errors=%u",saved,failures,invalid]);
    return portable.array;
}

NSArray<NSString *> *quartzInspectGame(NSString *mc,NSString *gameVersion,unsigned required,NSString **firstMissing,NSString **assetID,NSString **digest) {
    NSString *base=[mc stringByAppendingPathComponent:[NSString stringWithFormat:@"versions/%@/%@",gameVersion,gameVersion]];
    NSString *metadata=[base stringByAppendingPathExtension:@"json"];
    NSDictionary *version=readJSON(metadata);
    long long bytes=fileSize([base stringByAppendingPathExtension:@"jar"]);
    NSDictionary *client=dict(dict(version[@"downloads"])[@"client"]);
    NSString *index=dict(version[@"assetIndex"])[@"id"];
    NSString *sha=client[@"sha1"];
    if(![index isKindOfClass:NSString.class] || !index.length || index.length>12 ||
       strspn(index.UTF8String,"0123456789")!=index.length ||
       ![sha isKindOfClass:NSString.class] || sha.length!=40 ||
       strspn(sha.UTF8String,"0123456789abcdef")!=40) return @[];
    if((required==17 && ![index isEqual:@"5"]) || (required==21 && ![index isEqual:@"29"])) return @[];
    *assetID=index;
    *digest=sha;

    BOOL vanilla=[version[@"id"] isEqual:gameVersion] &&
        [dict(version[@"javaVersion"])[@"majorVersion"] isEqual:@(required)] &&
        !version[@"inheritsFrom"] &&
        [version[@"mainClass"] isEqual:@"net.minecraft.client.main.Main"];
    quartz_probe_event([NSString stringWithFormat:
        @"Q14B GAME version_json=%@ vanilla=%d client_bytes=%lld size_match=%d",
        version ? @"parsed" : (fileSize(metadata)<0 ? @"missing" : @"invalid"),
        vanilla,bytes,validSize(bytes,client[@"size"])]);
    if(firstMissing && (!vanilla || !validSize(bytes,client[@"size"]))) *firstMissing=gameVersion;
    NSArray *selected=reportInventory(mc,gameVersion,required,version,index,bytes,firstMissing);
    if(!vanilla) return @[];
    NSString *assetPath=[mc stringByAppendingPathComponent:[NSString stringWithFormat:@"assets/indexes/%@.json",index]];
    BOOL assets=fileSize(assetPath)>0;
    quartz_probe_event([NSString stringWithFormat:@"Q14B TARGET version=%@ java=%u assets=%@ index_present=%d",gameVersion,required,index,assets]);
    if(!assets && firstMissing) *firstMissing=assetPath.lastPathComponent;
    return selected;
}
