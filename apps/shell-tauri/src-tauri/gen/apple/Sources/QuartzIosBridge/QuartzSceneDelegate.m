#import <UIKit/UIKit.h>
#import <WebKit/WebKit.h>
#import <objc/runtime.h>

extern void quartz_ios_resume_game_from_launcher(void);

static NSString *const kQuartzGameActivityType = @"com.quartz.launcher.game";
static const NSInteger kQuartzGameWindowTag = 0x51474D57; // "QGMW"

static UIColor *quartz_app_bg_color(void) {
    return [UIColor colorWithRed:14.0/255.0 green:16.0/255.0 blue:26.0/255.0 alpha:1.0];
}

static CGRect quartz_full_screen_bounds_for_window(UIWindow *win, UIWindowScene *windowScene) {
    CGRect best = CGRectZero;
    if (windowScene) {
        best = windowScene.coordinateSpace.bounds;
        CGRect sb = windowScene.screen.bounds;
        if (sb.size.height > best.size.height || sb.size.width > best.size.width) {
            best = sb;
        }
    } else if (win && win.screen) {
        best = win.screen.bounds;
    } else {
        best = [UIScreen mainScreen].bounds;
    }
    return best;
}

/// iOS 15 WebKit / Tauri (tao+wry) fullscreen fix:
/// 1. Forces UIScrollViewContentInsetAdjustmentNever so WKWebView does not shrink the
///    layout viewport by safeAreaInsets.top + safeAreaInsets.bottom.
/// 2. If wry attached WKWebView with Auto Layout constraints (e.g. pinned to
///    safeAreaLayoutGuide or a fixed 900x600 frame) that leave a black gap at the bottom,
///    detaches conflicting constraints and switches to full-bounds autoresizing.
/// 3. Ensures UIWindow, rootViewController.view, and WKWebView all fill the full screen
///    bounds and never fall back to pure black.
static void quartz_enforce_webview_fullscreen(WKWebView *webView) {
    if (!webView) return;
    UIColor *bg = quartz_app_bg_color();

    UIScrollView *sv = webView.scrollView;
    if (sv) {
        if (@available(iOS 11.0, *)) {
            if (sv.contentInsetAdjustmentBehavior != UIScrollViewContentInsetAdjustmentNever) {
                sv.contentInsetAdjustmentBehavior = UIScrollViewContentInsetAdjustmentNever;
            }
        }
        if (@available(iOS 13.0, *)) {
            sv.automaticallyAdjustsScrollIndicatorInsets = NO;
        }
        if (!UIEdgeInsetsEqualToEdgeInsets(sv.contentInset, UIEdgeInsetsZero)) {
            sv.contentInset = UIEdgeInsetsZero;
        }
        if (!UIEdgeInsetsEqualToEdgeInsets(sv.scrollIndicatorInsets, UIEdgeInsetsZero)) {
            sv.scrollIndicatorInsets = UIEdgeInsetsZero;
        }
        sv.bounces = NO;
        sv.backgroundColor = bg;
    }
    webView.backgroundColor = bg;

    UIWindow *win = webView.window;
    if (win && win.tag != kQuartzGameWindowTag) {
        win.backgroundColor = bg;
        CGRect full = quartz_full_screen_bounds_for_window(win, win.windowScene);
        if (full.size.width > 0.0 && full.size.height > 0.0 &&
            (fabs(win.frame.size.width - full.size.width) > 1.0 ||
             fabs(win.frame.size.height - full.size.height) > 1.0)) {
            win.frame = full;
        }
        UIViewController *rvc = win.rootViewController;
        if (rvc) {
            rvc.edgesForExtendedLayout = UIRectEdgeAll;
            rvc.extendedLayoutIncludesOpaqueBars = YES;
            if (rvc.view) {
                rvc.view.backgroundColor = bg;
                rvc.view.autoresizingMask = UIViewAutoresizingFlexibleWidth | UIViewAutoresizingFlexibleHeight;
                if (!CGRectEqualToRect(rvc.view.frame, win.bounds)) {
                    rvc.view.frame = win.bounds;
                }
            }
        }
    }

    UIView *parent = webView.superview;
    if (!parent) return;
    CGRect target = parent.bounds;
    if (target.size.width <= 0.0 || target.size.height <= 0.0) return;

    BOOL frameShort = (fabs(webView.frame.size.height - target.size.height) > 1.0 ||
                       fabs(webView.frame.size.width - target.size.width) > 1.0 ||
                       fabs(webView.frame.origin.x) > 0.5 ||
                       fabs(webView.frame.origin.y) > 0.5);

    if (!webView.translatesAutoresizingMaskIntoConstraints && frameShort) {
        // Deactivate constraints on parent/webView that constrain webView smaller than parent.
        NSMutableArray<NSLayoutConstraint *> *toRemove = [NSMutableArray array];
        for (NSLayoutConstraint *c in parent.constraints) {
            if (c.firstItem == webView || c.secondItem == webView) {
                [toRemove addObject:c];
            }
        }
        if (toRemove.count > 0) {
            [NSLayoutConstraint deactivateConstraints:toRemove];
        }
        NSMutableArray<NSLayoutConstraint *> *selfRemove = [NSMutableArray array];
        for (NSLayoutConstraint *c in webView.constraints) {
            if (c.firstAttribute == NSLayoutAttributeHeight || c.firstAttribute == NSLayoutAttributeWidth) {
                [selfRemove addObject:c];
            }
        }
        if (selfRemove.count > 0) {
            [NSLayoutConstraint deactivateConstraints:selfRemove];
        }
        webView.translatesAutoresizingMaskIntoConstraints = YES;
    }

    if (webView.translatesAutoresizingMaskIntoConstraints) {
        webView.autoresizingMask = UIViewAutoresizingFlexibleWidth | UIViewAutoresizingFlexibleHeight;
        if (frameShort) {
            webView.frame = target;
        }
    }

    static dispatch_once_t logOnce;
    dispatch_once(&logOnce, ^{
        UIEdgeInsets safe = UIEdgeInsetsZero;
        if (@available(iOS 11.0, *)) {
            safe = win ? win.safeAreaInsets : webView.safeAreaInsets;
        }
        NSLog(@"[QuartzLayout] screen=%@ win=%@ parent=%@ web=%@ autoMask=%d safe=(%.0f,%.0f,%.0f,%.0f)",
              NSStringFromCGRect([UIScreen mainScreen].bounds),
              win ? NSStringFromCGRect(win.frame) : @"nil",
              NSStringFromCGRect(parent.bounds),
              NSStringFromCGRect(webView.frame),
              webView.translatesAutoresizingMaskIntoConstraints ? 1 : 0,
              safe.top, safe.left, safe.bottom, safe.right);
    });
}

