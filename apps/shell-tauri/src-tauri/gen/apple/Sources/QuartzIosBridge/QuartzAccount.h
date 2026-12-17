#pragma once
#import <Foundation/Foundation.h>

// Do not forward the bearer token to another host or follow login redirects.
@interface QuartzProfileTransport : NSObject <NSURLSessionTaskDelegate>
@end
@implementation QuartzProfileTransport
- (void)URLSession:(NSURLSession *)session task:(NSURLSessionTask *)task
 willPerformHTTPRedirection:(NSHTTPURLResponse *)response newRequest:(NSURLRequest *)request
 completionHandler:(void (^)(NSURLRequest *))completionHandler {
    completionHandler(nil);
}
@end

static NSDictionary *quartzJSONMap(NSData *data) {
    if(!data.length || data.length>4194304) return nil;
    id obj=[NSJSONSerialization JSONObjectWithData:data options:0 error:nil];
    return [obj isKindOfClass:NSDictionary.class]?obj:nil;
}

// Called on the launch worker before claiming the JVM. Return only a verified
// Java profile and its Minecraft session token, never a Microsoft refresh token.
static NSArray<NSString *> *quartzVerifyAccount(NSString *path,NSString **reason) {
    *reason=@"请在 Quartz 账号页登录并选中拥有 Minecraft Java 版的微软账号，然后重新打开启动器。";
    NSDictionary *store=quartzJSONMap([NSData dataWithContentsOfFile:path]);
    NSString *selected=store[@"selected"];
    if(![selected isKindOfClass:NSString.class] || !selected.length ||
       ![store[@"accounts"] isKindOfClass:NSArray.class]) return nil;
    NSString *token=nil;
    for(NSDictionary *row in store[@"accounts"]) {
        if(![row isKindOfClass:NSDictionary.class] || ![selected isEqual:row[@"uuid"]] ||
           ![row[@"kind"] isEqual:@"microsoft"]) continue;
        token=row[@"accessToken"];
        break;
    }
    if(![token isKindOfClass:NSString.class] || token.length<16 || token.length>16384) return nil;
    for(NSUInteger i=0;i<token.length;i++){
        unichar c=[token characterAtIndex:i];
        if(c<33 || c>126) return nil;
    }
    NSURL *url=[NSURL URLWithString:@"https://api.minecraftservices.com/minecraft/profile"];
    NSMutableURLRequest *req=[NSMutableURLRequest requestWithURL:url];
    [req setValue:[@"Bearer " stringByAppendingString:token] forHTTPHeaderField:@"Authorization"];
    NSURLSessionConfiguration *config=NSURLSessionConfiguration.ephemeralSessionConfiguration;
    config.URLCache=nil;
    config.HTTPCookieStorage=nil;
    config.timeoutIntervalForResource=12;
    NSURLSession *session=[NSURLSession sessionWithConfiguration:config
        delegate:[QuartzProfileTransport new] delegateQueue:nil];
    dispatch_semaphore_t done=dispatch_semaphore_create(0);
    __block NSInteger status=0;
    __block NSDictionary *profile=nil;
    NSURLSessionDataTask *task=[session dataTaskWithRequest:req completionHandler:
        ^(NSData *data,NSURLResponse *response,NSError *error){
            if(!error && [response isKindOfClass:NSHTTPURLResponse.class]){
                status=((NSHTTPURLResponse *)response).statusCode;
                if(status==200) profile=quartzJSONMap(data);
            }
            dispatch_semaphore_signal(done);
        }];
    [task resume];
    long timeout=dispatch_semaphore_wait(done,dispatch_time(DISPATCH_TIME_NOW,14*NSEC_PER_SEC));
    [session invalidateAndCancel];
    *reason=@"无法连接 Minecraft 档案服务，请检查网络后重试。";
    if(timeout) return nil;
    quartz_probe_event([NSString stringWithFormat:@"Q9B PROFILE status=%ld",(long)status]);
    if(status==401 || status==403) *reason=@"登录已失效或没有访问权限，请在 Quartz 重新登录微软账号。";
    if(status==404) *reason=@"该账号没有 Java 版档案，请检查游戏所有权和档案设置。";
    if(status==429) *reason=@"档案验证请求过于频繁，请稍后重试。";
    if(status!=200) return nil;
    *reason=@"Java 版档案与已选账号不匹配，请重新登录。";
    NSString *uuid=profile[@"id"], *name=profile[@"name"];
    if(![uuid isKindOfClass:NSString.class] || ![name isKindOfClass:NSString.class] ||
       ![uuid.lowercaseString isEqual:[selected.lowercaseString stringByReplacingOccurrencesOfString:@"-" withString:@""]]) return nil;
    return @[name,uuid,token];
}
