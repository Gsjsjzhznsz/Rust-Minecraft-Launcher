#import <UIKit/UIKit.h>

extern void quartz_ios_resume_game_from_launcher(void);

static NSString *const kQuartzGameActivityType = @"com.quartz.launcher.game";

@interface QuartzSceneDelegate : UIResponder <UIWindowSceneDelegate>
@property (nonatomic, strong) UIWindow *window;
@end

@implementation QuartzSceneDelegate

- (void)attachPrimaryWindowToScene:(UIWindowScene *)windowScene attempt:(int)attempt {
    if (!windowScene) return;
    #pragma clang diagnostic push
    #pragma clang diagnostic ignored "-Wdeprecated-declarations"
    NSArray<UIWindow *> *allWindows = [UIApplication sharedApplication].windows;
    #pragma clang diagnostic pop
    UIWindow *found = nil;
    for (UIWindow *w in allWindows) {
        if (w.tag == 0x51474D57) continue; // skip dedicated game window
        if (w.rootViewController != nil) {
            found = w;
            break;
        }
    }
    if (found) {
        if (found.windowScene != windowScene) {
            found.windowScene = windowScene;
        }
        self.window = found;
        [found makeKeyAndVisible];
        return;
    }
    if (attempt < 30) {
        __weak QuartzSceneDelegate *weakSelf = self;
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(50 * NSEC_PER_MSEC)), dispatch_get_main_queue(), ^{
            [weakSelf attachPrimaryWindowToScene:windowScene attempt:attempt + 1];
        });
    }
}

- (void)scene:(UIScene *)scene willConnectToSession:(UISceneSession *)session options:(UISceneConnectionOptions *)connectionOptions {
    (void)session;
    if (![scene isKindOfClass:[UIWindowScene class]]) return;
    UIWindowScene *windowScene = (UIWindowScene *)scene;

    BOOL isGameScene = NO;
    for (NSUserActivity *act in connectionOptions.userActivities) {
        if ([act.activityType isEqualToString:kQuartzGameActivityType]) {
            isGameScene = YES;
            break;
        }
    }

    if (isGameScene) {
        UIWindow *gameWin = [[UIWindow alloc] initWithWindowScene:windowScene];
        gameWin.tag = 0x51474D57; // "QGMW"
        gameWin.backgroundColor = [UIColor blackColor];
        UIViewController *vc = [[UIViewController alloc] init];
        vc.view.backgroundColor = [UIColor blackColor];
        gameWin.rootViewController = vc;
        self.window = gameWin;
        [gameWin makeKeyAndVisible];
        quartz_ios_resume_game_from_launcher();
        return;
    }

    [self attachPrimaryWindowToScene:windowScene attempt:0];
}

@end