static BOOL quartz_configure_webview_in_view(UIView *view) {
    if (!view) return NO;
    BOOL found = NO;
    if ([view isKindOfClass:[WKWebView class]]) {
        quartz_enforce_webview_fullscreen((WKWebView *)view);
        found = YES;
    }
    for (UIView *sub in view.subviews) {
        if (quartz_configure_webview_in_view(sub)) {
            found = YES;
        }
    }
    return found;
}

static void quartz_sync_primary_window_layout(UIWindow *win, UIWindowScene *windowScene) {
    if (!win || win.tag == kQuartzGameWindowTag) return;
    UIColor *bg = quartz_app_bg_color();
    win.backgroundColor = bg;
    CGRect full = quartz_full_screen_bounds_for_window(win, windowScene ?: win.windowScene);
    if (full.size.width > 0.0 && full.size.height > 0.0 &&
        (fabs(win.frame.size.width - full.size.width) > 1.0 ||
         fabs(win.frame.size.height - full.size.height) > 1.0)) {
        win.frame = full;
    }
    UIViewController *rvc = win.rootViewController;
    if (rvc) {
        rvc.edgesForExtendedLayout = UIRectEdgeAll;
        rvc.extendedLayoutIncludesOpaqueBars = YES;
        UIView *rootView = rvc.view;
        if (rootView) {
            rootView.backgroundColor = bg;
            rootView.autoresizingMask = UIViewAutoresizingFlexibleWidth | UIViewAutoresizingFlexibleHeight;
            if (!CGRectEqualToRect(rootView.frame, win.bounds)) {
                rootView.frame = win.bounds;
            }
            quartz_configure_webview_in_view(rootView);
        }
    }
}

// Swizzle WKWebView.didMoveToWindow & layoutSubviews so even if wry creates or resizes
// the WKWebView asynchronously (> 500ms on iOS 15), full-screen edge-to-edge layout is
// always enforced immediately without any bottom black bar.
static void (*gOrigWKDidMoveToWindow)(id, SEL) = NULL;
static void (*gOrigWKLayoutSubviews)(id, SEL) = NULL;

static void quartz_wk_didMoveToWindow(WKWebView *self, SEL _cmd) {
    if (gOrigWKDidMoveToWindow) {
        gOrigWKDidMoveToWindow(self, _cmd);
    }
    if (self.window) {
        quartz_enforce_webview_fullscreen(self);
        __weak WKWebView *weakWv = self;
        dispatch_async(dispatch_get_main_queue(), ^{
            quartz_enforce_webview_fullscreen(weakWv);
        });
    }
}

static void quartz_wk_layoutSubviews(WKWebView *self, SEL _cmd) {
    if (gOrigWKLayoutSubviews) {
        gOrigWKLayoutSubviews(self, _cmd);
    }
    if (self.window) {
        quartz_enforce_webview_fullscreen(self);
    }
}

static void quartz_install_webview_layout_swizzle(void) {
    static dispatch_once_t onceToken;
    dispatch_once(&onceToken, ^{
        Class cls = [WKWebView class];
        Method m1 = class_getInstanceMethod(cls, @selector(didMoveToWindow));
        if (m1) {
            gOrigWKDidMoveToWindow = (void (*)(id, SEL))method_getImplementation(m1);
            method_setImplementation(m1, (IMP)quartz_wk_didMoveToWindow);
        }
        Method m2 = class_getInstanceMethod(cls, @selector(layoutSubviews));
        if (m2) {
            gOrigWKLayoutSubviews = (void (*)(id, SEL))method_getImplementation(m2);
            method_setImplementation(m2, (IMP)quartz_wk_layoutSubviews);
        }
    });
}

@interface QuartzSceneDelegate : UIResponder <UIWindowSceneDelegate>
@property (nonatomic, strong) UIWindow *window;
@end

@implementation QuartzSceneDelegate

+ (void)load {
    quartz_install_webview_layout_swizzle();
}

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
        __weak UIWindow *weakWin = found;
        __weak UIWindowScene *weakScene = windowScene;
        const int64_t delaysMs[] = { 150, 500, 1200, 2500 };
        for (size_t i = 0; i < sizeof(delaysMs) / sizeof(delaysMs[0]); i++) {
            dispatch_after(dispatch_time(DISPATCH_TIME_NOW, delaysMs[i] * NSEC_PER_MSEC), dispatch_get_main_queue(), ^{
                quartz_sync_primary_window_layout(weakWin, weakScene);
            });
        }
        return;
    }
    if (attempt < 40) {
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
