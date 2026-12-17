// Amethyst-iOS f98c413, GPL-3.0. Adapted for Quartz iOS. See ios/Amethyst-COPYING.
#import <UIKit/UIKit.h>
#import "ControlDrawer.h"

@class ControlDrawer;

@interface ControlSubButton : ControlButton {
}

@property(nonatomic, weak) ControlDrawer* parentDrawer;

@end
