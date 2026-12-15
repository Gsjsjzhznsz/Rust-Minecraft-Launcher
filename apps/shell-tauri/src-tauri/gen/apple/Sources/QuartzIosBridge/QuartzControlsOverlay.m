#import "QuartzControlsOverlay.h"
#import "QuartzIosBridge.h"
#import <QuartzCore/QuartzCore.h>
#include <dlfcn.h>

extern void quartz_bridge_send_cursor_pos(float x, float y);
extern void quartz_bridge_send_mouse_button(int button, int action, int mods);
extern void quartz_bridge_send_key(int key, int scancode, int action, int mods);
extern void quartz_bridge_send_char(int codepoint, int mods);
extern void quartz_bridge_send_scroll(double dx, double dy);
static void q_ios_sunrise_send_key_dyn(const char *name, int pressed) {
    typedef void (*fn_t)(const char *, int);
    fn_t fn = (fn_t)dlsym(RTLD_DEFAULT, "sunrise_embed_key");
    if (fn && name) fn(name, pressed);
}
static void q_ios_sunrise_send_scroll_dyn(float x, float y, float steps) {
    typedef void (*fn_t)(float, float, float);
    fn_t fn = (fn_t)dlsym(RTLD_DEFAULT, "sunrise_embed_scroll");
    if (fn) fn(x, y, steps);
}
extern char *quartz_controls_resolve_active_json(float width, float height, float density, float safeLeft, float safeTop, float safeRight, float safeBottom);
extern void quartz_controls_free_string(char *ptr);
extern void quartz_ios_minimize_game_to_launcher(void);
extern void quartz_ios_stop_active_game(void);

static const char * _Nullable q_ios_glfw_to_sunrise_name(int glfw) {
    if (glfw >= 65 && glfw <= 90) {
        static const char *letters[26] = {
            "key.keyboard.a","key.keyboard.b","key.keyboard.c","key.keyboard.d",
            "key.keyboard.e","key.keyboard.f","key.keyboard.g","key.keyboard.h",
            "key.keyboard.i","key.keyboard.j","key.keyboard.k","key.keyboard.l",
            "key.keyboard.m","key.keyboard.n","key.keyboard.o","key.keyboard.p",
            "key.keyboard.q","key.keyboard.r","key.keyboard.s","key.keyboard.t",
            "key.keyboard.u","key.keyboard.v","key.keyboard.w","key.keyboard.x",
            "key.keyboard.y","key.keyboard.z"
        };
        return letters[glfw - 65];
    }
    if (glfw >= 48 && glfw <= 57) {
        static const char *digits[10] = {
            "key.keyboard.0","key.keyboard.1","key.keyboard.2","key.keyboard.3",
            "key.keyboard.4","key.keyboard.5","key.keyboard.6","key.keyboard.7",
            "key.keyboard.8","key.keyboard.9"
        };
        return digits[glfw - 48];
    }
    if (glfw >= 290 && glfw <= 301) {
        static const char *fkeys[12] = {
            "key.keyboard.f1","key.keyboard.f2","key.keyboard.f3","key.keyboard.f4",
            "key.keyboard.f5","key.keyboard.f6","key.keyboard.f7","key.keyboard.f8",
            "key.keyboard.f9","key.keyboard.f10","key.keyboard.f11","key.keyboard.f12"
        };
        return fkeys[glfw - 290];
    }
    switch (glfw) {
        case 32:  return "key.keyboard.space";
        case 257: return "key.keyboard.enter";
        case 256: return "key.keyboard.escape";
        case 259: return "key.keyboard.backspace";
        case 261: return "key.keyboard.delete";
        case 258: return "key.keyboard.tab";
        case 340: return "key.keyboard.left.shift";
        case 344: return "key.keyboard.right.shift";
        case 341: return "key.keyboard.left.control";
        case 345: return "key.keyboard.right.control";
        case 342: return "key.keyboard.left.alt";
        case 346: return "key.keyboard.right.alt";
        case 265: return "key.keyboard.up";
        case 264: return "key.keyboard.down";
        case 263: return "key.keyboard.left";
        case 262: return "key.keyboard.right";
        case 280: return "key.keyboard.page.up";
        case 281: return "key.keyboard.page.down";
        case 268: return "key.keyboard.home";
        case 269: return "key.keyboard.end";
        case 45:  return "key.keyboard.minus";
        case 61:  return "key.keyboard.equal";
        case 44:  return "key.keyboard.comma";
        case 46:  return "key.keyboard.period";
        case 47:  return "key.keyboard.slash";
        case 59:  return "key.keyboard.semicolon";
        case 39:  return "key.keyboard.apostrophe";
        case 92:  return "key.keyboard.backslash";
        case 96:  return "key.keyboard.grave.accent";
        case 91:  return "key.keyboard.left.bracket";
        case 93:  return "key.keyboard.right.bracket";
        default:  return NULL;
    }
}

static void q_ios_sunrise_send_mouse_dyn(int button, int pressed) {
    typedef void (*fn_t)(int, int);
    static fn_t fn = NULL;
    if (!fn) fn = (fn_t)dlsym(RTLD_DEFAULT, "sunrise_embed_mouse");
    if (fn) fn(button, pressed);
}

static void q_ios_send_key(BOOL sunriseMode, int key, int action) {
    if (sunriseMode) {
        const char *name = q_ios_glfw_to_sunrise_name(key);
        if (name) q_ios_sunrise_send_key_dyn(name, action ? 1 : 0);
    } else {
        quartz_bridge_send_key(key, 0, action, 0);
    }
}

static void q_ios_send_mouse(BOOL sunriseMode, int button, int action) {
    if (sunriseMode) {
        q_ios_sunrise_send_mouse_dyn(button, action ? 1 : 0);
    } else {
        quartz_bridge_send_mouse_button(button, action, 0);
    }
}

static void q_ios_send_scroll(BOOL sunriseMode, double dx, double dy) {
    if (sunriseMode) {
        q_ios_sunrise_send_scroll_dyn(0.0f, 0.0f, (float)dy);
    } else {
        quartz_bridge_send_scroll(dx, dy);
    }
}

// ---------------------------------------------------------------------------
// 路径与配置读写（Documents/quartz-game）
// ---------------------------------------------------------------------------

static NSString *q_ios_game_root(void) {
    NSArray<NSString *> *paths = NSSearchPathForDirectoriesInDomains(NSDocumentDirectory, NSUserDomainMask, YES);
    NSString *docs = paths.firstObject ?: NSTemporaryDirectory();
    return [docs stringByAppendingPathComponent:@"quartz-game"];
}

static NSDictionary *q_ios_read_json_file(NSString *path) {
    NSData *data = [NSData dataWithContentsOfFile:path];
    if (!data) return nil;
    id obj = [NSJSONSerialization JSONObjectWithData:data options:0 error:nil];
    return [obj isKindOfClass:[NSDictionary class]] ? (NSDictionary *)obj : nil;
}

static void q_ios_update_settings(void (^mutate)(NSMutableDictionary *dict)) {
    NSString *cfgDir = [[q_ios_game_root() stringByAppendingPathComponent:@"minecraft"] stringByAppendingPathComponent:@"config"];
    [[NSFileManager defaultManager] createDirectoryAtPath:cfgDir withIntermediateDirectories:YES attributes:nil error:nil];
    NSString *path = [cfgDir stringByAppendingPathComponent:@"quartz-settings.json"];
    NSDictionary *existing = q_ios_read_json_file(path);
    NSMutableDictionary *mut = existing ? [existing mutableCopy] : [NSMutableDictionary dictionary];
    mutate(mut);
    NSData *out = [NSJSONSerialization dataWithJSONObject:mut options:NSJSONWritingPrettyPrinted error:nil];
    if (out) [out writeToFile:path atomically:YES];
}

static UIColor * _Nullable q_ios_color_from_hex(NSString * _Nullable hex) {
    if (![hex isKindOfClass:[NSString class]]) return nil;
    NSString *s = [hex stringByTrimmingCharactersInSet:[NSCharacterSet whitespaceAndNewlineCharacterSet]];
    if (![s hasPrefix:@"#"]) return nil;
    s = [s substringFromIndex:1];
    unsigned long long val = 0;
    if (![[NSScanner scannerWithString:s] scanHexLongLong:&val]) return nil;
    if (s.length == 6) {
        CGFloat r = ((val >> 16) & 0xFF) / 255.0;
        CGFloat g = ((val >> 8) & 0xFF) / 255.0;
        CGFloat b = (val & 0xFF) / 255.0;
        return [UIColor colorWithRed:r green:g blue:b alpha:1.0];
    } else if (s.length == 8) {
        CGFloat a = ((val >> 24) & 0xFF) / 255.0;
        CGFloat r = ((val >> 16) & 0xFF) / 255.0;
        CGFloat g = ((val >> 8) & 0xFF) / 255.0;
        CGFloat b = (val & 0xFF) / 255.0;
        return [UIColor colorWithRed:r green:g blue:b alpha:a];
    }
    return nil;
}

