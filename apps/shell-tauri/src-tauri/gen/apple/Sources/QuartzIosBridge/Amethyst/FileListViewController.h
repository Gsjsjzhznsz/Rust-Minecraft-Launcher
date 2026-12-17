// Amethyst-iOS f98c413, GPL-3.0. Adapted for Quartz iOS. See ios/Amethyst-COPYING.
#import <UIKit/UIKit.h>

@interface FileListViewController : UITableViewController

@property NSString* listPath;
@property (nonatomic, copy) void (^whenDelete)(NSString* name);
@property(nonatomic, copy) void (^whenItemSelected)(NSString* name);

@end
