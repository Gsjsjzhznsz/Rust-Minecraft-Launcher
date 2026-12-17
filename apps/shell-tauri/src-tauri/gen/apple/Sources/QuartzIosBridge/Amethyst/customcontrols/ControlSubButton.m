// Amethyst-iOS f98c413, GPL-3.0. Adapted for Quartz iOS. See ios/Amethyst-COPYING.
#import "../QuartzAdapter.h"
#import "ControlSubButton.h"
#import "CustomControlsUtils.h"

#define INSERT_VALUE(KEY, VALUE) \
  string = [string stringByReplacingOccurrencesOfString:[NSString stringWithFormat:@"${%@}", @(KEY)] withString:VALUE];

@implementation ControlSubButton

// filterProperties
- (void)preProcessProperties {
    if (self.parentDrawer && ![self.parentDrawer.drawerData[@"orientation"] isEqualToString:@"FREE"]) {
        self.properties[@"width"] = self.parentDrawer.properties[@"width"];
        self.properties[@"height"] = self.parentDrawer.properties[@"height"];
    }
}

- (void)setParentDrawer:(ControlDrawer *)drawer {
    _parentDrawer = drawer;

    // Copy visibility properties
    self.displayInGame = drawer.displayInGame;
    self.displayInMenu = drawer.displayInMenu;

    [self preProcessProperties];
    //NSLog(@"DEBUG: SubButton properties %@", self.properties);
}

@end