static NSDictionary *q_ios_default_layout(void) {
    return @{
        @"id": @"default",
        @"name": @"基岩新触控 · MCPE（摇杆 + 准星）",
        @"canvas": @[@1280, @720],
        @"layers": @[
            @{ @"id": @"tools", @"name": @"快捷工具栏", @"defaultVisible": @NO }
        ],
        @"buttons": @[
            // 菜单态精简顶栏（MCPE 圆角方形，绝不遮挡语言搜索栏与居中标题按钮）
            @{ @"id": @"esc_m",   @"kind": @"key",     @"key": @256, @"label": @"返回", @"x": @14,   @"y": @12, @"w": @56, @"h": @38, @"visibility": @"menu", @"cornerRadius": @8, @"bgColor": @"#661E242E", @"strokeColor": @"#66FFFFFF", @"opacity": @0.90 },
            @{ @"id": @"mouse_m", @"kind": @"special", @"action": @"mouse_toggle", @"label": @"鼠标", @"x": @1126, @"y": @12, @"w": @68, @"h": @38, @"visibility": @"menu", @"cornerRadius": @8, @"bgColor": @"#661E242E", @"strokeColor": @"#66FFFFFF", @"opacity": @0.90 },
            @{ @"id": @"ime_m",   @"kind": @"special", @"action": @"ime", @"label": @"键盘", @"x": @1202, @"y": @12, @"w": @62, @"h": @38, @"visibility": @"menu", @"cornerRadius": @8, @"bgColor": @"#661E242E", @"strokeColor": @"#66FFFFFF", @"opacity": @0.90 },

            // 游戏态顶部居中基岩 MCPE 轻薄方格条
            @{ @"id": @"pause",    @"kind": @"key",     @"key": @256, @"label": @"暂停", @"x": @506, @"y": @10, @"w": @48, @"h": @38, @"visibility": @"game", @"cornerRadius": @8, @"bgColor": @"#661E242E", @"strokeColor": @"#59FFFFFF", @"opacity": @0.86 },
            @{ @"id": @"chat",     @"kind": @"key",     @"key": @84,  @"label": @"聊天", @"x": @562, @"y": @10, @"w": @48, @"h": @38, @"visibility": @"game", @"cornerRadius": @8, @"bgColor": @"#661E242E", @"strokeColor": @"#59FFFFFF", @"opacity": @0.86 },
            @{ @"id": @"persp",    @"kind": @"key",     @"key": @294, @"label": @"视角", @"x": @618, @"y": @10, @"w": @48, @"h": @38, @"visibility": @"game", @"cornerRadius": @8, @"bgColor": @"#661E242E", @"strokeColor": @"#59FFFFFF", @"opacity": @0.86 },
            @{ @"id": @"tools",    @"kind": @"special", @"action": @"layer_toggle", @"targetLayer": @"tools", @"label": @"工具", @"x": @674, @"y": @10, @"w": @48, @"h": @38, @"visibility": @"game", @"cornerRadius": @8, @"bgColor": @"#661E242E", @"strokeColor": @"#59FFFFFF", @"opacity": @0.86 },
            @{ @"id": @"gui_hide", @"kind": @"special", @"action": @"gui_toggle", @"label": @"隐藏", @"x": @730, @"y": @10, @"w": @46, @"h": @38, @"visibility": @"game", @"cornerRadius": @8, @"bgColor": @"#521E242E", @"strokeColor": @"#4DFFFFFF", @"opacity": @0.80 },

            // 展开式快捷工具抽屉（默认收起，点击「工具」展开）
            @{ @"id": @"offh",   @"kind": @"key",     @"key": @70,  @"label": @"副手",   @"x": @380, @"y": @56, @"w": @56, @"h": @36, @"visibility": @"game", @"layer": @"tools", @"cornerRadius": @8, @"bgColor": @"#661E242E", @"strokeColor": @"#59FFFFFF", @"opacity": @0.88 },
            @{ @"id": @"drop",   @"kind": @"key",     @"key": @81,  @"label": @"丢弃",   @"x": @444, @"y": @56, @"w": @56, @"h": @36, @"visibility": @"game", @"layer": @"tools", @"cornerRadius": @8, @"bgColor": @"#661E242E", @"strokeColor": @"#59FFFFFF", @"opacity": @0.88 },
            @{ @"id": @"pick",   @"kind": @"special", @"action": @"pick", @"label": @"取方", @"x": @508, @"y": @56, @"w": @56, @"h": @36, @"visibility": @"game", @"layer": @"tools", @"cornerRadius": @8, @"bgColor": @"#661E242E", @"strokeColor": @"#59FFFFFF", @"opacity": @0.88 },
            @{ @"id": @"debug",  @"kind": @"key",     @"key": @292, @"label": @"F3",     @"x": @572, @"y": @56, @"w": @52, @"h": @36, @"visibility": @"game", @"layer": @"tools", @"cornerRadius": @8, @"bgColor": @"#661E242E", @"strokeColor": @"#59FFFFFF", @"opacity": @0.88 },
            @{ @"id": @"tab",    @"kind": @"key",     @"key": @258, @"label": @"列表",   @"x": @632, @"y": @56, @"w": @56, @"h": @36, @"visibility": @"game", @"layer": @"tools", @"cornerRadius": @8, @"bgColor": @"#661E242E", @"strokeColor": @"#59FFFFFF", @"opacity": @0.88 },
            @{ @"id": @"hud",    @"kind": @"key",     @"key": @290, @"label": @"HUD",    @"x": @696, @"y": @56, @"w": @54, @"h": @36, @"visibility": @"game", @"layer": @"tools", @"cornerRadius": @8, @"bgColor": @"#661E242E", @"strokeColor": @"#59FFFFFF", @"opacity": @0.88 },
            @{ @"id": @"shot",   @"kind": @"key",     @"key": @291, @"label": @"截图",   @"x": @758, @"y": @56, @"w": @56, @"h": @36, @"visibility": @"game", @"layer": @"tools", @"cornerRadius": @8, @"bgColor": @"#661E242E", @"strokeColor": @"#59FFFFFF", @"opacity": @0.88 },
            @{ @"id": @"ime_g",  @"kind": @"special", @"action": @"ime", @"label": @"键盘", @"x": @822, @"y": @56, @"w": @56, @"h": @36, @"visibility": @"game", @"layer": @"tools", @"cornerRadius": @8, @"bgColor": @"#661E242E", @"strokeColor": @"#59FFFFFF", @"opacity": @0.88 },
            @{ @"id": @"whu",    @"kind": @"scroll",  @"scrollDelta": @1,    @"label": @"上格", @"x": @512, @"y": @98, @"w": @56, @"h": @34, @"visibility": @"game", @"layer": @"tools", @"cornerRadius": @8, @"bgColor": @"#661E242E", @"strokeColor": @"#59FFFFFF", @"opacity": @0.88 },
            @{ @"id": @"whd",    @"kind": @"scroll",  @"scrollDelta": @(-1), @"label": @"下格", @"x": @576, @"y": @98, @"w": @56, @"h": @34, @"visibility": @"game", @"layer": @"tools", @"cornerRadius": @8, @"bgColor": @"#661E242E", @"strokeColor": @"#59FFFFFF", @"opacity": @0.88 },
            @{ @"id": @"sens_g", @"kind": @"special", @"action": @"sensitivity", @"label": @"灵敏度", @"x": @640, @"y": @98, @"w": @68, @"h": @34, @"visibility": @"game", @"layer": @"tools", @"cornerRadius": @8, @"bgColor": @"#661E242E", @"strokeColor": @"#59FFFFFF", @"opacity": @0.88 },
            @{ @"id": @"mouse_g",@"kind": @"special", @"action": @"mouse_toggle", @"label": @"鼠标", @"x": @716, @"y": @98, @"w": @64, @"h": @34, @"visibility": @"game", @"layer": @"tools", @"cornerRadius": @8, @"bgColor": @"#661E242E", @"strokeColor": @"#59FFFFFF", @"opacity": @0.88 },

            // 左下：基岩版新触控 MCPE 圆角方形大摇杆（推满自动疾跑）
            @{ @"id": @"stick",  @"kind": @"joystick", @"label": @"摇杆", @"x": @42, @"y": @446, @"w": @204, @"h": @204, @"visibility": @"game", @"forwardLock": @YES, @"cornerRadius": @18, @"opacity": @0.88 },

            // 右侧：基岩版「摇杆与准星瞄准」+ MCPE 圆角方形按键簇（非圆形）
            // 外列（从上到下）：↑ 跳跃 → ↓ 潜行 → ✛ 交互
            // 内列（错位居中）：» 疾跑 → ⚔ 攻击
            @{ @"id": @"jump",   @"kind": @"key",     @"key": @32,  @"label": @"↑ 跳跃", @"x": @1168, @"y": @356, @"w": @78, @"h": @78, @"visibility": @"game", @"passThrough": @YES, @"cornerRadius": @12, @"bgColor": @"#661E242E", @"strokeColor": @"#66FFFFFF", @"pressedBgColor": @"#B338BDF8", @"opacity": @0.88 },
            @{ @"id": @"sprint", @"kind": @"special", @"action": @"sprint", @"label": @"» 疾跑", @"x": @1072, @"y": @405, @"w": @78, @"h": @78, @"visibility": @"game", @"cornerRadius": @12, @"bgColor": @"#661E242E", @"strokeColor": @"#66FFFFFF", @"pressedBgColor": @"#B338BDF8", @"opacity": @0.86 },
            @{ @"id": @"sneak",  @"kind": @"key",     @"key": @340, @"label": @"↓ 潜行", @"x": @1168, @"y": @454, @"w": @78, @"h": @78, @"visibility": @"game", @"toggle": @YES, @"cornerRadius": @12, @"bgColor": @"#661E242E", @"strokeColor": @"#66FFFFFF", @"pressedBgColor": @"#B3F59E0B", @"opacity": @0.88 },
            @{ @"id": @"atk",    @"kind": @"mouse",   @"mouseButton": @0, @"hold": @NO, @"label": @"⚔ 攻击", @"x": @1072, @"y": @503, @"w": @78, @"h": @78, @"visibility": @"game", @"passThrough": @YES, @"cornerRadius": @12, @"bgColor": @"#661E242E", @"strokeColor": @"#66FFFFFF", @"pressedBgColor": @"#B3E11D48", @"opacity": @0.88 },
            @{ @"id": @"use",    @"kind": @"mouse",   @"mouseButton": @1, @"hold": @NO, @"label": @"✛ 交互", @"x": @1168, @"y": @552, @"w": @78, @"h": @78, @"visibility": @"game", @"passThrough": @YES, @"cornerRadius": @12, @"bgColor": @"#661E242E", @"strokeColor": @"#66FFFFFF", @"pressedBgColor": @"#B3059669", @"opacity": @0.88 },

            // 底部居中：对齐原版物品栏的 1-9 直触热区（支持点击与横向滑动切换）+ 右侧基岩版「•••」背包键
            @{ @"id": @"hb1", @"kind": @"key", @"key": @49, @"label": @"1", @"x": @398, @"y": @660, @"w": @54, @"h": @54, @"visibility": @"game", @"swipeable": @YES, @"cornerRadius": @4, @"bgColor": @"#14FFFFFF", @"strokeColor": @"#26FFFFFF", @"pressedBgColor": @"#6638BDF8", @@"textColor": @"#45FFFFFF", @"opacity": @0.72 },
            @{ @"id": @"hb2", @"kind": @"key", @"key": @50, @"label": @"2", @"x": @452, @"y": @660, @"w": @54, @"h": @54, @"visibility": @"game", @"swipeable": @YES, @"cornerRadius": @4, @"bgColor": @"#14FFFFFF", @"strokeColor": @"#26FFFFFF", @"pressedBgColor": @"#6638BDF8", @@"textColor": @"#45FFFFFF", @"opacity": @0.72 },
            @{ @"id": @"hb3", @"kind": @"key", @"key": @51, @"label": @"3", @"x": @506, @"y": @660, @"w": @54, @"h": @54, @"visibility": @"game", @"swipeable": @YES, @"cornerRadius": @4, @"bgColor": @"#14FFFFFF", @"strokeColor": @"#26FFFFFF", @"pressedBgColor": @"#6638BDF8", @@"textColor": @"#45FFFFFF", @"opacity": @0.72 },
            @{ @"id": @"hb4", @"kind": @"key", @"key": @52, @"label": @"4", @"x": @560, @"y": @660, @"w": @54, @"h": @54, @"visibility": @"game", @"swipeable": @YES, @"cornerRadius": @4, @"bgColor": @"#14FFFFFF", @"strokeColor": @"#26FFFFFF", @"pressedBgColor": @"#6638BDF8", @@"textColor": @"#45FFFFFF", @"opacity": @0.72 },
            @{ @"id": @"hb5", @"kind": @"key", @"key": @53, @"label": @"5", @"x": @614, @"y": @660, @"w": @54, @"h": @54, @"visibility": @"game", @"swipeable": @YES, @"cornerRadius": @4, @"bgColor": @"#14FFFFFF", @"strokeColor": @"#26FFFFFF", @"pressedBgColor": @"#6638BDF8", @@"textColor": @"#45FFFFFF", @"opacity": @0.72 },
            @{ @"id": @"hb6", @"kind": @"key", @"key": @54, @"label": @"6", @"x": @668, @"y": @660, @"w": @54, @"h": @54, @"visibility": @"game", @"swipeable": @YES, @"cornerRadius": @4, @"bgColor": @"#14FFFFFF", @"strokeColor": @"#26FFFFFF", @"pressedBgColor": @"#6638BDF8", @@"textColor": @"#45FFFFFF", @"opacity": @0.72 },
            @{ @"id": @"hb7", @"kind": @"key", @"key": @55, @"label": @"7", @"x": @722, @"y": @660, @"w": @54, @"h": @54, @"visibility": @"game", @"swipeable": @YES, @"cornerRadius": @4, @"bgColor": @"#14FFFFFF", @"strokeColor": @"#26FFFFFF", @"pressedBgColor": @"#6638BDF8", @@"textColor": @"#45FFFFFF", @"opacity": @0.72 },
            @{ @"id": @"hb8", @"kind": @"key", @"key": @56, @"label": @"8", @"x": @776, @"y": @660, @"w": @54, @"h": @54, @"visibility": @"game", @"swipeable": @YES, @"cornerRadius": @4, @"bgColor": @"#14FFFFFF", @"strokeColor": @"#26FFFFFF", @"pressedBgColor": @"#6638BDF8", @"textColor": @"#45FFFFFF", @"opacity": @0.72 },
            @{ @"id": @"hb9", @"kind": @"key", @"key": @57, @"label": @"9", @"x": @830, @"y": @660, @"w": @54, @"h": @54, @"visibility": @"game", @"swipeable": @YES, @"cornerRadius": @4, @"bgColor": @"#14FFFFFF", @"strokeColor": @"#26FFFFFF", @"pressedBgColor": @"#6638BDF8", @@"textColor": @"#45FFFFFF", @"opacity": @0.72 },
            @{ @"id": @"bag", @"kind": @"key", @"key": @69, @"label": @"•••", @"x": @890, @"y": @660, @"w": @54, @"h": @54, @"visibility": @"game", @"cornerRadius": @8, @"bgColor": @"#661E242E", @"strokeColor": @"#66FFFFFF", @"opacity": @0.88 },
        ]
    };
}

