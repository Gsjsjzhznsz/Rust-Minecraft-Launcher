#import <UIKit/UIKit.h>
#import <WebKit/WebKit.h>
#import <objc/runtime.h>

extern void quartz_ios_resume_game_from_launcher(void);

static NSString *const kQuartzGameActivityType = @"com.quartz.launcher.game";
static const NSInteger kQuartzGameWindowTag = 0x51474D57; // "QGMW"
static __weak UIWindow *gPrimaryLauncherWindow = nil;

static UIColor *quartz_app_bg_color(void) {
    return [UIColor colorWithRed:14.0/255.0 green:16.0/255.0 blue:26.0/255.0 alpha:1.0];
}

static BOOL quartz_view_contains_webview(UIView *view) {
    if (!view) return NO;
    if ([view isKindOfClass:[WKWebView class]]) return YES;
    for (UIView *sub in view.subviews) {
        if (quartz_view_contains_webview(sub)) return YES;
    }
    return NO;
}

/// Never touch UIKit system overlay windows (UITextEffectsWindow, UIRemoteKeyboardWindow,
/// UIEditingOverlayWindow, etc.). Painting an opaque background on UITextEffectsWindow
/// (windowLevel 10+) covers the entire app with a solid dark curtain on iPadOS.
static BOOL quartz_is_system_window(UIWindow *win) {
    if (!win) return YES;
    if (win.tag == kQuartzGameWindowTag) return YES;
    if (win.windowLevel != UIWindowLevelNormal) return YES;
    NSString *clsName = NSStringFromClass([win class]);
    if (!clsName || [clsName hasPrefix:@"_"]) return YES;
    if ([clsName containsString:@"TextEffects"] ||
        [clsName containsString:@"Keyboard"] ||
        [clsName containsString:@"StatusBar"] ||
        [clsName containsString:@"EditingOverlay"] ||
        [clsName containsString:@"AutoRotating"] ||
        [clsName containsString:@"SystemEffects"] ||
        [clsName containsString:@"Alert"] ||
        [clsName containsString:@"Snapshot"]) {
        return YES;
    }
    return NO;
}

static BOOL quartz_is_launcher_window(UIWindow *win) {
    if (quartz_is_system_window(win)) return NO;
    if (gPrimaryLauncherWindow && win == gPrimaryLauncherWindow) return YES;
    return quartz_view_contains_webview(win);
}

static CGRect quartz_full_screen_bounds_for_window(UIWindow *win, UIWindowScene *windowScene) {
    CGRect best = CGRectZero;
    if (windowScene) {
        best = windowScene.coordinateSpace.bounds;
        // On iPhone (especially iOS 15 compatibility/safe-area quirks), ensure we don't
        // stay smaller than the physical screen bounds. On iPad, always trust
        // windowScene.coordinateSpace.bounds so landscape / Split View / Stage Manager work.
        if ([UIDevice currentDevice].userInterfaceIdiom == UIUserInterfaceIdiomPhone) {
            CGRect sb = windowScene.screen.bounds;
            if (sb.size.height > best.size.height || sb.size.width > best.size.width) {
                best = sb;
            }
        }
    } else if (win && win.screen) {
        best = win.screen.bounds;
    } else {
        best = [UIScreen mainScreen].bounds;
    }
    return best;
}

static void quartz_force_view_fill_superview(UIView *view, UIColor *bg) {
    if (!view || !view.superview) return;
    UIView *parent = view.superview;
    CGRect target = parent.bounds;
    if (target.size.width <= 0.0 || target.size.height <= 0.0) return;

    if (bg) {
        view.backgroundColor = bg;
    }

    BOOL frameShort = (fabs(view.frame.size.height - target.size.height) > 1.0 ||
                       fabs(view.frame.size.width - target.size.width) > 1.0 ||
                       fabs(view.frame.origin.x) > 0.5 ||
                       fabs(view.frame.origin.y) > 0.5);

    if (!view.translatesAutoresizingMaskIntoConstraints && frameShort) {
        NSMutableArray<NSLayoutConstraint *> *toRemove = [NSMutableArray array];
        for (NSLayoutConstraint *c in parent.constraints) {
            if (c.firstItem == view || c.secondItem == view) {
                [toRemove addObject:c];
            }
        }
        if (toRemove.count > 0) {
            [NSLayoutConstraint deactivateConstraints:toRemove];
        }
        NSMutableArray<NSLayoutConstraint *> *selfRemove = [NSMutableArray array];
        for (NSLayoutConstraint *c in view.constraints) {
            if (c.firstAttribute == NSLayoutAttributeHeight || c.firstAttribute == NSLayoutAttributeWidth) {
                [selfRemove addObject:c];
            }
        }
        if (selfRemove.count > 0) {
            [NSLayoutConstraint deactivateConstraints:selfRemove];
        }
        view.translatesAutoresizingMaskIntoConstraints = YES;
    }

    if (view.translatesAutoresizingMaskIntoConstraints) {
        view.autoresizingMask = UIViewAutoresizingFlexibleWidth | UIViewAutoresizingFlexibleHeight;
        if (frameShort) {
            view.frame = target;
        }
    }
}

