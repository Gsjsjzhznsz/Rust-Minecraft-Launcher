#import <UIKit/UIKit.h>
#import <WebKit/WebKit.h>

extern void quartz_ios_resume_game_from_launcher(void);

static NSString *const kQuartzGameActivityType = @"com.quartz.launcher.game";
static const NSInteger kQuartzGameWindowTag = 0x51474D57; // "QGMW"

/// iOS 15 WebKit fix:
/// With `viewport-fit=cover` and default `UIScrollViewContentInsetAdjustmentAutomatic`,
/// iOS 15 WKWebView shrinks its layout viewport (`html, body { height: 100% }` and
/// `position: fixed; inset: 0`) by `safeAreaInsets.top + safeAreaInsets.bottom`,
/// leaving a solid black bar at the bottom of the screen.
/// Setting `UIScrollViewContentInsetAdjustmentNever` and syncing window/view/WebView
/// bounds to the UIWindowScene coordinate space makes the WebView fill 100% of the
/// screen edge-to-edge while preserving CSS `env(safe-area-inset-*)`.
static BOOL quartz_configure_webview_in_view(UIView *view, CGRect fallbackBounds) {
    if (!view) return NO;
    BOOL found = NO;
    if ([view isKindOfClass:[WKWebView class]]) {
        WKWebView *webView = (WKWebView *)view;
        UIScrollView *sv = webView.scrollView;
        if (sv) {
            if (@available(iOS 11.0, *)) {
                sv.contentInsetAdjustmentBehavior = UIScrollViewContentInsetAdjustmentNever;
            }
            if (@available(iOS 13.0, *)) {
                sv.automaticallyAdjustsScrollIndicatorInsets = NO;
            }
            sv.contentInset = UIEdgeInsetsZero;
            sv.scrollIndicatorInsets = UIEdgeInsetsZero;
            sv.bounces = NO;
        }
        webView.autoresizingMask = UIViewAutoresizingFlexibleWidth | UIViewAutoresizingFlexibleHeight;
        CGRect target = webView.superview ? webView.superview.bounds : fallbackBounds;
        if (target.size.width > 0.0 && target.size.height > 0.0 && !CGRectEqualToRect(webView.frame, target)) {
            webView.frame = target;
        }
        found = YES;
    }
    for (UIView *sub in view.subviews) {
        if (quartz_configure_webview_in_view(sub, fallbackBounds)) {
            found = YES;
        }
    }
    return found;
}

static void quartz_sync_primary_window_layout(UIWindow *win, UIWindowScene *windowScene) {
    if (!win || win.tag == kQuartzGameWindowTag) return;
    if (windowScene) {
        CGRect sceneBounds = windowScene.coordinateSpace.bounds;
        if (sceneBounds.size.width > 0.0 && sceneBounds.size.height > 0.0 &&
            !CGRectEqualToRect(win.frame, sceneBounds)) {
            win.frame = sceneBounds;
        }
    }
    UIView *rootView = win.rootViewController.view;
    if (rootView) {
        rootView.autoresizingMask = UIViewAutoresizingFlexibleWidth | UIViewAutoresizingFlexibleHeight;
        if (!CGRectEqualToRect(rootView.frame, win.bounds)) {
            rootView.frame = win.bounds;
        }
        quartz_configure_webview_in_view(rootView, win.bounds);
    }
}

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
        if (w.tag == kQuartzGameWindowTag) continue; // skip dedicated game window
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
        quartz_sync_primary_window_layout(found, windowScene);
        // Re-apply shortly after in case wry attaches WKWebView asynchronously.
        __weak UIWindow *weakWin = found;
        __weak UIWindowScene *weakScene = windowScene;
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(150 * NSEC_PER_MSEC)), dispatch_get_main_queue(), ^{
            quartz_sync_primary_window_layout(weakWin, weakScene);
        });
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(500 * NSEC_PER_MSEC)), dispatch_get_main_queue(), ^{
            quartz_sync_primary_window_layout(weakWin, weakScene);
        });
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
        gameWin.tag = kQuartzGameWindowTag;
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

- (void)sceneDidBecomeActive:(UIScene *)scene {
    if (![scene isKindOfClass:[UIWindowScene class]]) return;
    quartz_sync_primary_window_layout(self.window, (UIWindowScene *)scene);
}

- (void)windowScene:(UIWindowScene *)windowScene
    didUpdateCoordinateSpace:(id<UICoordinateSpace>)previousCoordinateSpace
        interfaceOrientation:(UIInterfaceOrientation)previousInterfaceOrientation
             traitCollection:(UITraitCollection *)previousTraitCollection {
    (void)previousCoordinateSpace;
    (void)previousInterfaceOrientation;
    (void)previousTraitCollection;
    quartz_sync_primary_window_layout(self.window, windowScene);
}

@end