// ---------------------------------------------------------------------------
// 虚拟摇杆视图（W/A/S/D 合成 + forwardLock 自动疾跑）
// ---------------------------------------------------------------------------

@interface QuartzJoystickView : UIView
@property (nonatomic, assign) BOOL forwardLockEnabled;
@property (nonatomic, assign) BOOL sunriseMode;
@end

@implementation QuartzJoystickView {
    CGPoint _thumbOffset;
    NSMutableSet<NSNumber *> *_pressedKeys;
    BOOL _forwardLocked;
    void *_activeTouchId;
}

- (instancetype)initWithFrame:(CGRect)frame {
    self = [super initWithFrame:frame];
    if (self) {
        self.backgroundColor = [UIColor clearColor];
        self.opaque = NO;
        _pressedKeys = [NSMutableSet set];
        _forwardLockEnabled = YES;
    }
    return self;
}

- (void)drawRect:(CGRect)rect {
    CGContextRef ctx = UIGraphicsGetCurrentContext();
    if (!ctx) return;
    CGFloat cx = rect.size.width * 0.5;
    CGFloat cy = rect.size.height * 0.5;
    CGFloat r = MIN(cx, cy) * 0.88;

    // 基岩版新触控 + MCPE 风格：圆角方形半透明底盘 + 细腻白边 + 内引导框
    CGRect padRect = CGRectMake(cx - r, cy - r, r * 2, r * 2);
    CGFloat padRadius = MAX(12.0, r * 0.24);
    UIBezierPath *padPath = [UIBezierPath bezierPathWithRoundedRect:padRect cornerRadius:padRadius];
    CGContextSetFillColorWithColor(ctx, [UIColor colorWithRed:0.12 green:0.14 blue:0.18 alpha:0.42].CGColor);
    CGContextAddPath(ctx, padPath.CGPath);
    CGContextFillPath(ctx);
    UIColor *ringStroke = _forwardLocked
        ? [UIColor colorWithRed:0.22 green:0.74 blue:0.97 alpha:0.86]
        : [UIColor colorWithWhite:1.0 alpha:0.38];
    CGContextSetStrokeColorWithColor(ctx, ringStroke.CGColor);
    CGContextSetLineWidth(ctx, 1.6);
    CGContextAddPath(ctx, padPath.CGPath);
    CGContextStrokePath(ctx);

    CGFloat innerR = r * 0.52;
    CGRect innerRect = CGRectMake(cx - innerR, cy - innerR, innerR * 2, innerR * 2);
    UIBezierPath *innerPath = [UIBezierPath bezierPathWithRoundedRect:innerRect cornerRadius:MAX(6.0, innerR * 0.22)];
    CGContextSetStrokeColorWithColor(ctx, [UIColor colorWithWhite:1.0 alpha:0.14].CGColor);
    CGContextSetLineWidth(ctx, 1.0);
    CGContextAddPath(ctx, innerPath.CGPath);
    CGContextStrokePath(ctx);

    // 四向微型三角指示（基岩版方向提示）
    CGFloat triD = r * 0.76;
    CGFloat triS = MAX(4.0, r * 0.085);
    CGContextSetFillColorWithColor(ctx, [UIColor colorWithWhite:1.0 alpha:0.46].CGColor);
    // 上
    CGContextBeginPath(ctx);
    CGContextMoveToPoint(ctx, cx, cy - triD - triS);
    CGContextAddLineToPoint(ctx, cx - triS, cy - triD + triS * 0.6);
    CGContextAddLineToPoint(ctx, cx + triS, cy - triD + triS * 0.6);
    CGContextClosePath(ctx);
    CGContextFillPath(ctx);
    // 下
    CGContextBeginPath(ctx);
    CGContextMoveToPoint(ctx, cx, cy + triD + triS);
    CGContextAddLineToPoint(ctx, cx - triS, cy + triD - triS * 0.6);
    CGContextAddLineToPoint(ctx, cx + triS, cy + triD - triS * 0.6);
    CGContextClosePath(ctx);
    CGContextFillPath(ctx);
    // 左
    CGContextBeginPath(ctx);
    CGContextMoveToPoint(ctx, cx - triD - triS, cy);
    CGContextAddLineToPoint(ctx, cx - triD + triS * 0.6, cy - triS);
    CGContextAddLineToPoint(ctx, cx - triD + triS * 0.6, cy + triS);
    CGContextClosePath(ctx);
    CGContextFillPath(ctx);
    // 右
    CGContextBeginPath(ctx);
    CGContextMoveToPoint(ctx, cx + triD + triS, cy);
    CGContextAddLineToPoint(ctx, cx + triD - triS * 0.6, cy - triS);
    CGContextAddLineToPoint(ctx, cx + triD - triS * 0.6, cy + triS);
    CGContextClosePath(ctx);
    CGContextFillPath(ctx);

    // 基岩新触控圆角方形拇指帽（疾跑锁定呈现天青发光态）
    CGFloat tr = r * 0.34;
    CGFloat tx = cx + _thumbOffset.x;
    CGFloat ty = cy + _thumbOffset.y;
    CGRect thumbRect = CGRectMake(tx - tr, ty - tr, tr * 2, tr * 2);
    UIBezierPath *thumbPath = [UIBezierPath bezierPathWithRoundedRect:thumbRect cornerRadius:MAX(8.0, tr * 0.36)];
    UIColor *thumbCol = _forwardLocked
        ? [UIColor colorWithRed:0.14 green:0.68 blue:0.96 alpha:0.88]
        : [UIColor colorWithRed:0.88 green:0.92 blue:0.96 alpha:0.74];
    CGContextSetFillColorWithColor(ctx, thumbCol.CGColor);
    CGContextAddPath(ctx, thumbPath.CGPath);
    CGContextFillPath(ctx);
    CGContextSetStrokeColorWithColor(ctx, [UIColor colorWithWhite:1.0 alpha:0.72].CGColor);
    CGContextSetLineWidth(ctx, 1.5);
    CGContextAddPath(ctx, thumbPath.CGPath);
    CGContextStrokePath(ctx);
}

- (void)setKey:(int)glfw on:(BOOL)on {
    NSNumber *num = @(glfw);
    BOOL has = [_pressedKeys containsObject:num];
    if (on && !has) {
        [_pressedKeys addObject:num];
        q_ios_send_key(_sunriseMode, glfw, 1);
    } else if (!on && has) {
        [_pressedKeys removeObject:num];
        q_ios_send_key(_sunriseMode, glfw, 0);
    }
}

