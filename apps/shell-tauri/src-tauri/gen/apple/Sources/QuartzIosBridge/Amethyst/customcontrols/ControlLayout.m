// Amethyst-iOS f98c413, GPL-3.0. Adapted for Quartz iOS. See ios/Amethyst-COPYING.
#import "../QuartzAdapter.h"
#import "ControlButton.h"
#import "ControlLayout.h"
#import "ControlSubButton.h"
#import "CustomControlsUtils.h"

// Amethyst ControlLayout f98c413. Optional Core Animation API, game overlay only.
@interface CALayer (QuartzCaptureMask)
@property(nonatomic,assign) NSUInteger disableUpdateMask;
@end

@interface ControlLayout ()
@end

@implementation ControlLayout

- (BOOL)hideViewFromCapture:(BOOL)hide {
    CALayer *layer=self.layer;
    if (![layer respondsToSelector:@selector(disableUpdateMask)] ||
        ![layer respondsToSelector:@selector(setDisableUpdateMask:)]) return NO;
    const NSUInteger mask=(1u<<1)|(1u<<4);
    NSUInteger old=layer.disableUpdateMask;
    layer.disableUpdateMask=hide ? old|mask : old&~mask;
    return (layer.disableUpdateMask & mask)==(hide ? mask : 0);
}


- (void)loadControlLayout:(NSMutableDictionary *)layoutDictionary {
    self.layoutDictionary = layoutDictionary;

    CGFloat currentScale = [self.layoutDictionary[@"scaledAt"] floatValue];
    CGFloat savedScale = getPrefFloat(@"control.button_scale");
    loadControlObject(self, self.layoutDictionary);

    self.layoutDictionary[@"scaledAt"] = @(savedScale);
}

- (void)loadControlFile:(NSString *)name {
    [self removeAllButtons];

    NSString *path = [qcDirectory() stringByAppendingPathComponent:name.lastPathComponent];
    NSData *data = [NSData dataWithContentsOfFile:path];
    id map = data ? [NSJSONSerialization JSONObjectWithData:data options:NSJSONReadingMutableContainers error:nil] : nil;
    @try {
        if ([map isKindOfClass:NSMutableDictionary.class] && [map[@"mControlDataList"] isKindOfClass:NSArray.class])
            [self loadControlLayout:map];
        if (!self.subviews.count) [NSException raise:@"ControlLayout" format:@"No usable controls"];
    } @catch (NSException *exception) {
        qcError(@"Layout rejected",exception.reason);
        [self removeAllButtons];
        [self loadControlLayout:qcDefaultLayout()];
    }

}

- (void)removeAllButtons {
    [self.subviews makeObjectsPerformSelector:@selector(removeFromSuperview)];
    [self.layoutDictionary removeAllObjects];
}

- (BOOL)canBecomeFirstResponder {
    return YES;
}

- (UIView *)hitTest:(CGPoint)point withEvent:(UIEvent *)event {
    UIView *result = [super hitTest:point withEvent:event];
    if (result == self && !isControlModifiable) {
        return nil;
    }
    return result;
}

- (void)setFrame:(CGRect)frame {
    [super setFrame:frame];

    for (UIView *view in self.subviews) {
        if (![view isKindOfClass:ControlButton.class]) {
            continue;
        }
        [(ControlButton *)view update];
    }

    CGFloat savedScale = getPrefFloat(@"control.button_scale");
    self.layoutDictionary[@"scaledAt"] = @(savedScale);
}

@end