/// iOS 15 WebKit / Tauri (tao+wry) fullscreen fix:
/// 1. Forces UIScrollViewContentInsetAdjustmentNever so WKWebView does not shrink the
///    layout viewport by safeAreaInsets.top + safeAreaInsets.bottom.
/// 2. Walks the entire ancestor chain from WKWebView up to the launcher UIWindow, detaching
///    any Auto Layout constraints that pin to safeAreaLayoutGuide or shrink below full bounds.
/// 3. Ensures only the primary launcher UIWindow (never system overlay windows) fills its
///    scene bounds and never falls back to pure black.
static void quartz_enforce_webview_fullscreen(WKWebView *webView) {
    if (!webView) return;
    UIWindow *win = webView.window;
    if (win && quartz_is_system_window(win)) return;
    if (win && !gPrimaryLauncherWindow) {
        gPrimaryLauncherWindow = win;
    }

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
    webView.opaque = YES;
    webView.backgroundColor = bg;

    if (win && quartz_is_launcher_window(win)) {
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

        // Walk intermediate superviews from window down to webView's parent so no
        // safe-area-inset wrapper view can keep webView smaller than win.bounds.
        NSMutableArray<UIView *> *chain = [NSMutableArray array];
        UIView *cur = webView.superview;
        while (cur && cur != win) {
            [chain addObject:cur];
            cur = cur.superview;
        }
        for (NSInteger i = (NSInteger)chain.count - 1; i >= 0; i--) {
            quartz_force_view_fill_superview(chain[(NSUInteger)i], bg);
        }
    }

    UIView *parent = webView.superview;
    if (!parent) return;
    quartz_force_view_fill_superview(webView, bg);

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
    if (!quartz_is_launcher_window(win)) return;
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

static void quartz_sync_all_primary_windows(void) {
    UIWindow *primary = gPrimaryLauncherWindow;
    if (primary && quartz_is_launcher_window(primary)) {
        quartz_sync_primary_window_layout(primary, primary.windowScene);
        return;
    }
    #pragma clang diagnostic push
    #pragma clang diagnostic ignored "-Wdeprecated-declarations"
    NSArray<UIWindow *> *allWindows = [UIApplication sharedApplication].windows;
    #pragma clang diagnostic pop
    for (UIWindow *w in allWindows) {
        if (quartz_is_launcher_window(w)) {
            gPrimaryLauncherWindow = w;
            quartz_sync_primary_window_layout(w, w.windowScene);
            break;
        }
    }
}

// Safely swizzle a method on `cls` without mutating superclass IMPs when `cls`
// inherits the selector (e.g. WKWebView inheriting setFrame: from UIView).
static void quartz_swizzle_class_method(Class cls, SEL sel, IMP newImp, IMP *origImpOut) {
    Method m = class_getInstanceMethod(cls, sel);
    if (!m) return;
    const char *types = method_getTypeEncoding(m);
    if (class_addMethod(cls, sel, newImp, types)) {
        *origImpOut = method_getImplementation(m);
    } else {
        *origImpOut = method_setImplementation(m, newImp);
    }
}

// Swizzle WKWebView.didMoveToWindow, layoutSubviews & setFrame: so even if wry/tao
// creates or shrinks WKWebView asynchronously via safeAreaInsets on iOS 15, full-screen
// edge-to-edge layout is always enforced without any bottom black bar.
static void (*gOrigWKDidMoveToWindow)(id, SEL) = NULL;
static void (*gOrigWKLayoutSubviews)(id, SEL) = NULL;
static void (*gOrigWKSetFrame)(id, SEL, CGRect) = NULL;
static BOOL gInQuartzWKSetFrame = NO;

static void quartz_wk_didMoveToWindow(WKWebView *self, SEL _cmd) {
    if (gOrigWKDidMoveToWindow) {
        gOrigWKDidMoveToWindow(self, _cmd);
    }
    if (self.window && !quartz_is_system_window(self.window)) {
        if (!gPrimaryLauncherWindow) {
            gPrimaryLauncherWindow = self.window;
        }
        if (quartz_is_launcher_window(self.window)) {
            quartz_enforce_webview_fullscreen(self);
            __weak WKWebView *weakWv = self;
            dispatch_async(dispatch_get_main_queue(), ^{
                quartz_enforce_webview_fullscreen(weakWv);
            });
        }
    }
}

static void quartz_wk_layoutSubviews(WKWebView *self, SEL _cmd) {
    if (gOrigWKLayoutSubviews) {
        gOrigWKLayoutSubviews(self, _cmd);
    }
    if (self.window && quartz_is_launcher_window(self.window)) {
        quartz_enforce_webview_fullscreen(self);
    }
}

static void quartz_wk_setFrame(WKWebView *self, SEL _cmd, CGRect frame) {
    CGRect adjusted = frame;
    if (!gInQuartzWKSetFrame && self.window && quartz_is_launcher_window(self.window)) {
        CGRect target = self.superview ? self.superview.bounds : self.window.bounds;
        if (target.size.width > 0.0 && target.size.height > 0.0 &&
            (fabs(frame.size.height - target.size.height) > 1.0 ||
             fabs(frame.size.width - target.size.width) > 1.0 ||
             fabs(frame.origin.x) > 0.5 ||
             fabs(frame.origin.y) > 0.5)) {
            adjusted = target;
        }
    }
    if (gOrigWKSetFrame) {
        BOOL prev = gInQuartzWKSetFrame;
        gInQuartzWKSetFrame = YES;
        gOrigWKSetFrame(self, _cmd, adjusted);
        gInQuartzWKSetFrame = prev;
    }
}

static void quartz_install_webview_layout_swizzle(void) {
    static dispatch_once_t onceToken;
    dispatch_once(&onceToken, ^{
        Class cls = [WKWebView class];
        quartz_swizzle_class_method(cls, @selector(didMoveToWindow), (IMP)quartz_wk_didMoveToWindow, (IMP *)&gOrigWKDidMoveToWindow);
        quartz_swizzle_class_method(cls, @selector(layoutSubviews), (IMP)quartz_wk_layoutSubviews, (IMP *)&gOrigWKLayoutSubviews);
        quartz_swizzle_class_method(cls, @selector(setFrame:), (IMP)quartz_wk_setFrame, (IMP *)&gOrigWKSetFrame);

        NSNotificationCenter *nc = [NSNotificationCenter defaultCenter];
        [nc addObserverForName:UIApplicationDidBecomeActiveNotification
                        object:nil
                         queue:[NSOperationQueue mainQueue]
                    usingBlock:^(__unused NSNotification *note) {
            quartz_sync_all_primary_windows();
        }];
        [nc addObserverForName:UIWindowDidBecomeVisibleNotification
                        object:nil
                         queue:[NSOperationQueue mainQueue]
                    usingBlock:^(NSNotification *note) {
            UIWindow *win = [note.object isKindOfClass:[UIWindow class]] ? (UIWindow *)note.object : nil;
            if (quartz_is_launcher_window(win)) {
                quartz_sync_primary_window_layout(win, win.windowScene);
            }
        }];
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
    // Prefer a normal-level non-system window that already hosts WKWebView.
    for (UIWindow *w in allWindows) {
        if (quartz_is_system_window(w)) continue;
        if (quartz_view_contains_webview(w)) {
            found = w;
            break;
        }
    }
    if (!found) {
        for (UIWindow *w in allWindows) {
            if (quartz_is_system_window(w)) continue;
            if (w.rootViewController != nil) {
                found = w;
                break;
            }
        }
    }
    if (found) {
        gPrimaryLauncherWindow = found;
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
