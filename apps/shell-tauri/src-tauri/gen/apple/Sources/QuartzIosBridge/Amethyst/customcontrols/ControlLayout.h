// Amethyst-iOS f98c413, GPL-3.0. Adapted for Quartz iOS. See ios/Amethyst-COPYING.
#import <UIKit/UIKit.h>



@interface ControlLayout : UIView

@property(nonatomic) NSMutableDictionary *layoutDictionary;

- (void)loadControlLayout:(NSMutableDictionary *)layoutDictionary;
- (void)loadControlFile:(NSString *)path;
- (void)removeAllButtons;
- (BOOL)hideViewFromCapture:(BOOL)hide;


@end