- (void)updateWithPoint:(CGPoint)pt {
    CGFloat cx = self.bounds.size.width * 0.5;
    CGFloat cy = self.bounds.size.height * 0.5;
    CGFloat r = MAX(1.0, MIN(cx, cy) * 0.86);
    CGFloat dx = pt.x - cx;
    CGFloat dy = pt.y - cy;
    CGFloat dist = hypot(dx, dy);
    if (dist > r) {
        dx = dx / dist * r;
        dy = dy / dist * r;
    }
    _thumbOffset = CGPointMake(dx, dy);
    CGFloat nx = dx / r;
    CGFloat ny = dy / r;
    CGFloat th = 0.35;
    [self setKey:87 on:(ny < -th)]; // W
    [self setKey:83 on:(ny > th)];  // S
    [self setKey:65 on:(nx < -th)]; // A
    [self setKey:68 on:(nx > th)];  // D
    [self setNeedsDisplay];
}

- (void)touchesBegan:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event {
    (void)event;
    if (_activeTouchId != NULL) return;
    UITouch *t = touches.anyObject;
    if (!t) return;
    _activeTouchId = (__bridge void *)t;
    if (_forwardLocked) {
        _forwardLocked = NO;
        [self setKey:341 on:NO]; // Ctrl
    }
    [self updateWithPoint:[t locationInView:self]];
}

- (void)touchesMoved:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event {
    (void)event;
    for (UITouch *t in touches) {
        if ((__bridge void *)t == _activeTouchId) {
            [self updateWithPoint:[t locationInView:self]];
            break;
        }
    }
}

- (void)touchesEnded:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event {
    (void)event;
    for (UITouch *t in touches) {
        if ((__bridge void *)t == _activeTouchId) {
            _activeTouchId = NULL;
            CGFloat cx = self.bounds.size.width * 0.5;
            CGFloat cy = self.bounds.size.height * 0.5;
            CGFloat r = MAX(1.0, MIN(cx, cy) * 0.86);
            CGFloat ny = _thumbOffset.y / r;
            CGFloat nx = _thumbOffset.x / r;
            if (_forwardLockEnabled && ny < -0.88 && fabs(nx) < 0.45) {
                _forwardLocked = YES;
                _thumbOffset = CGPointMake(0, -r * 0.85);
                [self setKey:87 on:YES];
                [self setKey:341 on:YES];
                [self setKey:83 on:NO];
                [self setKey:65 on:NO];
                [self setKey:68 on:NO];
            } else {
                _forwardLocked = NO;
                _thumbOffset = CGPointZero;
                for (NSNumber *k in [_pressedKeys allObjects]) {
                    q_ios_send_key(_sunriseMode, k.intValue, 0);
                }
                [_pressedKeys removeAllObjects];
            }
            [self setNeedsDisplay];
            break;
        }
    }
}

- (void)touchesCancelled:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event {
    [self touchesEnded:touches withEvent:event];
}

@end

// ---------------------------------------------------------------------------
// 高级控件按钮项（支持组合键、切换锁定、触摸穿透、滑动连按、自定义颜色）
// ---------------------------------------------------------------------------

@class QuartzControlButtonView;

@protocol QuartzButtonTouchDelegate <NSObject>
- (void)buttonDidSwipeMove:(QuartzControlButtonView *)btn windowPoint:(CGPoint)winPt deltaX:(CGFloat)dx deltaY:(CGFloat)dy;
- (void)buttonDidSwipeEnd:(QuartzControlButtonView *)btn;
@end

@interface QuartzControlButtonView : UILabel
@property (nonatomic, copy) NSDictionary *spec;
@property (nonatomic, copy) NSString *btnId;
@property (nonatomic, copy) NSString *visMode;
@property (nonatomic, copy, nullable) NSString *layerId;
@property (nonatomic, assign) BOOL isGuiToggle;
@property (nonatomic, assign) BOOL swipeable;
@property (nonatomic, assign) BOOL passThrough;
@property (nonatomic, assign) BOOL toggleMode;
@property (nonatomic, assign) BOOL toggleActive;
@property (nonatomic, copy, nullable) void (^onPressBlock)(void);
@property (nonatomic, copy, nullable) void (^onReleaseBlock)(void);
@property (nonatomic, copy, nullable) void (^onClickBlock)(void);
@property (nonatomic, copy, nullable) void (^onExtraBlock)(void);
@property (nonatomic, copy, nullable) void (^onLongClickBlock)(void);
@property (nonatomic, copy, nullable) void (^onDoubleClickBlock)(void);
@property (nonatomic, weak, nullable) id<QuartzButtonTouchDelegate> touchDelegate;
@end

@implementation QuartzControlButtonView {
    void *_touchId;
    CGPoint _lastWinPt;
    UIColor *_normalBg;
    UIColor *_activeBg;
    UIColor *_normalBorder;
    UIColor *_activeBorder;
    UIColor *_normalText;
    UIColor *_activeText;
    NSTimeInterval _lastDownTs;
    NSUInteger _longToken;
}

- (instancetype)initWithSpec:(NSDictionary *)spec {
    self = [super initWithFrame:CGRectZero];
    if (self) {
        _spec = [spec copy];
        _btnId = [spec[@"id"] isKindOfClass:[NSString class]] ? spec[@"id"] : @"btn";
        _visMode = [spec[@"visibility"] isKindOfClass:[NSString class]] ? spec[@"visibility"] : @"both";
        _layerId = [spec[@"layer"] isKindOfClass:[NSString class]] && [spec[@"layer"] length] > 0 ? spec[@"layer"] : nil;
        _swipeable = [spec[@"swipeable"] boolValue];
        _passThrough = [spec[@"passThrough"] boolValue];
        _toggleMode = [spec[@"toggle"] boolValue] || [spec[@"hold"] boolValue];

        self.userInteractionEnabled = YES;
        self.text = [spec[@"label"] isKindOfClass:[NSString class]] ? spec[@"label"] : @"?";
        self.textAlignment = NSTextAlignmentCenter;
        CGFloat ts = [spec[@"textSize"] isKindOfClass:[NSNumber class]] ? [spec[@"textSize"] doubleValue] : 12.0;
        self.font = [UIFont boldSystemFontOfSize:MAX(7.0, MIN(28.0, ts))];
        self.adjustsFontSizeToFitWidth = YES;
        self.minimumScaleFactor = 0.65;
        self.numberOfLines = 0;
        self.clipsToBounds = YES;

        _normalBg = q_ios_color_from_hex(spec[@"bgColor"]) ?: [UIColor colorWithRed:0.07 green:0.09 blue:0.14 alpha:0.72];
        _activeBg = q_ios_color_from_hex(spec[@"pressedBgColor"]) ?: [UIColor colorWithRed:0.01 green:0.52 blue:0.78 alpha:0.84];
        _normalBorder = q_ios_color_from_hex(spec[@"strokeColor"]) ?: [UIColor colorWithWhite:1.0 alpha:0.32];
        _activeBorder = q_ios_color_from_hex(spec[@"pressedStrokeColor"]) ?: _normalBorder;
        _normalText = q_ios_color_from_hex(spec[@"textColor"]) ?: [UIColor colorWithRed:0.97 green:0.98 blue:0.99 alpha:1.0];
        _activeText = q_ios_color_from_hex(spec[@"pressedTextColor"]) ?: _normalText;

        self.textColor = _normalText;
        self.backgroundColor = _normalBg;
        self.layer.borderColor = _normalBorder.CGColor;
        CGFloat cr = [spec[@"cornerRadius"] isKindOfClass:[NSNumber class]] ? [spec[@"cornerRadius"] doubleValue] : 12.0;
        if ([spec[@"cornerRadii"] isKindOfClass:[NSArray class]] && [(NSArray *)spec[@"cornerRadii"] count] == 4) {
            NSArray *radii = (NSArray *)spec[@"cornerRadii"];
            CGFloat maxR = 0.0;
            CACornerMask mask = 0;
            CGFloat tl = [radii[0] doubleValue], tr = [radii[1] doubleValue], br = [radii[2] doubleValue], bl = [radii[3] doubleValue];
            maxR = MAX(MAX(tl, tr), MAX(br, bl));
            if (tl > 0.1) mask |= kCALayerMinXMinYCorner;
            if (tr > 0.1) mask |= kCALayerMaxXMinYCorner;
            if (br > 0.1) mask |= kCALayerMaxXMaxYCorner;
            if (bl > 0.1) mask |= kCALayerMinXMaxYCorner;
            cr = maxR;
            if (mask != 0) self.layer.maskedCorners = mask;
        }
        CGFloat sw = [spec[@"strokeWidth"] isKindOfClass:[NSNumber class]] ? [spec[@"strokeWidth"] doubleValue] : 1.25;
        self.layer.cornerRadius = MAX(0.0, MIN(48.0, cr));
        self.layer.borderWidth = MAX(0.0, MIN(6.0, sw));
        if ([spec[@"opacity"] isKindOfClass:[NSNumber class]]) {
            self.alpha = MAX(0.1, MIN(1.0, [spec[@"opacity"] doubleValue]));
        }
    }
    return self;
}

- (void)layoutSubviews {
    [super layoutSubviews];
    if ([_spec[@"cornerRadius"] isKindOfClass:[NSNumber class]] && ![_spec[@"cornerRadii"] isKindOfClass:[NSArray class]]) {
        CGFloat specW = MAX(1.0, [_spec[@"w"] doubleValue]);
        CGFloat specH = MAX(1.0, [_spec[@"h"] doubleValue]);
        CGFloat specCr = [_spec[@"cornerRadius"] doubleValue];
        CGFloat minSpec = MIN(specW, specH);
        CGFloat minActual = MIN(self.bounds.size.width, self.bounds.size.height);
        if (minActual > 0.0) {
            if (specCr >= minSpec * 0.45) {
                self.layer.cornerRadius = minActual * 0.5;
            } else {
                self.layer.cornerRadius = MIN(minActual * 0.5, specCr * (minActual / minSpec));
            }
        }
    }
}

- (void)applyVisualActive:(BOOL)active {
    self.backgroundColor = active ? _activeBg : _normalBg;
    self.layer.borderColor = (active ? _activeBorder : _normalBorder).CGColor;
    self.textColor = active ? _activeText : _normalText;
    self.transform = active ? CGAffineTransformMakeScale(0.94, 0.94) : CGAffineTransformIdentity;
}

