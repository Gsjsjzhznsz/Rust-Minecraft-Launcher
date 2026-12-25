#pragma once
#include "QuartzMetalFetch.h"

static NSString *qMetalSource(NSString *source) {
    if (![source containsString:@"ANGLE_texelFetch("]) return source;
    const char *bytes=source.UTF8String;
    const char *point=qFetchInsertion(bytes);
    if (!point) return source;
    NSString *prefix=[[NSString alloc] initWithBytes:bytes length:point-bytes encoding:NSUTF8StringEncoding];
    if (!prefix) return source;
    NSMutableString *result=[source mutableCopy];
    [result insertString:@Q_FETCH_MSL atIndex:prefix.length];
    quartzRenderLog("Q14E METAL_FETCH inserted texture_buffer read");
    return result;
}

typedef id<MTLLibrary> (*QNewLibrary)(id,SEL,NSString *,MTLCompileOptions *,NSError **) __attribute__((ns_returns_retained));
typedef void (*QAsyncLibrary)(id,SEL,NSString *,MTLCompileOptions *,MTLNewLibraryCompletionHandler);
static QNewLibrary qOriginalLibrary;
static QAsyncLibrary qOriginalAsync;
static id<MTLLibrary> qCompileLibrary(id device,SEL sel,NSString *src,MTLCompileOptions *opts,NSError **err)
    __attribute__((ns_returns_retained)) {
    return qOriginalLibrary(device,sel,qMetalSource(src),opts,err);
}
static void qCompileAsync(id device,SEL sel,NSString *src,MTLCompileOptions *opts,MTLNewLibraryCompletionHandler done) {
    qOriginalAsync(device,sel,qMetalSource(src),opts,done);
}
// Limit interception to the concrete game device class, including inherited methods.
static void qInstallMetalFetch(id<MTLDevice> device) {
    if (!device) return;
    static dispatch_once_t once;
    dispatch_once(&once,^{
        Class cls=object_getClass(device);
        SEL sync=@selector(newLibraryWithSource:options:error:);
        SEL asyncSel=@selector(newLibraryWithSource:options:completionHandler:);
        Method a=class_getInstanceMethod(cls,sync), b=class_getInstanceMethod(cls,asyncSel);
        if (a) {
            qOriginalLibrary=(QNewLibrary)method_getImplementation(a);
            class_replaceMethod(cls,sync,(IMP)qCompileLibrary,method_getTypeEncoding(a));
        }
        if (b) {
            qOriginalAsync=(QAsyncLibrary)method_getImplementation(b);
            class_replaceMethod(cls,asyncSel,(IMP)qCompileAsync,method_getTypeEncoding(b));
        }
        quartz_probe_event([NSString stringWithFormat:@"Q14E METAL_FETCH device=%@ sync=%d async=%d",NSStringFromClass(cls),!!a,!!b]);
    });
}