- (void)touchesBegan:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event {
    (void)event;
    if (_touchId != NULL) return;
    UITouch *t = touches.anyObject;
    if (!t) return;
    _touchId = (__bridge void *)t;
    _lastWinPt = [t locationInView:nil];

    NSTimeInterval now = CACurrentMediaTime();
    if (_onDoubleClickBlock && (now - _lastDownTs) > 0.0 && (now - _lastDownTs) < 0.30) {
        _lastDownTs = 0.0;
        _onDoubleClickBlock();
    } else {
        _lastDownTs = now;
    }

    if (_onLongClickBlock) {
        NSUInteger tok = ++_longToken;
        __weak QuartzControlButtonView *wSelf = self;
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(400 * NSEC_PER_MSEC)), dispatch_get_main_queue(), ^{
            QuartzControlButtonView *s = wSelf;
            if (s && s->_touchId != NULL && s->_longToken == tok && s->_onLongClickBlock) {
                s->_onLongClickBlock();
            }
        });
    }

    if (_onClickBlock) {
        [self applyVisualActive:YES];
        _onClickBlock();
        if (_onExtraBlock) _onExtraBlock();
    } else if (_onPressBlock) {
        [self applyVisualActive:YES];
        _onPressBlock();
        if (_onExtraBlock) _onExtraBlock();
    } else if (_onExtraBlock) {
        [self applyVisualActive:YES];
        _onExtraBlock();
    }
}

- (void)touchesMoved:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event {
    (void)event;
    for (UITouch *t in touches) {
        if ((__bridge void *)t == _touchId) {
            CGPoint winPt = [t locationInView:nil];
            CGFloat dx = winPt.x - _lastWinPt.x;
            CGFloat dy = winPt.y - _lastWinPt.y;
            _lastWinPt = winPt;
            if (_passThrough || _swipeable) {
                [self.touchDelegate buttonDidSwipeMove:self windowPoint:winPt deltaX:dx deltaY:dy];
            }
            break;
        }
    }
}

- (void)touchesEnded:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event {
    (void)event;
    for (UITouch *t in touches) {
        if ((__bridge void *)t == _touchId) {
            _touchId = NULL;
            _longToken++;
            if (_onClickBlock) {
                if (!_toggleMode) {
                    [self applyVisualActive:NO];
                }
            } else {
                if (_swipeable) {
                    [self.touchDelegate buttonDidSwipeEnd:self];
                } else {
                    [self applyVisualActive:NO];
                    if (_onReleaseBlock) _onReleaseBlock();
                }
            }
            break;
        }
    }
}

- (void)touchesCancelled:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event {
    [self touchesEnded:touches withEvent:event];
}

@end

// ---------------------------------------------------------------------------
// QuartzControlsOverlay 主容器
// ---------------------------------------------------------------------------

@interface QuartzControlsOverlay () <QuartzButtonTouchDelegate, UITextFieldDelegate>
@end

@implementation QuartzControlsOverlay {
    NSDictionary *_layout;
    CGFloat _canvasW;
    CGFloat _canvasH;
    NSMutableArray<UIView *> *_items;
    NSMutableDictionary<NSString *, NSNumber *> *_layerVisible;
    BOOL _guiHidden;
    BOOL _sprinting;
    NSTimeInterval _lastWDownAt;
    NSMutableArray<QuartzControlButtonView *> *_mouseToggleButtons;
    __weak QuartzControlButtonView *_activeSwipeBtn;
    UITextField *_hiddenInput;
    UIView *_menuPanel;
    UIButton *_menuBall;
    BOOL _menuBallMoved;
    BOOL _menuOpen;
    BOOL _viewportExact;
    BOOL _hasAttemptedResolve;
    CGSize _lastResolvedSize;
    UIEdgeInsets _lastResolvedSafe;
}

- (instancetype)initWithFrame:(CGRect)frame {
    self = [super initWithFrame:frame];
    if (self) {
        self.backgroundColor = [UIColor clearColor];
        self.opaque = NO;
        self.multipleTouchEnabled = YES;
        _items = [NSMutableArray array];
        _layerVisible = [NSMutableDictionary dictionary];
        _mouseToggleButtons = [NSMutableArray array];
        [self setupHiddenInput];
        [self setupMenuPanel];
        [self setupMenuBall];
        [self reloadLayout];
    }
    return self;
}

/// 空白区域不拦截触摸，透传给底层 QuartzGameSurfaceView 移动视角 / 虚拟鼠标！
- (UIView *)hitTest:(CGPoint)point withEvent:(UIEvent *)event {
    UIView *hit = [super hitTest:point withEvent:event];
    return (hit == self) ? nil : hit;
}

- (void)setupHiddenInput {
    _hiddenInput = [[UITextField alloc] initWithFrame:CGRectMake(0, 0, 1, 1)];
    _hiddenInput.alpha = 0.01;
    _hiddenInput.autocorrectionType = UITextAutocorrectionTypeNo;
    _hiddenInput.autocapitalizationType = UITextAutocapitalizationTypeNone;
    _hiddenInput.returnKeyType = UIReturnKeySend;
    _hiddenInput.delegate = self;
    [self addSubview:_hiddenInput];
}

- (BOOL)textField:(UITextField *)textField shouldChangeCharactersInRange:(NSRange)range replacementString:(NSString *)string {
    (void)textField;
    (void)range;
    if (string.length == 0) {
        q_ios_send_key(_sunriseMode, 259, 1); // Backspace
        q_ios_send_key(_sunriseMode, 259, 0);
    } else if (!_sunriseMode) {
        for (NSUInteger i = 0; i < string.length; i++) {
            unichar ch = [string characterAtIndex:i];
            quartz_bridge_send_char((int)ch, 0);
        }
    }
    return NO;
}

- (BOOL)textFieldShouldReturn:(UITextField *)textField {
    q_ios_send_key(_sunriseMode, 257, 1); // Enter
    q_ios_send_key(_sunriseMode, 257, 0);
    [textField resignFirstResponder];
    return NO;
}

- (void)setupMenuPanel {
    _menuPanel = [[UIView alloc] initWithFrame:CGRectMake(0, 0, 174, 352)];
    _menuPanel.backgroundColor = [UIColor colorWithRed:0.08 green:0.10 blue:0.15 alpha:0.92];
    _menuPanel.layer.cornerRadius = 14;
    _menuPanel.layer.borderWidth = 1.0;
    _menuPanel.layer.borderColor = [UIColor colorWithWhite:1.0 alpha:0.25].CGColor;
    _menuPanel.hidden = YES;

    NSArray<NSArray *> *rows = @[
        @[@"虚拟鼠标开关", @"toggleMouse"],
        @[@"切换操控/菜单模式", @"toggleGrabMode"],
        @[@"触控灵敏度", @"openSens"],
        @[@"唤起软键盘", @"openIme"],
        @[@"MC 截图 (F2)", @"screenshot"],
        @[@"切回启动器", @"minimizeToLauncher"],
        @[@"结束游戏", @"stopGame"],
        @[@"收起菜单", @"closeMenu"]
    ];
    CGFloat y = 10;
    for (NSArray *row in rows) {
        UIButton *b = [UIButton buttonWithType:UIButtonTypeSystem];
        b.frame = CGRectMake(10, y, 148, 36);
        b.backgroundColor = [UIColor colorWithRed:0.14 green:0.19 blue:0.27 alpha:0.9];
        b.layer.cornerRadius = 9;
        b.titleLabel.font = [UIFont boldSystemFontOfSize:13];
        [b setTitleColor:[UIColor whiteColor] forState:UIControlStateNormal];
        [b setTitle:row[0] forState:UIControlStateNormal];
        SEL sel = NSSelectorFromString(row[1]);
        [b addTarget:self action:sel forControlEvents:UIControlEventTouchUpInside];
        [_menuPanel addSubview:b];
        y += 42;
    }
    [self addSubview:_menuPanel];
}

- (void)setupMenuBall {
    _menuBall = [UIButton buttonWithType:UIButtonTypeSystem];
    _menuBall.frame = CGRectMake(0, 0, 40, 40);
    _menuBall.backgroundColor = [UIColor colorWithRed:0.08 green:0.10 blue:0.15 alpha:0.84];
    _menuBall.layer.cornerRadius = 20.0;
    _menuBall.layer.borderWidth = 1.2;
    _menuBall.layer.borderColor = [UIColor colorWithRed:0.38 green:0.53 blue:0.58 alpha:0.65].CGColor;
    _menuBall.titleLabel.font = [UIFont boldSystemFontOfSize:17.0];
    [_menuBall setTitle:@"☰" forState:UIControlStateNormal];
    [_menuBall setTitleColor:[UIColor whiteColor] forState:UIControlStateNormal];
    [_menuBall addTarget:self action:@selector(toggleMenu) forControlEvents:UIControlEventTouchUpInside];
    UIPanGestureRecognizer *pan = [[UIPanGestureRecognizer alloc] initWithTarget:self action:@selector(onMenuBallPan:)];
    [_menuBall addGestureRecognizer:pan];
    [self addSubview:_menuBall];
}

- (void)onMenuBallPan:(UIPanGestureRecognizer *)pan {
    CGPoint delta = [pan translationInView:self];
    [pan setTranslation:CGPointZero inView:self];
    UIEdgeInsets safe = UIEdgeInsetsZero;
    if (@available(iOS 11.0, *)) {
        safe = self.safeAreaInsets;
    }
    CGFloat minX = safe.left + 24.0;
    CGFloat maxX = MAX(minX, self.bounds.size.width - safe.right - 24.0);
    CGFloat minY = safe.top + 24.0;
    CGFloat maxY = MAX(minY, self.bounds.size.height - safe.bottom - 24.0);
    CGPoint c = _menuBall.center;
    c.x = MIN(MAX(minX, c.x + delta.x), maxX);
    c.y = MIN(MAX(minY, c.y + delta.y), maxY);
    _menuBall.center = c;
    _menuBallMoved = YES;
}

- (void)setSunriseMode:(BOOL)sunriseMode {
    _sunriseMode = sunriseMode;
    for (UIView *v in _items) {
        if ([v isKindOfClass:[QuartzJoystickView class]]) {
            ((QuartzJoystickView *)v).sunriseMode = sunriseMode;
        }
    }
}

- (void)toggleMouse {
    BOOL next = ![self.surfaceDelegate quartzIsVirtualMouseEnabled];
    [self.surfaceDelegate quartzSetVirtualMouseEnabled:next];
    q_ios_update_settings(^(NSMutableDictionary *d) {
        d[@"virtualMouseEnabled"] = @(next);
    });
    [self syncVirtualMouseBadge:next];
}

- (void)toggleGrabMode {
    [self closeMenu];
    if ([self.surfaceDelegate respondsToSelector:@selector(quartzToggleManualGrabbed)]) {
        [self.surfaceDelegate quartzToggleManualGrabbed];
    } else {
        [self setGrabbed:!_isGrabbed];
    }
}

- (void)openIme {
    if ([_hiddenInput isFirstResponder]) {
        [_hiddenInput resignFirstResponder];
    } else {
        [_hiddenInput becomeFirstResponder];
    }
}

- (void)screenshot {
    q_ios_send_key(_sunriseMode, 291, 1);
    q_ios_send_key(_sunriseMode, 291, 0);
}

- (void)minimizeToLauncher {
    [self closeMenu];
    quartz_ios_minimize_game_to_launcher();
}

- (void)stopGame {
    [self closeMenu];
    quartz_ios_stop_active_game();
}

- (void)closeMenu {
    _menuOpen = NO;
    _menuPanel.hidden = YES;
}

- (void)toggleMenu {
    _menuOpen = !_menuOpen;
    _menuPanel.hidden = !_menuOpen;
    if (_menuOpen) {
        _menuPanel.center = CGPointMake(self.bounds.size.width * 0.5, self.bounds.size.height * 0.5);
        [self bringSubviewToFront:_menuBall];
    [self bringSubviewToFront:_menuPanel];
    }
}

- (void)openSens {
    [self closeMenu];
    UIViewController *vc = self.window.rootViewController;
    if (!vc) return;
    float look = [self.surfaceDelegate quartzLookSensitivity];
    float cur = [self.surfaceDelegate quartzCursorSensitivity];
    UIAlertController *alert = [UIAlertController alertControllerWithTitle:@"触控灵敏度"
                                                                   message:[NSString stringWithFormat:@"当前：视角 %.2f · 鼠标 %.2f\n选择预设倍率：", look, cur]
                                                            preferredStyle:UIAlertControllerStyleAlert];
    NSArray<NSNumber *> *presets = @[@0.6f, @1.0f, @1.4f, @2.0f];
    for (NSNumber *p in presets) {
        float val = p.floatValue;
        [alert addAction:[UIAlertAction actionWithTitle:[NSString stringWithFormat:@"%.1fx", val]
                                                  style:UIAlertActionStyleDefault
                                                handler:^(UIAlertAction * _Nonnull action) {
            (void)action;
            [self.surfaceDelegate quartzSetLookSensitivity:val];
            [self.surfaceDelegate quartzSetCursorSensitivity:val];
            q_ios_update_settings(^(NSMutableDictionary *d) {
                d[@"lookSensitivity"] = @(val);
                d[@"cursorSensitivity"] = @(val);
            });
        }]];
    }
    [alert addAction:[UIAlertAction actionWithTitle:@"取消" style:UIAlertActionStyleCancel handler:nil]];
    [vc presentViewController:alert animated:YES completion:nil];
}

// ---------------------------------------------------------------------------
// 加载与渲染控件布局
// ---------------------------------------------------------------------------

- (void)reloadLayout {
    [self reloadLayoutAndRequestRelayout:YES];
}

- (void)reloadLayoutAndRequestRelayout:(BOOL)requestLayout {
    for (UIView *v in _items) {
        [v removeFromSuperview];
    }
    [_items removeAllObjects];
    [_layerVisible removeAllObjects];
    [_mouseToggleButtons removeAllObjects];

    NSDictionary *loaded = nil;
    _viewportExact = NO;
    CGFloat uiScale = [UIScreen mainScreen].scale;
    if (uiScale < 1.0) uiScale = 2.0;
    CGFloat bw = self.bounds.size.width * uiScale;
    CGFloat bh = self.bounds.size.height * uiScale;
    if (bw >= 320.0 && bh >= 200.0) {
        UIEdgeInsets safe = UIEdgeInsetsZero;
        if (@available(iOS 11.0, *)) {
            safe = self.safeAreaInsets;
        }
        // 无论激活布局是否为默认 classic（FFI 返回 NULL），均记录已对当前视口完成求值，
        // 防止 layoutSubviews 因 !_viewportExact 死循环反复重建控件卡死 UIKit 主线程。
        _hasAttemptedResolve = YES;
        _lastResolvedSize = self.bounds.size;
        _lastResolvedSafe = safe;
        char *resolvedC = quartz_controls_resolve_active_json(
            (float)bw, (float)bh, (float)uiScale,
            (float)(safe.left * uiScale), (float)(safe.top * uiScale),
            (float)(safe.right * uiScale), (float)(safe.bottom * uiScale)
        );
        if (resolvedC != NULL) {
            NSData *data = [[NSString stringWithUTF8String:resolvedC] dataUsingEncoding:NSUTF8StringEncoding];
            quartz_controls_free_string(resolvedC);
            if (data) {
                id obj = [NSJSONSerialization JSONObjectWithData:data options:0 error:nil];
                if ([obj isKindOfClass:[NSDictionary class]]) {
                    loaded = (NSDictionary *)obj;
                    _viewportExact = YES;
                }
            }
        }
    }
    if (!loaded) {
        NSString *ctrlDir = [q_ios_game_root() stringByAppendingPathComponent:@"controls"];
        NSDictionary *ptr = q_ios_read_json_file([ctrlDir stringByAppendingPathComponent:@"active.json"]);
        NSString *activeId = [ptr[@"id"] isKindOfClass:[NSString class]] ? ptr[@"id"] : nil;
        if (activeId.length > 0 && ![activeId isEqualToString:@"classic"]) {
            loaded = q_ios_read_json_file([ctrlDir stringByAppendingPathComponent:[activeId stringByAppendingString:@".resolved.json"]])
                  ?: q_ios_read_json_file([ctrlDir stringByAppendingPathComponent:[activeId stringByAppendingString:@".json"]]);
        }
    }
    _layout = loaded ?: q_ios_default_layout();

    NSArray *canvas = [_layout[@"canvas"] isKindOfClass:[NSArray class]] ? _layout[@"canvas"] : nil;
    _canvasW = (canvas.count >= 2) ? MAX(320.0, [canvas[0] doubleValue]) : 1280.0;
    _canvasH = (canvas.count >= 2) ? MAX(200.0, [canvas[1] doubleValue]) : 720.0;

    NSArray *layers = [_layout[@"layers"] isKindOfClass:[NSArray class]] ? _layout[@"layers"] : nil;
    for (id obj in layers) {
        if (![obj isKindOfClass:[NSDictionary class]]) continue;
        NSString *lid = obj[@"id"];
        if ([lid isKindOfClass:[NSString class]] && lid.length > 0) {
            BOOL defVis = obj[@"defaultVisible"] ? [obj[@"defaultVisible"] boolValue] : YES;
            _layerVisible[lid] = @(defVis);
        }
    }

    NSArray *buttons = [_layout[@"buttons"] isKindOfClass:[NSArray class]] ? _layout[@"buttons"] : nil;
    for (id obj in buttons) {
        if (![obj isKindOfClass:[NSDictionary class]]) continue;
        UIView *v = [self buildItemFromSpec:obj];
        if (v) {
            [self addSubview:v];
            [_items addObject:v];
        }
    }
    [self bringSubviewToFront:_menuBall];
    [self bringSubviewToFront:_menuPanel];
    if (requestLayout) {
        [self setNeedsLayout];
    }
    [self refreshVisibility];
}

- (UIView * _Nullable)buildItemFromSpec:(NSDictionary *)b {
    NSString *kind = [b[@"kind"] isKindOfClass:[NSString class]] ? b[@"kind"] : @"";
    if ([kind isEqualToString:@"joystick"]) {
        QuartzJoystickView *stick = [[QuartzJoystickView alloc] initWithFrame:CGRectZero];
        stick.forwardLockEnabled = b[@"forwardLock"] ? [b[@"forwardLock"] boolValue] : YES;
        stick.sunriseMode = _sunriseMode;
        stick.tag = 1; // 标识为 spec 载体
        // 将 spec 存在 layer value 中，避免依赖 objc/runtime 头文件
        [stick.layer setValue:b forKey:@"quartzSpec"];
        [stick.layer setValue:([b[@"visibility"] isKindOfClass:[NSString class]] ? b[@"visibility"] : @"game") forKey:@"quartzVis"];
        [stick.layer setValue:b[@"layer"] forKey:@"quartzLayer"];
        return stick;
    }

    QuartzControlButtonView *btn = [[QuartzControlButtonView alloc] initWithSpec:b];
    btn.touchDelegate = self;
    NSArray *extraActions = [b[@"extraActions"] isKindOfClass:[NSArray class]] ? b[@"extraActions"] : nil;
    NSArray *longActions = [b[@"longClickActions"] isKindOfClass:[NSArray class]] ? b[@"longClickActions"] : nil;
    NSArray *doubleActions = [b[@"doubleClickActions"] isKindOfClass:[NSArray class]] ? b[@"doubleClickActions"] : nil;
    if (extraActions.count > 0 || longActions.count > 0 || doubleActions.count > 0) {
        __weak QuartzControlsOverlay *wOverlay = self;
        __weak QuartzControlButtonView *wB = btn;
        if (extraActions.count > 0) {
            btn.onExtraBlock = ^{ [wOverlay executeActionList:extraActions triggerButton:wB]; };
        }
        if (longActions.count > 0) {
            btn.onLongClickBlock = ^{ [wOverlay executeActionList:longActions triggerButton:wB]; };
        }
        if (doubleActions.count > 0) {
            btn.onDoubleClickBlock = ^{ [wOverlay executeActionList:doubleActions triggerButton:wB]; };
        }
    }

    if ([kind isEqualToString:@"key"]) {
        NSMutableArray<NSNumber *> *codes = [NSMutableArray array];
        if ([b[@"keys"] isKindOfClass:[NSArray class]]) {
            for (id k in b[@"keys"]) {
                if ([k isKindOfClass:[NSNumber class]] && [k intValue] >= 32 && [k intValue] <= 348) {
                    [codes addObject:k];
                }
            }
        }
        if (codes.count == 0 && [b[@"key"] isKindOfClass:[NSNumber class]]) {
            int k = [b[@"key"] intValue];
            if (k >= 32 && k <= 348) [codes addObject:@(k)];
        }
        if (codes.count == 0) return nil;

        BOOL dblSprint = [b[@"doubleTapSprint"] boolValue] && codes.count == 1;
        __weak QuartzControlButtonView *wBtn = btn;
        __weak QuartzControlsOverlay *wSelf = self;

        void (^pressAll)(void) = ^{
            QuartzControlsOverlay *s = wSelf;
            BOOL sr = s ? s->_sunriseMode : NO;
            if (dblSprint) {
                NSTimeInterval now = CACurrentMediaTime();
                if (s && !s->_sprinting && (now - s->_lastWDownAt) < 0.30) {
                    s->_sprinting = YES;
                    q_ios_send_key(sr, 341, 1);
                }
                if (s) s->_lastWDownAt = now;
            }
            for (NSNumber *c in codes) q_ios_send_key(sr, c.intValue, 1);
        };
        void (^releaseAll)(void) = ^{
            QuartzControlsOverlay *s = wSelf;
            BOOL sr = s ? s->_sunriseMode : NO;
            for (NSNumber *c in [codes reverseObjectEnumerator]) q_ios_send_key(sr, c.intValue, 0);
            if (dblSprint && s && s->_sprinting) {
                s->_sprinting = NO;
                q_ios_send_key(sr, 341, 0);
            }
        };

        if (btn.toggleMode) {
            btn.onClickBlock = ^{
                QuartzControlButtonView *sb = wBtn;
                if (!sb) return;
                sb.toggleActive = !sb.toggleActive;
                [sb applyVisualActive:sb.toggleActive];
                if (sb.toggleActive) pressAll(); else releaseAll();
            };
        } else {
            btn.onPressBlock = pressAll;
            btn.onReleaseBlock = releaseAll;
        }
        return btn;
    }

    if ([kind isEqualToString:@"mouse"]) {
        int mb = [b[@"mouseButton"] isKindOfClass:[NSNumber class]] ? [b[@"mouseButton"] intValue] : 0;
        NSString *baseLabel = btn.text;
        __weak QuartzControlButtonView *wBtn = btn;
        __weak QuartzControlsOverlay *wSelf = self;
        if (btn.toggleMode) {
            btn.onClickBlock = ^{
                QuartzControlButtonView *sb = wBtn;
                QuartzControlsOverlay *s = wSelf;
                if (!sb) return;
                sb.toggleActive = !sb.toggleActive;
                sb.text = sb.toggleActive ? [baseLabel stringByAppendingString:@"·开"] : baseLabel;
                [sb applyVisualActive:sb.toggleActive];
                q_ios_send_mouse(s ? s->_sunriseMode : NO, mb, sb.toggleActive ? 1 : 0);
            };
        } else {
            btn.onPressBlock = ^{ QuartzControlsOverlay *s = wSelf; q_ios_send_mouse(s ? s->_sunriseMode : NO, mb, 1); };
            btn.onReleaseBlock = ^{ QuartzControlsOverlay *s = wSelf; q_ios_send_mouse(s ? s->_sunriseMode : NO, mb, 0); };
        }
        return btn;
    }

    if ([kind isEqualToString:@"scroll"]) {
        double delta = [b[@"scrollDelta"] isKindOfClass:[NSNumber class]] ? [b[@"scrollDelta"] doubleValue] : 1.0;
        __weak QuartzControlsOverlay *wSelf = self;
        btn.onClickBlock = ^{ QuartzControlsOverlay *s = wSelf; q_ios_send_scroll(s ? s->_sunriseMode : NO, 0.0, delta); };
        return btn;
    }

    if ([kind isEqualToString:@"label"]) {
        btn.userInteractionEnabled = NO;
        return btn;
    }

    NSMutableArray<NSString *> *targets = [NSMutableArray array];
    if ([b[@"targetLayers"] isKindOfClass:[NSArray class]]) {
        for (id t in (NSArray *)b[@"targetLayers"]) {
            if ([t isKindOfClass:[NSString class]] && [(NSString *)t length] > 0) {
                [targets addObject:(NSString *)t];
            }
        }
    }
    NSString *singleTarget = [b[@"targetLayer"] isKindOfClass:[NSString class]] ? b[@"targetLayer"] : @"";
    if (singleTarget.length > 0 && ![targets containsObject:singleTarget]) {
        [targets addObject:singleTarget];
    }

    if ([kind isEqualToString:@"drawer"]) {
        __weak QuartzControlsOverlay *wSelf = self;
        __weak QuartzControlButtonView *wBtn = btn;
        btn.onClickBlock = ^{
            QuartzControlsOverlay *s = wSelf;
            if (!s || targets.count == 0) return;
            for (NSString *t in targets) {
                BOOL cur = s->_layerVisible[t] ? [s->_layerVisible[t] boolValue] : NO;
                s->_layerVisible[t] = @(!cur);
            }
            BOOL active = [s->_layerVisible[targets[0]] boolValue];
            wBtn.toggleActive = active;
            [wBtn applyVisualActive:active];
            [s refreshVisibility];
        };
        return btn;
    }

    if ([kind isEqualToString:@"special"]) {
        NSString *act = [b[@"action"] isKindOfClass:[NSString class]] ? b[@"action"] : @"";
        __weak QuartzControlsOverlay *wSelf = self;
        __weak QuartzControlButtonView *wBtn = btn;
        if ([act isEqualToString:@"mouse_toggle"]) {
            [_mouseToggleButtons addObject:btn];
            BOOL vmOn = self.surfaceDelegate ? [self.surfaceDelegate quartzIsVirtualMouseEnabled] : YES;
            btn.toggleActive = vmOn;
            btn.text = vmOn ? [btn.text stringByAppendingString:@"·开"] : [btn.text stringByAppendingString:@"·关"];
            [btn applyVisualActive:vmOn];
            btn.onClickBlock = ^{ [wSelf toggleMouse]; };
        } else if ([act isEqualToString:@"ime"]) {
            btn.onClickBlock = ^{ [wSelf openIme]; };
        } else if ([act isEqualToString:@"sensitivity"]) {
            btn.onClickBlock = ^{ [wSelf openSens]; };
        } else if ([act isEqualToString:@"menu"]) {
            btn.onClickBlock = ^{ [wSelf toggleMenu]; };
        } else if ([act isEqualToString:@"pick"]) {
            btn.onClickBlock = ^{
                QuartzControlsOverlay *s = wSelf;
                BOOL sr = s ? s->_sunriseMode : NO;
                q_ios_send_mouse(sr, 2, 1);
                q_ios_send_mouse(sr, 2, 0);
            };
        } else if ([act isEqualToString:@"sprint"]) {
            btn.onClickBlock = ^{
                QuartzControlsOverlay *s = wSelf;
                QuartzControlButtonView *sb = wBtn;
                if (!s || !sb) return;
                s->_sprinting = !s->_sprinting;
                sb.toggleActive = s->_sprinting;
                sb.text = s->_sprinting ? @"疾跑中" : @"疾跑";
                [sb applyVisualActive:s->_sprinting];
                q_ios_send_key(s->_sunriseMode, 341, s->_sprinting ? 1 : 0);
            };
        } else if ([act isEqualToString:@"gui_toggle"]) {
            btn.isGuiToggle = YES;
            btn.onClickBlock = ^{
                QuartzControlsOverlay *s = wSelf;
                QuartzControlButtonView *sb = wBtn;
                if (!s || !sb) return;
                s->_guiHidden = !s->_guiHidden;
                sb.toggleActive = s->_guiHidden;
                [sb applyVisualActive:s->_guiHidden];
                [s refreshVisibility];
            };
        } else if ([act isEqualToString:@"send_text"]) {
            NSString *txt = [b[@"text"] isKindOfClass:[NSString class]] ? b[@"text"] : @"";
            BOOL enter = b[@"sendEnter"] ? [b[@"sendEnter"] boolValue] : YES;
            btn.onClickBlock = ^{ [wSelf sendQuickText:txt sendEnter:enter]; };
        } else if ([act isEqualToString:@"layer_toggle"]) {
            btn.onClickBlock = ^{
                QuartzControlsOverlay *s = wSelf;
                if (!s || targets.count == 0) return;
                for (NSString *t in targets) {
                    BOOL cur = s->_layerVisible[t] ? [s->_layerVisible[t] boolValue] : NO;
                    s->_layerVisible[t] = @(!cur);
                }
                BOOL active = [s->_layerVisible[targets[0]] boolValue];
                wBtn.toggleActive = active;
                [wBtn applyVisualActive:active];
                [s refreshVisibility];
            };
        }
        return btn;
    }

    return nil;
}

- (void)executeActionList:(NSArray *)actions triggerButton:(QuartzControlButtonView *)btn {
    if (![actions isKindOfClass:[NSArray class]] || actions.count == 0) return;
    for (id item in actions) {
        if (![item isKindOfClass:[NSDictionary class]]) continue;
        NSDictionary *a = (NSDictionary *)item;
        NSString *type = [a[@"type"] isKindOfClass:[NSString class]] ? a[@"type"] : @"";
        if ([type isEqualToString:@"key"]) {
            NSArray *ks = [a[@"keys"] isKindOfClass:[NSArray class]] ? a[@"keys"] : nil;
            if (ks.count == 0) continue;
            BOOL sr = _sunriseMode;
            for (id k in ks) {
                if ([k isKindOfClass:[NSNumber class]]) q_ios_send_key(sr, [k intValue], 1);
            }
            dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(45 * NSEC_PER_MSEC)), dispatch_get_main_queue(), ^{
                for (NSInteger i = (NSInteger)ks.count - 1; i >= 0; i--) {
                    id k = ks[i];
                    if ([k isKindOfClass:[NSNumber class]]) q_ios_send_key(sr, [k intValue], 0);
                }
            });
        } else if ([type isEqualToString:@"mouse"]) {
            int mb = [a[@"button"] isKindOfClass:[NSNumber class]] ? [a[@"button"] intValue] : 0;
            BOOL sr = _sunriseMode;
            q_ios_send_mouse(sr, mb, 1);
            dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(45 * NSEC_PER_MSEC)), dispatch_get_main_queue(), ^{
                q_ios_send_mouse(sr, mb, 0);
            });
        } else if ([type isEqualToString:@"scroll"]) {
            double delta = [a[@"delta"] isKindOfClass:[NSNumber class]] ? [a[@"delta"] doubleValue] : 1.0;
            q_ios_send_scroll(_sunriseMode, 0.0, delta);
        } else if ([type isEqualToString:@"sendText"]) {
            NSString *txt = [a[@"text"] isKindOfClass:[NSString class]] ? a[@"text"] : @"";
            BOOL enter = a[@"sendEnter"] ? [a[@"sendEnter"] boolValue] : YES;
            [self sendQuickText:txt sendEnter:enter];
        } else if ([type isEqualToString:@"toggleLayers"]) {
            NSArray *layers = [a[@"layers"] isKindOfClass:[NSArray class]] ? a[@"layers"] : nil;
            if (layers.count > 0) {
                BOOL changed = NO;
                for (id lid in layers) {
                    if ([lid isKindOfClass:[NSString class]] && [(NSString *)lid length] > 0) {
                        NSString *k = (NSString *)lid;
                        BOOL cur = _layerVisible[k] ? [_layerVisible[k] boolValue] : NO;
                        _layerVisible[k] = @(!cur);
                        changed = YES;
                    }
                }
                if (changed) [self refreshVisibility];
            }
        } else if ([type isEqualToString:@"special"]) {
            NSString *act = [a[@"action"] isKindOfClass:[NSString class]] ? a[@"action"] : @"";
            if ([act isEqualToString:@"ime"]) [self openIme];
            else if ([act isEqualToString:@"sensitivity"]) [self openSens];
            else if ([act isEqualToString:@"menu"]) [self toggleMenu];
            else if ([act isEqualToString:@"mouse_toggle"]) [self toggleMouse];
            else if ([act isEqualToString:@"pick"]) {
                q_ios_send_mouse(_sunriseMode, 2, 1);
                q_ios_send_mouse(_sunriseMode, 2, 0);
            } else if ([act isEqualToString:@"sprint"]) {
                _sprinting = !_sprinting;
                if (btn) {
                    btn.toggleActive = _sprinting;
                    [btn applyVisualActive:_sprinting];
                }
                q_ios_send_key(_sunriseMode, 341, _sprinting ? 1 : 0);
            } else if ([act isEqualToString:@"gui_toggle"]) {
                _guiHidden = !_guiHidden;
                [self refreshVisibility];
            }
        }
    }
}

- (void)sendQuickText:(NSString *)text sendEnter:(BOOL)sendEnter {
    if (text.length == 0) return;
    void (^sendChars)(void) = ^{
        for (NSUInteger i = 0; i < text.length; i++) {
            quartz_bridge_send_char((int)[text characterAtIndex:i], 0);
        }
        if (sendEnter) {
            dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(40 * NSEC_PER_MSEC)), dispatch_get_main_queue(), ^{
                quartz_bridge_send_key(257, 0, 1, 0);
                quartz_bridge_send_key(257, 0, 0, 0);
            });
        }
    };
    if (_isGrabbed) {
        quartz_bridge_send_key(84, 0, 1, 0);
        quartz_bridge_send_key(84, 0, 0, 0);
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(75 * NSEC_PER_MSEC)), dispatch_get_main_queue(), sendChars);
    } else {
        sendChars();
    }
}

// ---------------------------------------------------------------------------
// 布局三区锚定（与 Android GameControls.kt 1:1 对齐）
// ---------------------------------------------------------------------------

- (void)layoutSubviews {
    [super layoutSubviews];
    UIEdgeInsets safe = UIEdgeInsetsZero;
    if (@available(iOS 11.0, *)) {
        safe = self.safeAreaInsets;
    }
    if (_menuBall && !_menuBallMoved && self.bounds.size.width > 80.0 && self.bounds.size.height > 80.0) {
        CGFloat bx = MAX(safe.left + 24.0, self.bounds.size.width - safe.right - 28.0);
        CGFloat by = self.bounds.size.height * 0.5;
        _menuBall.center = CGPointMake(bx, by);
    }
    if (self.bounds.size.width >= 320.0 && self.bounds.size.height >= 200.0) {
        BOOL sizeChanged = fabs(self.bounds.size.width - _lastResolvedSize.width) > 1.0
            || fabs(self.bounds.size.height - _lastResolvedSize.height) > 1.0
            || !UIEdgeInsetsEqualToEdgeInsets(safe, _lastResolvedSafe);
        if (!_hasAttemptedResolve || sizeChanged) {
            // 不再 setNeedsLayout / return，重建后在本趟 layoutSubviews 直接排布全部按钮。
            [self reloadLayoutAndRequestRelayout:NO];
        }
    }

    CGFloat uiScale = [UIScreen mainScreen].scale;
    if (uiScale < 1.0) uiScale = 2.0;

    if (_viewportExact) {
        for (UIView *v in _items) {
            NSDictionary *spec = [v isKindOfClass:[QuartzControlButtonView class]]
                ? ((QuartzControlButtonView *)v).spec
                : (NSDictionary *)[v.layer valueForKey:@"quartzSpec"];
            if (!spec) continue;
            CGFloat x = [spec[@"x"] doubleValue] / uiScale;
            CGFloat y = [spec[@"y"] doubleValue] / uiScale;
            CGFloat minDim = v.userInteractionEnabled ? 16.0 : 1.0;
            CGFloat w = MAX(minDim, [spec[@"w"] doubleValue] / uiScale);
            CGFloat h = MAX(minDim, [spec[@"h"] doubleValue] / uiScale);
            v.frame = CGRectMake(x, y, w, h);
        }
        return;
    }

    CGFloat contentX = safe.left;
    CGFloat contentY = safe.top;
    CGFloat contentW = MAX(1.0, self.bounds.size.width - safe.left - safe.right);
    CGFloat contentH = MAX(1.0, self.bounds.size.height - safe.top - safe.bottom);
    CGFloat scale = MIN(contentW / _canvasW, contentH / _canvasH);
    CGFloat hOffset = MAX(0.0, (contentW - _canvasW * scale) * 0.5);

    for (UIView *v in _items) {
        NSDictionary *spec = [v isKindOfClass:[QuartzControlButtonView class]]
            ? ((QuartzControlButtonView *)v).spec
            : (NSDictionary *)[v.layer valueForKey:@"quartzSpec"];
        if (!spec) continue;
        CGFloat x = [spec[@"x"] doubleValue];
        CGFloat y = [spec[@"y"] doubleValue];
        CGFloat w = MAX(22.0, [spec[@"w"] doubleValue]);
        CGFloat h = MAX(22.0, [spec[@"h"] doubleValue]);

        CGFloat sw = MAX(26.0, w * scale);
        CGFloat sh = MAX(26.0, h * scale);
        CGFloat center = x + w * 0.5;
        CGFloat px;
        if (center < _canvasW * 0.25) {
            px = x * scale;
        } else if (center > _canvasW * 0.75) {
            px = MAX(0.0, MIN(contentW - sw, contentW - (_canvasW - x) * scale));
        } else {
            px = hOffset + x * scale;
        }
        CGFloat py = (y + h >= _canvasH * 0.85)
            ? MAX(0.0, MIN(contentH - sh, contentH - (_canvasH - y) * scale))
            : MAX(0.0, y * scale);

        v.frame = CGRectMake(contentX + px, contentY + py, sw, sh);
    }
}

- (void)setGrabbed:(BOOL)grabbed {
    if (_isGrabbed == grabbed) return;
    _isGrabbed = grabbed;
    [self refreshVisibility];
}

- (void)syncVirtualMouseBadge:(BOOL)enabled {
    for (QuartzControlButtonView *btn in _mouseToggleButtons) {
        NSString *base = [btn.spec[@"label"] isKindOfClass:[NSString class]] ? btn.spec[@"label"] : @"鼠标";
        btn.toggleActive = enabled;
        btn.text = enabled ? [base stringByAppendingString:@"·开"] : [base stringByAppendingString:@"·关"];
        [btn applyVisualActive:enabled];
    }
}

- (void)refreshVisibility {
    for (UIView *v in _items) {
        NSString *vis = @"both";
        NSString *lid = nil;
        BOOL isGuiToggle = NO;
        if ([v isKindOfClass:[QuartzControlButtonView class]]) {
            QuartzControlButtonView *b = (QuartzControlButtonView *)v;
            vis = b.visMode;
            lid = b.layerId;
            isGuiToggle = b.isGuiToggle;
        } else {
            vis = [v.layer valueForKey:@"quartzVis"] ?: @"game";
            lid = [v.layer valueForKey:@"quartzLayer"];
        }
        if (_guiHidden && !isGuiToggle) {
            v.hidden = YES;
            continue;
        }
        BOOL layerOk = (lid == nil) || (_layerVisible[lid] ? [_layerVisible[lid] boolValue] : YES);
        BOOL modeOk = [vis isEqualToString:@"menu"] ? !_isGrabbed : ([vis isEqualToString:@"game"] ? _isGrabbed : YES);
        v.hidden = !(layerOk && modeOk);
    }
}

#pragma mark - QuartzButtonTouchDelegate

- (void)buttonDidSwipeMove:(QuartzControlButtonView *)btn windowPoint:(CGPoint)winPt deltaX:(CGFloat)dx deltaY:(CGFloat)dy {
    if (btn.passThrough && (dx != 0 || dy != 0)) {
        [self.surfaceDelegate quartzDispatchPassThroughDeltaX:dx deltaY:dy];
    }
    if (btn.swipeable) {
        if (!_activeSwipeBtn) _activeSwipeBtn = btn;
        for (UIView *v in _items) {
            if (![v isKindOfClass:[QuartzControlButtonView class]] || v.hidden) continue;
            QuartzControlButtonView *cand = (QuartzControlButtonView *)v;
            if (!cand.swipeable) continue;
            CGPoint local = [cand convertPoint:winPt fromView:nil];
            if (CGRectContainsPoint(cand.bounds, local)) {
                if (cand != _activeSwipeBtn) {
                    [_activeSwipeBtn applyVisualActive:NO];
                    if (_activeSwipeBtn.onReleaseBlock) _activeSwipeBtn.onReleaseBlock();
                    _activeSwipeBtn = cand;
                    [cand applyVisualActive:YES];
                    if (cand.onPressBlock) cand.onPressBlock();
                }
                break;
            }
        }
    }
}

- (void)buttonDidSwipeEnd:(QuartzControlButtonView *)btn {
    QuartzControlButtonView *target = _activeSwipeBtn ?: btn;
    [target applyVisualActive:NO];
    if (target.onReleaseBlock) target.onReleaseBlock();
    _activeSwipeBtn = nil;
}

@end
