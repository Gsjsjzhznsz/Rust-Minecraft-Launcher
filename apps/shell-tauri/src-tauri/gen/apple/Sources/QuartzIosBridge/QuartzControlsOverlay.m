#import <mach/mach.h>
#import "QuartzControlsOverlay.h"
#import "QuartzIosBridge.h"
#import "QuartzGameController.h"
#import <QuartzCore/QuartzCore.h>
#import <objc/message.h>
#include <dlfcn.h>

extern void quartz_bridge_send_cursor_pos(float x, float y);
extern void quartz_bridge_send_mouse_button(int button, int action, int mods);
extern void quartz_bridge_send_key(int key, int scancode, int action, int mods);
extern void quartz_bridge_send_char(int codepoint, int mods);
extern void quartz_bridge_send_scroll(double dx, double dy);
extern CFTimeInterval quartz_ios_last_gcmouse_scroll_ts(void);
extern void quartz_ios_get_scroll_config(float *outSpeed, BOOL *outInvert);
extern void *quartz_sunrise_ui_sym(const char *name);
static void q_ios_sunrise_send_key_dyn(const char *name, int pressed) {
    typedef void (*fn_t)(const char *, int);
    fn_t fn = (fn_t)quartz_sunrise_ui_sym("sunrise_embed_key");
    if (fn && name) fn(name, pressed);
}
static void q_ios_sunrise_send_scroll_dyn(float x, float y, float steps) {
    typedef void (*fn_t)(float, float, float);
    fn_t fn = (fn_t)quartz_sunrise_ui_sym("sunrise_embed_scroll");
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
        case 266: return "key.keyboard.page.up";
        case 267: return "key.keyboard.page.down";
        case 280: return "key.keyboard.caps.lock";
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
    fn_t fn = (fn_t)quartz_sunrise_ui_sym("sunrise_embed_mouse");
    if (fn) fn(button, pressed);
}

static void q_ios_send_key_mods(BOOL sunriseMode, int key, int action, int mods) {
    if (sunriseMode) {
        const char *name = q_ios_glfw_to_sunrise_name(key);
        if (name) q_ios_sunrise_send_key_dyn(name, action ? 1 : 0);
    } else if (quartz_ios_sdl3_is_active()) {
        quartz_ios_sdl3_send_key(key, action);
    } else {
        quartz_bridge_send_key(key, 0, action, mods);
    }
}

static void q_ios_send_key(BOOL sunriseMode, int key, int action) {
    q_ios_send_key_mods(sunriseMode, key, action, 0);
}

static void q_ios_send_mouse(BOOL sunriseMode, int button, int action) {
    if (sunriseMode) {
        q_ios_sunrise_send_mouse_dyn(button, action ? 1 : 0);
    } else if (quartz_ios_sdl3_is_active()) {
        quartz_ios_sdl3_send_mouse_button(button, action);
    } else {
        quartz_bridge_send_mouse_button(button, action, 0);
    }
}

static void q_ios_send_scroll(BOOL sunriseMode, double dx, double dy) {
    if (sunriseMode) {
        // Negative coordinates signal embed_scroll to preserve the current pointer position.
        q_ios_sunrise_send_scroll_dyn(-1.0f, -1.0f, (float)dy);
    } else if (quartz_ios_sdl3_is_active()) {
        quartz_ios_sdl3_send_scroll(dx, dy);
    } else {
        quartz_bridge_send_scroll(dx, dy);
    }
}

void quartz_ios_input_send_key(BOOL sunriseMode, int glfwKey, int action) {
    q_ios_send_key_mods(sunriseMode, glfwKey, action, 0);
}
void quartz_ios_input_send_key_mods(BOOL sunriseMode, int glfwKey, int action, int mods) {
    q_ios_send_key_mods(sunriseMode, glfwKey, action, mods);
}
void quartz_ios_input_send_mouse(BOOL sunriseMode, int glfwButton, int action) {
    q_ios_send_mouse(sunriseMode, glfwButton, action);
}
void quartz_ios_input_send_scroll(BOOL sunriseMode, double dx, double dy) {
    q_ios_send_scroll(sunriseMode, dx, dy);
}

static void q_ios_send_text(BOOL sunriseMode, NSString *text);

void quartz_ios_input_send_text(BOOL sunriseMode, NSString *text) {
    q_ios_send_text(sunriseMode, text);
}

static void q_ios_send_text(BOOL sunriseMode, NSString *text) {
    if (sunriseMode || text.length == 0) return;
    if (quartz_ios_sdl3_is_active()) {
        const char *utf8 = [text UTF8String];
        if (utf8) quartz_ios_sdl3_send_text(utf8);
    } else {
        for (NSUInteger i = 0; i < text.length; i++) {
            quartz_bridge_send_char((int)[text characterAtIndex:i], 0);
        }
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
            @{ @"id": @"hb1", @"kind": @"key", @"key": @49, @"label": @"1", @"x": @398, @"y": @660, @"w": @54, @"h": @54, @"visibility": @"game", @"swipeable": @YES, @"cornerRadius": @4, @"bgColor": @"#14FFFFFF", @"strokeColor": @"#26FFFFFF", @"pressedBgColor": @"#6638BDF8", @"textColor": @"#45FFFFFF", @"opacity": @0.72 },
            @{ @"id": @"hb2", @"kind": @"key", @"key": @50, @"label": @"2", @"x": @452, @"y": @660, @"w": @54, @"h": @54, @"visibility": @"game", @"swipeable": @YES, @"cornerRadius": @4, @"bgColor": @"#14FFFFFF", @"strokeColor": @"#26FFFFFF", @"pressedBgColor": @"#6638BDF8", @"textColor": @"#45FFFFFF", @"opacity": @0.72 },
            @{ @"id": @"hb3", @"kind": @"key", @"key": @51, @"label": @"3", @"x": @506, @"y": @660, @"w": @54, @"h": @54, @"visibility": @"game", @"swipeable": @YES, @"cornerRadius": @4, @"bgColor": @"#14FFFFFF", @"strokeColor": @"#26FFFFFF", @"pressedBgColor": @"#6638BDF8", @"textColor": @"#45FFFFFF", @"opacity": @0.72 },
            @{ @"id": @"hb4", @"kind": @"key", @"key": @52, @"label": @"4", @"x": @560, @"y": @660, @"w": @54, @"h": @54, @"visibility": @"game", @"swipeable": @YES, @"cornerRadius": @4, @"bgColor": @"#14FFFFFF", @"strokeColor": @"#26FFFFFF", @"pressedBgColor": @"#6638BDF8", @"textColor": @"#45FFFFFF", @"opacity": @0.72 },
            @{ @"id": @"hb5", @"kind": @"key", @"key": @53, @"label": @"5", @"x": @614, @"y": @660, @"w": @54, @"h": @54, @"visibility": @"game", @"swipeable": @YES, @"cornerRadius": @4, @"bgColor": @"#14FFFFFF", @"strokeColor": @"#26FFFFFF", @"pressedBgColor": @"#6638BDF8", @"textColor": @"#45FFFFFF", @"opacity": @0.72 },
            @{ @"id": @"hb6", @"kind": @"key", @"key": @54, @"label": @"6", @"x": @668, @"y": @660, @"w": @54, @"h": @54, @"visibility": @"game", @"swipeable": @YES, @"cornerRadius": @4, @"bgColor": @"#14FFFFFF", @"strokeColor": @"#26FFFFFF", @"pressedBgColor": @"#6638BDF8", @"textColor": @"#45FFFFFF", @"opacity": @0.72 },
            @{ @"id": @"hb7", @"kind": @"key", @"key": @55, @"label": @"7", @"x": @722, @"y": @660, @"w": @54, @"h": @54, @"visibility": @"game", @"swipeable": @YES, @"cornerRadius": @4, @"bgColor": @"#14FFFFFF", @"strokeColor": @"#26FFFFFF", @"pressedBgColor": @"#6638BDF8", @"textColor": @"#45FFFFFF", @"opacity": @0.72 },
            @{ @"id": @"hb8", @"kind": @"key", @"key": @56, @"label": @"8", @"x": @776, @"y": @660, @"w": @54, @"h": @54, @"visibility": @"game", @"swipeable": @YES, @"cornerRadius": @4, @"bgColor": @"#14FFFFFF", @"strokeColor": @"#26FFFFFF", @"pressedBgColor": @"#6638BDF8", @"textColor": @"#45FFFFFF", @"opacity": @0.72 },
            @{ @"id": @"hb9", @"kind": @"key", @"key": @57, @"label": @"9", @"x": @830, @"y": @660, @"w": @54, @"h": @54, @"visibility": @"game", @"swipeable": @YES, @"cornerRadius": @4, @"bgColor": @"#14FFFFFF", @"strokeColor": @"#26FFFFFF", @"pressedBgColor": @"#6638BDF8", @"textColor": @"#45FFFFFF", @"opacity": @0.72 },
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
// QuartzFloatingBallView — 极简描边石英晶体悬浮球（v0.3.0）
// ---------------------------------------------------------------------------

@interface QuartzFloatingBallView : UIView
@property (nonatomic, assign) BOOL menuOpen;
@property (nonatomic, assign) BOOL locked;
@property (nonatomic, assign) BOOL controlsHidden;
@end

static UIVisualEffectView *q_ios_make_glass_view(CGRect frame, CGFloat cornerRadius, CGFloat fallbackTintAlpha) {
    UIVisualEffect *effect = nil;
    if (@available(iOS 26.0, *)) {
        Class glassCls = NSClassFromString(@"UIGlassEffect");
        if (glassCls) {
            SEL sel = NSSelectorFromString(@"effectWithStyle:");
            if ([glassCls respondsToSelector:sel]) {
                // UIGlassEffectStyleRegular == 0
                id (*msgSendStyle)(id, SEL, NSInteger) = (id (*)(id, SEL, NSInteger))objc_msgSend;
                effect = msgSendStyle(glassCls, sel, 0);
            }
            if (!effect) {
                effect = [[glassCls alloc] init];
            }
            if (effect) {
                SEL interactiveSel = NSSelectorFromString(@"setInteractive:");
                if ([effect respondsToSelector:interactiveSel]) {
                    void (*msgSendBool)(id, SEL, BOOL) = (void (*)(id, SEL, BOOL))objc_msgSend;
                    msgSendBool(effect, interactiveSel, YES);
                }
            }
        }
    }
    if (!effect) {
        effect = [UIBlurEffect effectWithStyle:UIBlurEffectStyleSystemUltraThinMaterialDark];
    }
    UIVisualEffectView *v = [[UIVisualEffectView alloc] initWithEffect:effect];
    v.frame = frame;
    v.autoresizingMask = UIViewAutoresizingFlexibleWidth | UIViewAutoresizingFlexibleHeight;
    v.userInteractionEnabled = NO;
    v.layer.cornerRadius = cornerRadius;
    v.clipsToBounds = YES;
    if (fallbackTintAlpha > 0.0) {
        v.contentView.backgroundColor = [UIColor colorWithRed:0.055 green:0.063 blue:0.086 alpha:fallbackTintAlpha];
    }
    return v;
}

@implementation QuartzFloatingBallView {
    CAShapeLayer *_ringLayer;
    CAShapeLayer *_iconLayer;
    CAShapeLayer *_facetLayer;
    CAShapeLayer *_dotLayer;
}

- (instancetype)initWithFrame:(CGRect)frame {
    self = [super initWithFrame:frame];
    if (self) {
        self.backgroundColor = [UIColor clearColor];
        self.layer.cornerRadius = frame.size.width * 0.5;
        self.clipsToBounds = NO;
        UIVisualEffectView *ballGlass = q_ios_make_glass_view(self.bounds, frame.size.width * 0.5, 0.22);
        [self insertSubview:ballGlass atIndex:0];

        _ringLayer = [CAShapeLayer layer];
        _ringLayer.fillColor = [UIColor clearColor].CGColor;
        _ringLayer.lineWidth = 1.25;
        [self.layer addSublayer:_ringLayer];

        _facetLayer = [CAShapeLayer layer];
        _facetLayer.fillColor = [UIColor clearColor].CGColor;
        _facetLayer.strokeColor = [UIColor colorWithRed:0.58 green:0.64 blue:0.72 alpha:0.46].CGColor;
        _facetLayer.lineWidth = 1.0;
        _facetLayer.lineCap = kCALineCapRound;
        [self.layer addSublayer:_facetLayer];

        _iconLayer = [CAShapeLayer layer];
        _iconLayer.fillColor = [UIColor clearColor].CGColor;
        _iconLayer.lineWidth = 1.55;
        _iconLayer.lineCap = kCALineCapRound;
        _iconLayer.lineJoin = kCALineJoinRound;
        [self.layer addSublayer:_iconLayer];

        _dotLayer = [CAShapeLayer layer];
        _dotLayer.strokeColor = [UIColor clearColor].CGColor;
        [self.layer addSublayer:_dotLayer];
    }
    return self;
}

- (void)setMenuOpen:(BOOL)menuOpen {
    if (_menuOpen == menuOpen) return;
    _menuOpen = menuOpen;
    [self redrawVector];
}

- (void)setLocked:(BOOL)locked {
    if (_locked == locked) return;
    _locked = locked;
    [self redrawVector];
}

- (void)setControlsHidden:(BOOL)controlsHidden {
    if (_controlsHidden == controlsHidden) return;
    _controlsHidden = controlsHidden;
    [self redrawVector];
}

- (void)layoutSubviews {
    [super layoutSubviews];
    self.layer.cornerRadius = MIN(self.bounds.size.width, self.bounds.size.height) * 0.5;
    [self redrawVector];
}

- (void)redrawVector {
    CGFloat w = self.bounds.size.width;
    CGFloat h = self.bounds.size.height;
    if (w < 8.0 || h < 8.0) return;
    CGFloat cx = w * 0.5;
    CGFloat cy = h * 0.5;
    CGFloat r = MIN(cx, cy) - 1.5;

    _ringLayer.path = [UIBezierPath bezierPathWithOvalInRect:CGRectMake(cx - r, cy - r, r * 2.0, r * 2.0)].CGPath;
    _ringLayer.strokeColor = _menuOpen
        ? [UIColor colorWithRed:0.22 green:0.74 blue:0.97 alpha:0.85].CGColor
        : [UIColor colorWithWhite:1.0 alpha:0.30].CGColor;

    _iconLayer.strokeColor = _menuOpen
        ? [UIColor colorWithRed:0.49 green:0.83 blue:0.99 alpha:1.0].CGColor
        : [UIColor colorWithRed:0.89 green:0.91 blue:0.94 alpha:1.0].CGColor;

    if (_menuOpen) {
        CGFloat d = r * 0.34;
        UIBezierPath *xPath = [UIBezierPath bezierPath];
        [xPath moveToPoint:CGPointMake(cx - d, cy - d)];
        [xPath addLineToPoint:CGPointMake(cx + d, cy + d)];
        [xPath moveToPoint:CGPointMake(cx + d, cy - d)];
        [xPath addLineToPoint:CGPointMake(cx - d, cy + d)];
        _iconLayer.path = xPath.CGPath;
        _facetLayer.path = NULL;
    } else {
        CGFloat rx = r * 0.42;
        CGFloat ry = r * 0.50;
        CGFloat midY = cy - ry * 0.14;
        UIBezierPath *crystal = [UIBezierPath bezierPath];
        [crystal moveToPoint:CGPointMake(cx, cy - ry)];
        [crystal addLineToPoint:CGPointMake(cx + rx, midY)];
        [crystal addLineToPoint:CGPointMake(cx + rx * 0.68, cy + ry * 0.68)];
        [crystal addLineToPoint:CGPointMake(cx, cy + ry)];
        [crystal addLineToPoint:CGPointMake(cx - rx * 0.68, cy + ry * 0.68)];
        [crystal addLineToPoint:CGPointMake(cx - rx, midY)];
        [crystal closePath];
        _iconLayer.path = crystal.CGPath;

        UIBezierPath *facet = [UIBezierPath bezierPath];
        [facet moveToPoint:CGPointMake(cx, cy - ry)];
        [facet addLineToPoint:CGPointMake(cx, cy + ry)];
        [facet moveToPoint:CGPointMake(cx - rx, midY)];
        [facet addLineToPoint:CGPointMake(cx + rx, midY)];
        _facetLayer.path = facet.CGPath;
    }

    if (_locked || _controlsHidden) {
        CGFloat dx = cx + r * 0.56;
        CGFloat dy = cy - r * 0.56;
        CGFloat dr = 2.6;
        _dotLayer.path = [UIBezierPath bezierPathWithOvalInRect:CGRectMake(dx - dr, dy - dr, dr * 2.0, dr * 2.0)].CGPath;
        _dotLayer.fillColor = _locked
            ? [UIColor colorWithRed:0.96 green:0.62 blue:0.04 alpha:1.0].CGColor
            : [UIColor colorWithRed:0.22 green:0.74 blue:0.97 alpha:1.0].CGColor;
    } else {
        _dotLayer.path = NULL;
    }
}

@end

// ---------------------------------------------------------------------------
// QuartzControlsOverlay 主容器
// ---------------------------------------------------------------------------

@interface QuartzControlsOverlay () <QuartzButtonTouchDelegate, UITextFieldDelegate, UIGestureRecognizerDelegate>
@end

@implementation QuartzControlsOverlay {
    // Wave 3: 局内实时性能监控 HUD（FPS + 内存折线图）
    UIView *_perfHudView;
    UILabel *_perfHudLabel;
    CAShapeLayer *_perfGraphLayer;
    CADisplayLink *_perfDisplayLink;
    CFTimeInterval _perfLastTimestamp;
    NSInteger _perfFrameCount;
    CGFloat _perfFpsHistory[24];
    NSInteger _perfHistoryCount;
    BOOL _perfHudVisible;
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
    UIView *_menuBackdrop;
    UIView *_menuPanel;
    UIWindow *_alertHostWindow;
    UIScrollView *_menuScroll;
    QuartzFloatingBallView *_menuBall;
    BOOL _menuOpen;
    BOOL _ballDragging;
    BOOL _ballTucked;
    CGFloat _ballNormX;
    CGFloat _ballNormY;
    BOOL _ballAutoSnap;
    BOOL _ballAutoHide;
    BOOL _ballLocked;
    CGFloat _controlsOpacity;
    BOOL _holdLeft;
    CGFloat _lastScrollTx;
    CGFloat _lastScrollTy;
    double _scrollAccumX;
    double _scrollAccumY;
    UILabel *_menuModeBadge;
    UIButton *_menuHideBtn;
    UIButton *_menuVmBtn;
    UIButton *_menuGrabBtn;
    UIButton *_menuSprintBtn;
    UIButton *_menuHoldBtn;
    UIButton *_menuSnapBtn;
    UIButton *_menuAutoHideBtn;
    UIButton *_menuLockBtn;
    UILabel *_menuLookLabel;
    UISlider *_menuLookSlider;
    UILabel *_menuCursorLabel;
    UISlider *_menuCursorSlider;
    UILabel *_menuOpacityLabel;
    UISlider *_menuOpacitySlider;
    UILabel *_menuScrollLabel;
    UISlider *_menuScrollSlider;
    UISegmentedControl *_menuTabs;
    NSArray<UIView *> *_menuTabPages;
    NSInteger _menuActiveTab;
    UILabel *_menuMpCardLabel;
    BOOL _viewportExact;
    BOOL _hasAttemptedResolve;
    CGSize _lastResolvedSize;
    UIEdgeInsets _lastResolvedSafe;
    BOOL _editMode;
    NSMutableDictionary<NSString *, NSArray<NSNumber *> *> *_customOffsets;
    UIView *_editBanner;
    UIView *_hotbarTapBar;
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
        [self loadBallSettings];
        [self setupHiddenInput];
        [self setupMenuPanel];
        [self loadCustomOffsets];
        [self setupHotbarTapBar];
        [self setupEditBanner];
        [self setupMenuBall];
        [self reloadLayout];
        if (@available(iOS 13.4, *)) {
            UIHoverGestureRecognizer *hover =
                [[UIHoverGestureRecognizer alloc] initWithTarget:self action:@selector(quartzOnPointerHover:)];
            [self addGestureRecognizer:hover];

            // iPadOS 13.4+ 实体鼠标滚轮与触控板双指滚动由 UIPanGestureRecognizer (allowedScrollTypesMask) 派发；
            // allowedTouchTypes = @[] 确保只响应滚轮/触控板滚动，绝不拦截手指触摸。
            UIPanGestureRecognizer *scrollPan =
                [[UIPanGestureRecognizer alloc] initWithTarget:self action:@selector(quartzOnPointerScroll:)];
            scrollPan.allowedScrollTypesMask = UIScrollTypeMaskAll;
            scrollPan.allowedTouchTypes = @[];
            scrollPan.minimumNumberOfTouches = 0;
            scrollPan.maximumNumberOfTouches = 0;
            scrollPan.cancelsTouchesInView = NO;
            scrollPan.delegate = self;
            [self addGestureRecognizer:scrollPan];
        }
    }
    return self;
}

- (BOOL)gestureRecognizer:(UIGestureRecognizer *)gestureRecognizer
shouldRecognizeSimultaneouslyWithGestureRecognizer:(UIGestureRecognizer *)otherGestureRecognizer {
    (void)gestureRecognizer;
    (void)otherGestureRecognizer;
    return YES;
}

- (void)quartzOnPointerHover:(UIHoverGestureRecognizer *)gr API_AVAILABLE(ios(13.4)) {
    if (_editMode || _isGrabbed) return;
    if (quartz_ios_is_sdl3_expected() && quartz_ios_is_sdl_direct_input_enabled()) return;
    if (gr.state == UIGestureRecognizerStateBegan || gr.state == UIGestureRecognizerStateChanged) {
        CGPoint loc = [gr locationInView:self];
        if ([self.surfaceDelegate respondsToSelector:@selector(quartzUpdateNativePointerPoint:)]) {
            [self.surfaceDelegate quartzUpdateNativePointerPoint:loc];
        }
    }
}

- (void)quartzOnPointerScroll:(UIPanGestureRecognizer *)gr API_AVAILABLE(ios(13.4)) {
    if (_editMode) return;
    if (quartz_ios_is_sdl3_expected() && quartz_ios_is_sdl_direct_input_enabled()) return;

    BOOL isBegan = (gr.state == UIGestureRecognizerStateBegan);
    BOOL isChanged = (gr.state == UIGestureRecognizerStateChanged);
    BOOL isEnded = (gr.state == UIGestureRecognizerStateEnded);
    BOOL isCancelled = (gr.state == UIGestureRecognizerStateCancelled || gr.state == UIGestureRecognizerStateFailed);

    if (isCancelled) {
        _lastScrollTx = 0.0;
        _lastScrollTy = 0.0;
        _scrollAccumX = 0.0;
        _scrollAccumY = 0.0;
        return;
    }
    if (!isBegan && !isChanged && !isEnded) return;

    if (isBegan) {
        _lastScrollTx = 0.0;
        _lastScrollTy = 0.0;
        _scrollAccumX = 0.0;
        _scrollAccumY = 0.0;
    }

    CGPoint tr = [gr translationInView:self];
    double dpx = (double)(tr.x - _lastScrollTx);
    double dpy = (double)(tr.y - _lastScrollTy);
    _lastScrollTx = tr.x;
    _lastScrollTy = tr.y;

    // 若 GCMouse.scroll 刚在 60ms 内已派发，则跳过以避免同一只鼠标重复滚动两格
    if ((CACurrentMediaTime() - quartz_ios_last_gcmouse_scroll_ts()) < 0.06) {
        if (isEnded) {
            _lastScrollTx = 0.0;
            _lastScrollTy = 0.0;
            _scrollAccumX = 0.0;
            _scrollAccumY = 0.0;
        }
        return;
    }

    float speed = 1.0f;
    BOOL invert = NO;
    quartz_ios_get_scroll_config(&speed, &invert);
    double sign = invert ? -1.0 : 1.0;

    // UIKit 滚轮向上滚动 translation.y > 0，GLFW/SDL 向上滚动 y > 0（同号）。
    // 每 8pt 触发一格滚轮，单次离散鼠标滚轮（包括 Began/Ended 帧内小位移）立即触发 ±1 格。
    const double stepPt = 8.0 / (double)MAX(0.25f, speed);
    if (fabs(dpx) >= 0.1 || fabs(dpy) >= 0.1) {
        _scrollAccumX += dpx;
        _scrollAccumY += dpy;
    }

    double emitX = 0.0, emitY = 0.0;
    if (fabs(_scrollAccumX) >= stepPt) {
        double ticks = trunc(_scrollAccumX / stepPt);
        _scrollAccumX -= ticks * stepPt;
        emitX = ticks * sign;
    } else if (isEnded && fabs(_scrollAccumX) >= 2.0) {
        emitX = (_scrollAccumX > 0.0 ? 1.0 : -1.0) * sign;
        _scrollAccumX = 0.0;
    }
    if (fabs(_scrollAccumY) >= stepPt) {
        double ticks = trunc(_scrollAccumY / stepPt);
        _scrollAccumY -= ticks * stepPt;
        emitY = ticks * sign;
    } else if (isEnded && fabs(_scrollAccumY) >= 2.0) {
        emitY = (_scrollAccumY > 0.0 ? 1.0 : -1.0) * sign;
        _scrollAccumY = 0.0;
    }
    if (emitX != 0.0 || emitY != 0.0) {
        static BOOL sLoggedPanScroll = NO;
        if (!sLoggedPanScroll) {
            sLoggedPanScroll = YES;
            NSLog(@"[QuartzControlsOverlay] First UIPan scroll dispatched (d=%.2f,%.2f emit=%.2f,%.2f state=%ld sdl=%d)",
                  dpx, dpy, emitX, emitY, (long)gr.state, quartz_ios_sdl3_is_active());
        }
        q_ios_send_scroll(_sunriseMode, emitX, emitY);
    }
    if (isEnded) {
        _lastScrollTx = 0.0;
        _lastScrollTy = 0.0;
        _scrollAccumX = 0.0;
        _scrollAccumY = 0.0;
    }
}

- (void)didMoveToWindow {
    [super didMoveToWindow];
    if (self.window) {
        [[QuartzGameControllerManager shared] attachOverlay:self];
    } else {
        [[QuartzGameControllerManager shared] detachOverlay:self];
    }
}

/// 空白区域不拦截触摸，透传给底层 QuartzGameSurfaceView 移动视角 / 虚拟鼠标！
- (UIView *)hitTest:(CGPoint)point withEvent:(UIEvent *)event {
    UIView *hit = [super hitTest:point withEvent:event];
    if (hit == self) {
        // iPadOS 13.4+ 实体鼠标滚轮 / 触控板双指滚动：LWJGL 与 SDL3 代理模式下均由本层 scrollPan 接收
        if (@available(iOS 13.4, *)) {
            if (event && event.type == UIEventTypeScroll &&
                !(quartz_ios_sdl3_is_active() && quartz_ios_is_sdl_direct_input_enabled())) {
                return self;
            }
        }
        // SDL3 模式下 overlay 挂在 SDL UIWindow 顶层：
        // - 开启「SDL 键鼠与手柄直通」时，空白区触摸与指针悬停完全透传给底层 SDL_uikitview；
        // - 否则拦截空白区触摸并交给 QuartzGameSurfaceView 统一处理虚拟鼠标与视角滑动。
        return (quartz_ios_sdl3_is_active() && !quartz_ios_is_sdl_direct_input_enabled()) ? self : nil;
    }
    return hit;
}

- (void)touchesBegan:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event {
    if ([self.surfaceDelegate respondsToSelector:@selector(quartzOverlayTouchesBegan:withEvent:)]) {
        [self.surfaceDelegate quartzOverlayTouchesBegan:touches withEvent:event];
    }
}

- (void)touchesMoved:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event {
    if ([self.surfaceDelegate respondsToSelector:@selector(quartzOverlayTouchesMoved:withEvent:)]) {
        [self.surfaceDelegate quartzOverlayTouchesMoved:touches withEvent:event];
    }
}

- (void)touchesEnded:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event {
    if ([self.surfaceDelegate respondsToSelector:@selector(quartzOverlayTouchesEnded:withEvent:)]) {
        [self.surfaceDelegate quartzOverlayTouchesEnded:touches withEvent:event];
    }
}

- (void)touchesCancelled:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event {
    if ([self.surfaceDelegate respondsToSelector:@selector(quartzOverlayTouchesCancelled:withEvent:)]) {
        [self.surfaceDelegate quartzOverlayTouchesCancelled:touches withEvent:event];
    }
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
    } else {
        q_ios_send_text(_sunriseMode, string);
    }
    return NO;
}

- (BOOL)textFieldShouldReturn:(UITextField *)textField {
    q_ios_send_key(_sunriseMode, 257, 1); // Enter
    q_ios_send_key(_sunriseMode, 257, 0);
    [textField resignFirstResponder];
    return NO;
}

- (void)loadBallSettings {
    NSString *path = [[[q_ios_game_root() stringByAppendingPathComponent:@"minecraft"]
        stringByAppendingPathComponent:@"config"]
        stringByAppendingPathComponent:@"quartz-settings.json"];
    NSDictionary *cfg = q_ios_read_json_file(path);
    _ballNormX = cfg[@"ballNormX"] ? MIN(MAX(0.0, [cfg[@"ballNormX"] doubleValue]), 1.0) : 1.0;
    _ballNormY = cfg[@"ballNormY"] ? MIN(MAX(0.0, [cfg[@"ballNormY"] doubleValue]), 1.0) : 0.28;
    _ballAutoSnap = cfg[@"ballAutoSnap"] ? [cfg[@"ballAutoSnap"] boolValue] : YES;
    _ballAutoHide = cfg[@"ballAutoHide"] ? [cfg[@"ballAutoHide"] boolValue] : YES;
    _ballLocked = cfg[@"ballLocked"] ? [cfg[@"ballLocked"] boolValue] : NO;
    _controlsOpacity = cfg[@"controlsOpacity"] ? MIN(MAX(0.15, [cfg[@"controlsOpacity"] doubleValue]), 1.0) : 1.0;
}

- (void)saveBallSettings {
    CGFloat nx = _ballNormX;
    CGFloat ny = _ballNormY;
    BOOL snap = _ballAutoSnap;
    BOOL autoHide = _ballAutoHide;
    BOOL locked = _ballLocked;
    CGFloat op = _controlsOpacity;
    q_ios_update_settings(^(NSMutableDictionary *d) {
        d[@"ballNormX"] = @(round(nx * 1000.0) / 1000.0);
        d[@"ballNormY"] = @(round(ny * 1000.0) / 1000.0);
        d[@"ballAutoSnap"] = @(snap);
        d[@"ballAutoHide"] = @(autoHide);
        d[@"ballLocked"] = @(locked);
        d[@"controlsOpacity"] = @(round(op * 100.0) / 100.0);
    });
}

- (void)applyControlsOpacity {
    CGFloat factor = MIN(MAX(0.15, _controlsOpacity), 1.0);
    for (UIView *v in _items) {
        NSDictionary *spec = [v isKindOfClass:[QuartzControlButtonView class]]
            ? ((QuartzControlButtonView *)v).spec
            : (NSDictionary *)[v.layer valueForKey:@"quartzSpec"];
        CGFloat base = (spec && spec[@"opacity"]) ? [spec[@"opacity"] doubleValue] : 1.0;
        v.alpha = MIN(MAX(0.1, base * factor), 1.0);
    }
}

- (UIButton *)makeMenuPillWithTitle:(NSString *)title
                             action:(SEL)action
                             danger:(BOOL)danger {
    UIButton *b = [UIButton buttonWithType:UIButtonTypeSystem];
    b.layer.cornerRadius = 10.0;
    b.layer.borderWidth = 1.0;
    b.titleLabel.font = [UIFont systemFontOfSize:11.5 weight:UIFontWeightMedium];
    b.titleLabel.lineBreakMode = NSLineBreakByTruncatingTail;
    [b setTitle:title forState:UIControlStateNormal];
    [b addTarget:self action:action forControlEvents:UIControlEventTouchUpInside];
    [self styleMenuPill:b title:title active:NO danger:danger];
    return b;
}

- (void)styleMenuPill:(UIButton *)b title:(NSString *)title active:(BOOL)active danger:(BOOL)danger {
    if (!b) return;
    if (title) [b setTitle:title forState:UIControlStateNormal];
    if (danger) {
        b.backgroundColor = [UIColor colorWithRed:0.94 green:0.27 blue:0.27 alpha:0.20];
        b.layer.borderColor = [UIColor colorWithRed:0.94 green:0.27 blue:0.27 alpha:0.65].CGColor;
        [b setTitleColor:[UIColor colorWithRed:0.99 green:0.65 blue:0.65 alpha:1.0] forState:UIControlStateNormal];
    } else if (active) {
        b.backgroundColor = [UIColor colorWithRed:0.22 green:0.74 blue:0.97 alpha:0.24];
        b.layer.borderColor = [UIColor colorWithRed:0.22 green:0.74 blue:0.97 alpha:0.80].CGColor;
        [b setTitleColor:[UIColor colorWithRed:0.88 green:0.95 blue:1.0 alpha:1.0] forState:UIControlStateNormal];
    } else {
        b.backgroundColor = [UIColor colorWithWhite:1.0 alpha:0.12];
        b.layer.borderColor = [UIColor colorWithWhite:1.0 alpha:0.20].CGColor;
        [b setTitleColor:[UIColor colorWithRed:0.89 green:0.91 blue:0.94 alpha:1.0] forState:UIControlStateNormal];
    }
}

- (void)setupMenuPanel {
    _menuBackdrop = [[UIView alloc] initWithFrame:self.bounds];
    _menuBackdrop.backgroundColor = [UIColor colorWithRed:0.024 green:0.031 blue:0.051 alpha:0.36];
    _menuBackdrop.hidden = YES;
    UITapGestureRecognizer *bgTap = [[UITapGestureRecognizer alloc] initWithTarget:self action:@selector(closeMenu)];
    [_menuBackdrop addGestureRecognizer:bgTap];
    [self addSubview:_menuBackdrop];

    CGFloat panelW = 420.0;
    CGFloat panelH = 320.0;
    CGFloat innerW = panelW - 24.0;
    _menuPanel = [[UIView alloc] initWithFrame:CGRectMake(0, 0, panelW, panelH)];
    _menuPanel.backgroundColor = [UIColor clearColor];
    _menuPanel.clipsToBounds = YES;
    UIVisualEffectView *blurBg = q_ios_make_glass_view(_menuPanel.bounds, 20.0, 0.24);
    [_menuPanel addSubview:blurBg];
    _menuPanel.layer.cornerRadius = 20.0;
    _menuPanel.layer.borderWidth = 1.0;
    _menuPanel.layer.borderColor = [UIColor colorWithWhite:1.0 alpha:0.26].CGColor;
    _menuPanel.hidden = YES;

    // 顶栏（标题 + 实时模式/后端徽标 + 关闭按钮）
    UILabel *titleLbl = [[UILabel alloc] initWithFrame:CGRectMake(14, 10, 150, 24)];
    titleLbl.text = @"Quartz 悬浮菜单";
    titleLbl.font = [UIFont systemFontOfSize:14.0 weight:UIFontWeightSemibold];
    titleLbl.textColor = [UIColor colorWithRed:0.97 green:0.98 blue:0.99 alpha:1.0];
    [_menuPanel addSubview:titleLbl];

    _menuModeBadge = [[UILabel alloc] initWithFrame:CGRectMake(panelW - 156, 12, 114, 20)];
    _menuModeBadge.text = @"菜单光标";
    _menuModeBadge.textAlignment = NSTextAlignmentCenter;
    _menuModeBadge.font = [UIFont systemFontOfSize:10.5 weight:UIFontWeightMedium];
    _menuModeBadge.textColor = [UIColor colorWithRed:0.49 green:0.83 blue:0.99 alpha:1.0];
    _menuModeBadge.backgroundColor = [UIColor colorWithRed:0.22 green:0.74 blue:0.97 alpha:0.18];
    _menuModeBadge.layer.cornerRadius = 8.0;
    _menuModeBadge.layer.masksToBounds = YES;
    _menuModeBadge.layer.borderWidth = 0.8;
    _menuModeBadge.layer.borderColor = [UIColor colorWithRed:0.22 green:0.74 blue:0.97 alpha:0.45].CGColor;
    _menuModeBadge.autoresizingMask = UIViewAutoresizingFlexibleLeftMargin;
    [_menuPanel addSubview:_menuModeBadge];

    UIButton *closeX = [UIButton buttonWithType:UIButtonTypeSystem];
    closeX.frame = CGRectMake(panelW - 38, 8, 28, 28);
    closeX.autoresizingMask = UIViewAutoresizingFlexibleLeftMargin;
    closeX.titleLabel.font = [UIFont systemFontOfSize:14 weight:UIFontWeightMedium];
    [closeX setTitle:@"✕" forState:UIControlStateNormal];
    [closeX setTitleColor:[UIColor colorWithWhite:1.0 alpha:0.75] forState:UIControlStateNormal];
    [closeX addTarget:self action:@selector(closeMenu) forControlEvents:UIControlEventTouchUpInside];
    [_menuPanel addSubview:closeX];

    // FCL / ZL2 风格 5 分栏切换条
    _menuTabs = [[UISegmentedControl alloc] initWithItems:@[@"常用", @"操控", @"按键", @"联机", @"设置"]];
    _menuTabs.frame = CGRectMake(12, 40, innerW, 28);
    _menuTabs.selectedSegmentIndex = 0;
    _menuTabs.autoresizingMask = UIViewAutoresizingFlexibleWidth;
    if (@available(iOS 13.0, *)) {
        _menuTabs.selectedSegmentTintColor = [UIColor colorWithRed:0.22 green:0.74 blue:0.97 alpha:0.42];
        _menuTabs.backgroundColor = [UIColor colorWithWhite:1.0 alpha:0.10];
    }
    [_menuTabs setTitleTextAttributes:@{NSForegroundColorAttributeName: [UIColor colorWithWhite:1.0 alpha:0.76],
                                        NSFontAttributeName: [UIFont systemFontOfSize:12.0 weight:UIFontWeightMedium]}
                             forState:UIControlStateNormal];
    [_menuTabs setTitleTextAttributes:@{NSForegroundColorAttributeName: [UIColor whiteColor],
                                        NSFontAttributeName: [UIFont systemFontOfSize:12.0 weight:UIFontWeightSemibold]}
                             forState:UIControlStateSelected];
    [_menuTabs addTarget:self action:@selector(onMenuTabChanged:) forControlEvents:UIControlEventValueChanged];
    [_menuPanel addSubview:_menuTabs];

    _menuScroll = [[UIScrollView alloc] initWithFrame:CGRectMake(12, 76, innerW, panelH - 88)];
    _menuScroll.showsVerticalScrollIndicator = NO;
    [_menuPanel addSubview:_menuScroll];

    UIView *(^makePage)(void) = ^UIView *{
        UIView *p = [[UIView alloc] initWithFrame:CGRectMake(0, 0, innerW, panelH - 88)];
        p.backgroundColor = [UIColor clearColor];
        p.hidden = YES;
        [self->_menuScroll addSubview:p];
        return p;
    };
    void (^layoutRowIn)(UIView *, CGFloat *, NSArray<UIButton *> *, CGFloat) = ^(UIView *page, CGFloat *py, NSArray<UIButton *> *btns, CGFloat h) {
        CGFloat gap = 6.0;
        CGFloat bw = (innerW - gap * (btns.count - 1)) / (CGFloat)btns.count;
        for (NSUInteger i = 0; i < btns.count; i++) {
            UIButton *b = btns[i];
            b.frame = CGRectMake(i * (bw + gap), *py, bw, h);
            [page addSubview:b];
        }
        *py += h + 7.0;
    };

    // Tab 0: 常用
    UIView *pQuick = makePage();
    pQuick.hidden = NO;
    CGFloat y0 = 4.0;
    layoutRowIn(pQuick, &y0, @[
        [self makeMenuPillWithTitle:@"联机状态" action:@selector(showMpPanel) danger:NO],
        [self makeMenuPillWithTitle:@"编辑布局" action:@selector(enterLayoutEditMode) danger:NO],
        [self makeMenuPillWithTitle:@"切换布局" action:@selector(openLayoutPicker) danger:NO],
        [self makeMenuPillWithTitle:@"返回启动器" action:@selector(minimizeToLauncher) danger:NO]
    ], 38.0);
    layoutRowIn(pQuick, &y0, @[
        [self makeMenuPillWithTitle:@"Esc 暂停" action:@selector(quickKeyEsc) danger:NO],
        [self makeMenuPillWithTitle:@"F3 调试" action:@selector(quickKeyF3) danger:NO],
        [self makeMenuPillWithTitle:@"F5 视角" action:@selector(quickKeyF5) danger:NO],
        [self makeMenuPillWithTitle:@"Tab 列表" action:@selector(quickKeyTab) danger:NO]
    ], 38.0);
    _menuHideBtn = [self makeMenuPillWithTitle:@"按键·显示" action:@selector(toggleGuiHiddenFromMenu) danger:NO];
    _menuVmBtn = [self makeMenuPillWithTitle:@"虚拟鼠标" action:@selector(toggleMouse) danger:NO];
    _menuGrabBtn = [self makeMenuPillWithTitle:@"切换模式" action:@selector(toggleGrabMode) danger:NO];
    layoutRowIn(pQuick, &y0, @[_menuHideBtn, _menuVmBtn, _menuGrabBtn], 38.0);
    layoutRowIn(pQuick, &y0, @[
        [self makeMenuPillWithTitle:@"聊天+键盘" action:@selector(quickChatAndIme) danger:NO],
        [self makeMenuPillWithTitle:@"一键截屏" action:@selector(captureOverlayScreenshot) danger:NO],
        [self makeMenuPillWithTitle:@"结束游戏" action:@selector(confirmStopGame) danger:YES]
    ], 38.0);

    // Tab 1: 操控
    UIView *pCtrl = makePage();
    CGFloat y1 = 4.0;
    _menuSprintBtn = [self makeMenuPillWithTitle:@"自动疾跑" action:@selector(toggleSprintFromMenu) danger:NO];
    _menuHoldBtn = [self makeMenuPillWithTitle:@"持续攻击" action:@selector(toggleHoldLeftFromMenu) danger:NO];
    layoutRowIn(pCtrl, &y1, @[_menuSprintBtn, _menuHoldBtn], 34.0);

    _menuLookLabel = [[UILabel alloc] initWithFrame:CGRectMake(2, y1, innerW - 4, 16)];
    _menuLookLabel.font = [UIFont systemFontOfSize:11.0];
    _menuLookLabel.textColor = [UIColor colorWithWhite:1.0 alpha:0.86];
    [pCtrl addSubview:_menuLookLabel];
    y1 += 16.0;
    _menuLookSlider = [[UISlider alloc] initWithFrame:CGRectMake(2, y1, innerW - 4, 24)];
    _menuLookSlider.minimumValue = 0.2f;
    _menuLookSlider.maximumValue = 3.0f;
    _menuLookSlider.minimumTrackTintColor = [UIColor colorWithRed:0.22 green:0.74 blue:0.97 alpha:1.0];
    [_menuLookSlider addTarget:self action:@selector(onLookSliderChanged:) forControlEvents:UIControlEventValueChanged];
    [_menuLookSlider addTarget:self action:@selector(onSensSliderFinished:) forControlEvents:UIControlEventTouchUpInside | UIControlEventTouchUpOutside];
    [pCtrl addSubview:_menuLookSlider];
    y1 += 26.0;

    _menuCursorLabel = [[UILabel alloc] initWithFrame:CGRectMake(2, y1, innerW - 4, 16)];
    _menuCursorLabel.font = [UIFont systemFontOfSize:11.0];
    _menuCursorLabel.textColor = [UIColor colorWithWhite:1.0 alpha:0.86];
    [pCtrl addSubview:_menuCursorLabel];
    y1 += 16.0;
    _menuCursorSlider = [[UISlider alloc] initWithFrame:CGRectMake(2, y1, innerW - 4, 24)];
    _menuCursorSlider.minimumValue = 0.2f;
    _menuCursorSlider.maximumValue = 3.0f;
    _menuCursorSlider.minimumTrackTintColor = [UIColor colorWithRed:0.22 green:0.74 blue:0.97 alpha:1.0];
    [_menuCursorSlider addTarget:self action:@selector(onCursorSliderChanged:) forControlEvents:UIControlEventValueChanged];
    [_menuCursorSlider addTarget:self action:@selector(onSensSliderFinished:) forControlEvents:UIControlEventTouchUpInside | UIControlEventTouchUpOutside];
    [pCtrl addSubview:_menuCursorSlider];
    y1 += 26.0;

    _menuScrollLabel = [[UILabel alloc] initWithFrame:CGRectMake(2, y1, innerW - 4, 16)];
    _menuScrollLabel.font = [UIFont systemFontOfSize:11.0];
    _menuScrollLabel.textColor = [UIColor colorWithWhite:1.0 alpha:0.86];
    [pCtrl addSubview:_menuScrollLabel];
    y1 += 16.0;
    _menuScrollSlider = [[UISlider alloc] initWithFrame:CGRectMake(2, y1, innerW - 4, 24)];
    _menuScrollSlider.minimumValue = 0.2f;
    _menuScrollSlider.maximumValue = 4.0f;
    _menuScrollSlider.minimumTrackTintColor = [UIColor colorWithRed:0.22 green:0.74 blue:0.97 alpha:1.0];
    [_menuScrollSlider addTarget:self action:@selector(onScrollSliderChanged:) forControlEvents:UIControlEventValueChanged];
    [_menuScrollSlider addTarget:self action:@selector(onScrollSliderFinished:) forControlEvents:UIControlEventTouchUpInside | UIControlEventTouchUpOutside];
    [pCtrl addSubview:_menuScrollSlider];
    y1 += 26.0;

    _menuOpacityLabel = [[UILabel alloc] initWithFrame:CGRectMake(2, y1, innerW - 4, 16)];
    _menuOpacityLabel.font = [UIFont systemFontOfSize:11.0];
    _menuOpacityLabel.textColor = [UIColor colorWithWhite:1.0 alpha:0.86];
    [pCtrl addSubview:_menuOpacityLabel];
    y1 += 16.0;
    _menuOpacitySlider = [[UISlider alloc] initWithFrame:CGRectMake(2, y1, innerW - 4, 24)];
    _menuOpacitySlider.minimumValue = 0.15f;
    _menuOpacitySlider.maximumValue = 1.0f;
    _menuOpacitySlider.minimumTrackTintColor = [UIColor colorWithRed:0.22 green:0.74 blue:0.97 alpha:1.0];
    [_menuOpacitySlider addTarget:self action:@selector(onOpacitySliderChanged:) forControlEvents:UIControlEventValueChanged];
    [_menuOpacitySlider addTarget:self action:@selector(onOpacitySliderFinished:) forControlEvents:UIControlEventTouchUpInside | UIControlEventTouchUpOutside];
    [pCtrl addSubview:_menuOpacitySlider];

    // Tab 2: 按键
    UIView *pKeys = makePage();
    CGFloat y2 = 4.0;
    layoutRowIn(pKeys, &y2, @[
        [self makeMenuPillWithTitle:@"Esc" action:@selector(quickKeyEsc) danger:NO],
        [self makeMenuPillWithTitle:@"F1 藏HUD" action:@selector(quickKeyF1) danger:NO],
        [self makeMenuPillWithTitle:@"F2 截图" action:@selector(screenshot) danger:NO],
        [self makeMenuPillWithTitle:@"F3 调试" action:@selector(quickKeyF3) danger:NO]
    ], 38.0);
    layoutRowIn(pKeys, &y2, @[
        [self makeMenuPillWithTitle:@"F5 视角" action:@selector(quickKeyF5) danger:NO],
        [self makeMenuPillWithTitle:@"F11 全屏" action:@selector(quickKeyF11) danger:NO],
        [self makeMenuPillWithTitle:@"Tab 列表" action:@selector(quickKeyTab) danger:NO],
        [self makeMenuPillWithTitle:@"软键盘" action:@selector(openIme) danger:NO]
    ], 38.0);
    layoutRowIn(pKeys, &y2, @[
        [self makeMenuPillWithTitle:@"聊天+键盘" action:@selector(quickChatAndIme) danger:NO],
        [self makeMenuPillWithTitle:@"快捷指令" action:@selector(openQuickCommandsSheet) danger:NO],
        [self makeMenuPillWithTitle:@"性能 HUD" action:@selector(togglePerfHud) danger:NO]
    ], 38.0);

    // Tab 3: 联机
    UIView *pMp = makePage();
    CGFloat y3 = 4.0;
    _menuMpCardLabel = [[UILabel alloc] initWithFrame:CGRectMake(4, y3, innerW - 8, 96)];
    _menuMpCardLabel.numberOfLines = 0;
    _menuMpCardLabel.font = [UIFont monospacedSystemFontOfSize:12.0 weight:UIFontWeightRegular];
    _menuMpCardLabel.textColor = [UIColor colorWithWhite:1.0 alpha:0.92];
    _menuMpCardLabel.backgroundColor = [UIColor colorWithWhite:1.0 alpha:0.08];
    _menuMpCardLabel.layer.cornerRadius = 12.0;
    _menuMpCardLabel.layer.masksToBounds = YES;
    _menuMpCardLabel.layer.borderWidth = 0.8;
    _menuMpCardLabel.layer.borderColor = [UIColor colorWithWhite:1.0 alpha:0.18].CGColor;
    _menuMpCardLabel.textAlignment = NSTextAlignmentCenter;
    [pMp addSubview:_menuMpCardLabel];
    y3 += 108.0;
    layoutRowIn(pMp, &y3, @[
        [self makeMenuPillWithTitle:@"弹窗详情" action:@selector(showMpPanel) danger:NO],
        [self makeMenuPillWithTitle:@"复制直连地址" action:@selector(copyDirectMpAddr) danger:NO]
    ], 38.0);
    layoutRowIn(pMp, &y3, @[
        [self makeMenuPillWithTitle:@"返回启动器管理联机" action:@selector(minimizeToLauncher) danger:NO]
    ], 38.0);

    // Tab 4: 设置
    UIView *pSet = makePage();
    CGFloat y4 = 4.0;
    _menuSnapBtn = [self makeMenuPillWithTitle:@"贴边吸附" action:@selector(toggleBallSnap) danger:NO];
    _menuAutoHideBtn = [self makeMenuPillWithTitle:@"闲置半隐" action:@selector(toggleBallAutoHide) danger:NO];
    _menuLockBtn = [self makeMenuPillWithTitle:@"锁定位置" action:@selector(toggleBallLock) danger:NO];
    UIButton *resetBallBtn = [self makeMenuPillWithTitle:@"归位" action:@selector(resetBallPosition) danger:NO];
    layoutRowIn(pSet, &y4, @[_menuSnapBtn, _menuAutoHideBtn, _menuLockBtn, resetBallBtn], 38.0);
    layoutRowIn(pSet, &y4, @[
        [self makeMenuPillWithTitle:@"编辑布局" action:@selector(enterLayoutEditMode) danger:NO],
        [self makeMenuPillWithTitle:@"重置布局" action:@selector(resetCustomOffsets) danger:NO],
        [self makeMenuPillWithTitle:@"切换布局" action:@selector(openLayoutPicker) danger:NO]
    ], 38.0);
    layoutRowIn(pSet, &y4, @[
        [self makeMenuPillWithTitle:@"结束当前游戏" action:@selector(confirmStopGame) danger:YES]
    ], 38.0);

    _menuTabPages = @[pQuick, pCtrl, pKeys, pMp, pSet];
    _menuActiveTab = 0;
    _menuScroll.contentSize = CGSizeMake(innerW, panelH - 88);
    [self addSubview:_menuPanel];
}

- (void)setupMenuBall {
    _menuBall = [[QuartzFloatingBallView alloc] initWithFrame:CGRectMake(0, 0, 44, 44)];
    _menuBall.locked = _ballLocked;
    _menuBall.controlsHidden = _guiHidden;
    UITapGestureRecognizer *tap = [[UITapGestureRecognizer alloc] initWithTarget:self action:@selector(toggleMenu)];
    [_menuBall addGestureRecognizer:tap];
    UIPanGestureRecognizer *pan = [[UIPanGestureRecognizer alloc] initWithTarget:self action:@selector(onMenuBallPan:)];
    [_menuBall addGestureRecognizer:pan];
    [self addSubview:_menuBall];
}

- (CGRect)safeBallCenterBounds {
    UIEdgeInsets safe = UIEdgeInsetsZero;
    if (@available(iOS 11.0, *)) {
        safe = self.safeAreaInsets;
    }
    CGFloat half = 22.0;
    CGFloat margin = 8.0;
    CGFloat minX = safe.left + half + margin;
    CGFloat maxX = MAX(minX, self.bounds.size.width - safe.right - half - margin);
    CGFloat minY = safe.top + half + margin;
    CGFloat maxY = MAX(minY, self.bounds.size.height - safe.bottom - half - margin);
    return CGRectMake(minX, minY, maxX - minX, maxY - minY);
}

- (void)applyBallNormalizedPositionAnimated:(BOOL)animated {
    if (!_menuBall || _ballDragging || self.bounds.size.width < 80.0 || self.bounds.size.height < 80.0) return;
    CGRect r = [self safeBallCenterBounds];
    CGPoint target = CGPointMake(
        r.origin.x + MIN(MAX(0.0, _ballNormX), 1.0) * r.size.width,
        r.origin.y + MIN(MAX(0.0, _ballNormY), 1.0) * r.size.height
    );
    _ballTucked = NO;
    if (animated) {
        [UIView animateWithDuration:0.20 delay:0 options:UIViewAnimationOptionCurveEaseOut animations:^{
            self->_menuBall.center = target;
            self->_menuBall.alpha = 1.0;
        } completion:nil];
    } else {
        _menuBall.center = target;
    }
}

- (void)wakeBall {
    [NSObject cancelPreviousPerformRequestsWithTarget:self selector:@selector(applyBallIdleHide) object:nil];
    if (_ballTucked || _menuBall.alpha < 0.99) {
        _ballTucked = NO;
        [self applyBallNormalizedPositionAnimated:YES];
    }
}

- (void)scheduleBallIdleHide {
    [NSObject cancelPreviousPerformRequestsWithTarget:self selector:@selector(applyBallIdleHide) object:nil];
    if (!_ballAutoHide || _menuOpen) return;
    [self performSelector:@selector(applyBallIdleHide) withObject:nil afterDelay:3.2];
}

- (void)applyBallIdleHide {
    if (!_ballAutoHide || _ballDragging || _menuOpen || !_menuBall) return;
    CGRect r = [self safeBallCenterBounds];
    CGFloat cx = r.origin.x + MIN(MAX(0.0, _ballNormX), 1.0) * r.size.width;
    CGFloat cy = r.origin.y + MIN(MAX(0.0, _ballNormY), 1.0) * r.size.height;
    CGFloat tuck = 0.0;
    if (_ballNormX <= 0.08) tuck = -12.0;
    else if (_ballNormX >= 0.92) tuck = 12.0;
    _ballTucked = YES;
    [UIView animateWithDuration:0.26 delay:0 options:UIViewAnimationOptionCurveEaseOut animations:^{
        self->_menuBall.center = CGPointMake(cx + tuck, cy);
        self->_menuBall.alpha = 0.42;
    } completion:nil];
}

- (void)onMenuBallPan:(UIPanGestureRecognizer *)pan {
    if (_ballLocked) return;
    if (pan.state == UIGestureRecognizerStateBegan) {
        [self wakeBall];
        _ballDragging = YES;
    }
    CGPoint delta = [pan translationInView:self];
    [pan setTranslation:CGPointZero inView:self];
    CGRect r = [self safeBallCenterBounds];
    CGFloat minX = r.origin.x;
    CGFloat maxX = r.origin.x + r.size.width;
    CGFloat minY = r.origin.y;
    CGFloat maxY = r.origin.y + r.size.height;
    CGPoint c = _menuBall.center;
    c.x = MIN(MAX(minX, c.x + delta.x), maxX);
    c.y = MIN(MAX(minY, c.y + delta.y), maxY);
    _menuBall.center = c;
    _ballNormX = (r.size.width > 1.0) ? ((c.x - minX) / r.size.width) : 1.0;
    _ballNormY = (r.size.height > 1.0) ? ((c.y - minY) / r.size.height) : 0.28;

    if (pan.state == UIGestureRecognizerStateEnded || pan.state == UIGestureRecognizerStateCancelled) {
        _ballDragging = NO;
        if (_ballAutoSnap) {
            _ballNormX = (_ballNormX < 0.5) ? 0.0 : 1.0;
        }
        [self applyBallNormalizedPositionAnimated:YES];
        [self saveBallSettings];
        [self scheduleBallIdleHide];
    }
}

- (void)layoutMenuPanelInBounds {
    if (!_menuPanel || self.bounds.size.width < 80.0 || self.bounds.size.height < 80.0) return;
    UIEdgeInsets safe = UIEdgeInsetsZero;
    if (@available(iOS 11.0, *)) {
        safe = self.safeAreaInsets;
    }
    _menuBackdrop.frame = self.bounds;
    CGFloat availW = MAX(240.0, self.bounds.size.width - safe.left - safe.right - 24.0);
    CGFloat availH = MAX(200.0, self.bounds.size.height - safe.top - safe.bottom - 24.0);
    CGFloat panelW = MIN(420.0, availW);
    CGFloat panelH = MIN(320.0, availH);
    _menuPanel.bounds = CGRectMake(0, 0, panelW, panelH);
    _menuPanel.center = CGPointMake(
        safe.left + (self.bounds.size.width - safe.left - safe.right) * 0.5,
        safe.top + (self.bounds.size.height - safe.top - safe.bottom) * 0.5
    );
    _menuTabs.frame = CGRectMake(12, 40, panelW - 24.0, 28);
    _menuScroll.frame = CGRectMake(12, 76, panelW - 24.0, MAX(120.0, panelH - 88.0));
    for (UIView *pg in _menuTabPages) {
        pg.frame = CGRectMake(0, 0, panelW - 24.0, MAX(120.0, panelH - 88.0));
    }
}

- (void)refreshMenuPanelState {
    BOOL vmOn = [self.surfaceDelegate quartzIsVirtualMouseEnabled];
    NSString *prefix = _sunriseMode ? @"Sunrise · " : @"";
    _menuModeBadge.text = [prefix stringByAppendingString:(_isGrabbed ? @"游戏操控" : @"菜单光标")];
    [self styleMenuPill:_menuHideBtn title:(_guiHidden ? @"按键·已藏" : @"按键·显示") active:_guiHidden danger:NO];
    [self styleMenuPill:_menuVmBtn title:(vmOn ? @"虚拟鼠标·开" : @"虚拟鼠标·关") active:vmOn danger:NO];
    [self styleMenuPill:_menuGrabBtn title:(_isGrabbed ? @"切菜单态" : @"切操控态") active:_isGrabbed danger:NO];
    [self styleMenuPill:_menuSprintBtn title:(_sprinting ? @"疾跑·锁定" : @"自动疾跑") active:_sprinting danger:NO];
    [self styleMenuPill:_menuHoldBtn title:(_holdLeft ? @"攻击·锁定" : @"持续攻击") active:_holdLeft danger:NO];
    [self styleMenuPill:_menuSnapBtn title:(_ballAutoSnap ? @"贴边·开" : @"贴边·关") active:_ballAutoSnap danger:NO];
    [self styleMenuPill:_menuAutoHideBtn title:(_ballAutoHide ? @"半隐·开" : @"半隐·关") active:_ballAutoHide danger:NO];
    [self styleMenuPill:_menuLockBtn title:(_ballLocked ? @"位置·锁" : @"锁定位置") active:_ballLocked danger:NO];

    float look = [self.surfaceDelegate quartzLookSensitivity];
    float cur = [self.surfaceDelegate quartzCursorSensitivity];
    _menuLookLabel.text = [NSString stringWithFormat:@"视角灵敏度：%.2fx", look];
    _menuLookSlider.value = MIN(MAX(0.2f, look), 3.0f);
    _menuCursorLabel.text = [NSString stringWithFormat:@"光标灵敏度：%.2fx", cur];
    _menuCursorSlider.value = MIN(MAX(0.2f, cur), 3.0f);
    _menuOpacityLabel.text = [NSString stringWithFormat:@"按键透明度：%d%%", (int)round(_controlsOpacity * 100.0)];
    _menuOpacitySlider.value = (float)_controlsOpacity;

    float sp = 1.0f; BOOL inv = NO;
    quartz_ios_get_scroll_config(&sp, &inv);
    _menuScrollLabel.text = [NSString stringWithFormat:@"滚轮灵敏度：%.2fx", sp];
    _menuScrollSlider.value = MIN(MAX(0.2f, sp), 4.0f);

    if (_menuMpCardLabel) {
        NSString *mpPath = [q_ios_game_root() stringByAppendingPathComponent:@"multiplayer-status.json"];
        NSDictionary *status = q_ios_read_json_file(mpPath);
        if (![status isKindOfClass:[NSDictionary class]]) status = @{};
        BOOL running = [status[@"running"] isKindOfClass:[NSNumber class]] ? [status[@"running"] boolValue] : NO;
        int peers = [status[@"peers"] isKindOfClass:[NSNumber class]] ? [status[@"peers"] intValue] : 0;
        BOOL forwarded = [status[@"forwarded"] isKindOfClass:[NSNumber class]] ? [status[@"forwarded"] boolValue] : NO;
        int port = [status[@"localPort"] isKindOfClass:[NSNumber class]] ? [status[@"localPort"] intValue] : 0;
        NSString *addr = (port >= 1 && port <= 65535) ? [NSString stringWithFormat:@"127.0.0.1:%d", port] : @"未配置";
        NSString *err = [status[@"error"] isKindOfClass:[NSString class]] ? status[@"error"] : @"";
        NSString *base = [NSString stringWithFormat:@"内核：%@   对端：%d 个\n端口转发：%@   直连：%@",
                          running ? @"运行中" : @"已停止", peers, forwarded ? @"已就位" : @"未就位", addr];
        _menuMpCardLabel.text = err.length > 0 ? [NSString stringWithFormat:@"%@\n错误：%@", base, err] : base;
    }
}

- (void)onMenuTabChanged:(UISegmentedControl *)seg {
    _menuActiveTab = seg.selectedSegmentIndex;
    for (NSUInteger i = 0; i < _menuTabPages.count; i++) {
        _menuTabPages[i].hidden = ((NSInteger)i != _menuActiveTab);
    }
    [self refreshMenuPanelState];
}

- (void)quickKeyF11 { [self quickKeyTap:300]; }

- (void)onScrollSliderChanged:(UISlider *)slider {
    _menuScrollLabel.text = [NSString stringWithFormat:@"滚轮灵敏度：%.2fx", slider.value];
}

- (void)onScrollSliderFinished:(UISlider *)slider {
    float v = slider.value;
    q_ios_update_settings(^(NSMutableDictionary *d) {
        d[@"scrollSpeed"] = @(round(v * 100.0) / 100.0);
    });
    [[QuartzGameControllerManager shared] reloadInputSettings];
}

- (void)setSunriseMode:(BOOL)sunriseMode {
    _sunriseMode = sunriseMode;
    for (UIView *v in _items) {
        if ([v isKindOfClass:[QuartzJoystickView class]]) {
            ((QuartzJoystickView *)v).sunriseMode = sunriseMode;
        }
    }
}

- (void)quickKeyTap:(int)glfw {
    [self closeMenu];
    q_ios_send_key(_sunriseMode, glfw, 1);
    q_ios_send_key(_sunriseMode, glfw, 0);
}

- (void)quickKeyEsc { [self quickKeyTap:256]; }
- (void)quickKeyF1  { [self quickKeyTap:290]; }
- (void)quickKeyF3  { [self quickKeyTap:292]; }
- (void)quickKeyF5  { [self quickKeyTap:294]; }
- (void)quickKeyTab { [self quickKeyTap:258]; }

- (void)quickChatAndIme {
    [self closeMenu];
    q_ios_send_key(_sunriseMode, 84, 1);
    q_ios_send_key(_sunriseMode, 84, 0);
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(90 * NSEC_PER_MSEC)), dispatch_get_main_queue(), ^{
        [self openIme];
    });
}

- (void)toggleGuiHiddenFromMenu {
    _guiHidden = !_guiHidden;
    _menuBall.controlsHidden = _guiHidden;
    [self refreshVisibility];
    [self refreshMenuPanelState];
}

- (void)toggleSprintFromMenu {
    _sprinting = !_sprinting;
    q_ios_send_key(_sunriseMode, 341, _sprinting ? 1 : 0);
    [self refreshMenuPanelState];
}

- (void)toggleHoldLeftFromMenu {
    _holdLeft = !_holdLeft;
    q_ios_send_mouse(_sunriseMode, 0, _holdLeft ? 1 : 0);
    [self refreshMenuPanelState];
}

- (void)onLookSliderChanged:(UISlider *)slider {
    float v = slider.value;
    [self.surfaceDelegate quartzSetLookSensitivity:v];
    _menuLookLabel.text = [NSString stringWithFormat:@"视角灵敏度：%.2fx", v];
}

- (void)onCursorSliderChanged:(UISlider *)slider {
    float v = slider.value;
    [self.surfaceDelegate quartzSetCursorSensitivity:v];
    _menuCursorLabel.text = [NSString stringWithFormat:@"光标灵敏度：%.2fx", v];
}

- (void)onSensSliderFinished:(UISlider *)slider {
    (void)slider;
    float lv = _menuLookSlider.value;
    float cv = _menuCursorSlider.value;
    q_ios_update_settings(^(NSMutableDictionary *d) {
        d[@"lookSensitivity"] = @(round(lv * 100.0) / 100.0);
        d[@"cursorSensitivity"] = @(round(cv * 100.0) / 100.0);
    });
}

- (void)onOpacitySliderChanged:(UISlider *)slider {
    _controlsOpacity = MIN(MAX(0.15, slider.value), 1.0);
    _menuOpacityLabel.text = [NSString stringWithFormat:@"按键透明度：%d%%", (int)round(_controlsOpacity * 100.0)];
    [self applyControlsOpacity];
}

- (void)onOpacitySliderFinished:(UISlider *)slider {
    (void)slider;
    [self saveBallSettings];
}

- (void)toggleBallSnap {
    _ballAutoSnap = !_ballAutoSnap;
    if (_ballAutoSnap) {
        _ballNormX = (_ballNormX < 0.5) ? 0.0 : 1.0;
        [self applyBallNormalizedPositionAnimated:YES];
    }
    [self saveBallSettings];
    [self refreshMenuPanelState];
}

- (void)toggleBallAutoHide {
    _ballAutoHide = !_ballAutoHide;
    [self saveBallSettings];
    [self refreshMenuPanelState];
}

- (void)toggleBallLock {
    _ballLocked = !_ballLocked;
    _menuBall.locked = _ballLocked;
    [self saveBallSettings];
    [self refreshMenuPanelState];
}

- (void)resetBallPosition {
    _ballNormX = 1.0;
    _ballNormY = 0.28;
    [self applyBallNormalizedPositionAnimated:YES];
    [self saveBallSettings];
}

// 统一 5 层 Z-Order：
//   L0: 游戏画面（SDL/Metal UIWindowLevelNormal）
//   L1: 虚拟按键 / 摇杆 / 性能 HUD（QuartzControlsOverlay）
//   L2: 悬浮球与悬浮菜单面板（_menuBackdrop / _menuPanel / _menuBall）
//   L3: 系统级弹窗宿主窗口（UIWindowLevelAlert + 1，所有 UIAlertController/Sheet 永不被控件遮挡）
//   L4: iOS 系统状态栏 / 软键盘 / 权限弹窗
- (void)presentTopmostViewController:(UIViewController *)alertVC {
    if (!alertVC) return;
    if (@available(iOS 13.0, *)) {
        UIWindowScene *scene = self.window.windowScene;
        if (!scene) {
            for (UIScene *s in [UIApplication sharedApplication].connectedScenes) {
                if ([s isKindOfClass:[UIWindowScene class]] && s.activationState == UISceneActivationStateForegroundActive) {
                    scene = (UIWindowScene *)s;
                    break;
                }
            }
        }
        if (scene) {
            UIWindow *host = [[UIWindow alloc] initWithWindowScene:scene];
            host.frame = scene.coordinateSpace.bounds;
            host.windowLevel = UIWindowLevelAlert + 1.0;
            host.backgroundColor = [UIColor clearColor];
            UIViewController *root = [[UIViewController alloc] init];
            root.view.backgroundColor = [UIColor clearColor];
            host.rootViewController = root;
            _alertHostWindow = host;
            [host makeKeyAndVisible];
            if (alertVC.popoverPresentationController) {
                alertVC.popoverPresentationController.sourceView = root.view;
                alertVC.popoverPresentationController.sourceRect = CGRectMake(
                    CGRectGetMidX(root.view.bounds), CGRectGetMidY(root.view.bounds), 1, 1);
            }
            [root presentViewController:alertVC animated:YES completion:nil];
            // 定期检测弹窗关闭后释放临时窗口，将焦点还给游戏窗口
            __weak QuartzControlsOverlay *wSelf = self;
            __weak UIWindow *wHost = host;
            __block void (^pollDismiss)(void) = nil;
            void (^checkFn)(void) = ^{
                QuartzControlsOverlay *s = wSelf;
                UIWindow *h = wHost;
                if (!s || !h) return;
                if (h.rootViewController.presentedViewController == nil) {
                    h.hidden = YES;
                    if (s->_alertHostWindow == h) s->_alertHostWindow = nil;
                    [s.window makeKeyAndVisible];
                    pollDismiss = nil;
                } else {
                    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(0.25 * NSEC_PER_SEC)), dispatch_get_main_queue(), pollDismiss);
                }
            };
            pollDismiss = [checkFn copy];
            dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(0.4 * NSEC_PER_SEC)), dispatch_get_main_queue(), pollDismiss);
            return;
        }
    }
    UIViewController *vc = self.window.rootViewController;
    if (vc) {
        [vc presentViewController:alertVC animated:YES completion:nil];
    }
}

- (void)copyDirectMpAddr {
    NSString *mpPath = [q_ios_game_root() stringByAppendingPathComponent:@"multiplayer-status.json"];
    NSDictionary *status = q_ios_read_json_file(mpPath);
    if (![status isKindOfClass:[NSDictionary class]]) status = @{};
    id portVal = status[@"localPort"];
    int port = [portVal isKindOfClass:[NSNumber class]] ? [portVal intValue] : 0;
    if (port >= 1 && port <= 65535) {
        [UIPasteboard generalPasteboard].string = [NSString stringWithFormat:@"127.0.0.1:%d", port];
    }
}

- (void)openLayoutPicker {
    UIViewController *vc = self.window.rootViewController;
    if (!vc) return;
    NSString *ctrlDir = [q_ios_game_root() stringByAppendingPathComponent:@"controls"];
    NSDictionary *ptr = q_ios_read_json_file([ctrlDir stringByAppendingPathComponent:@"active.json"]);
    NSString *currentId = ([ptr[@"id"] isKindOfClass:[NSString class]] && [ptr[@"id"] length] > 0) ? ptr[@"id"] : @"classic";

    NSMutableArray<NSArray<NSString *> *> *choices = [NSMutableArray array];
    [choices addObject:@[@"classic", @"内置默认布局"]];
    NSArray<NSString *> *files = [[NSFileManager defaultManager] contentsOfDirectoryAtPath:ctrlDir error:nil];
    for (NSString *fn in [files sortedArrayUsingSelector:@selector(localizedCaseInsensitiveCompare:)]) {
        if (![fn hasSuffix:@".json"] || [fn isEqualToString:@"active.json"] || [fn hasSuffix:@".resolved.json"]) continue;
        NSString *lid = [fn substringToIndex:fn.length - 5];
        if (lid.length == 0 || [lid isEqualToString:@"classic"]) continue;
        NSDictionary *obj = q_ios_read_json_file([ctrlDir stringByAppendingPathComponent:fn]);
        NSString *name = ([obj[@"name"] isKindOfClass:[NSString class]] && [obj[@"name"] length] > 0) ? obj[@"name"] : lid;
        [choices addObject:@[lid, name]];
    }

    UIAlertController *alert = [UIAlertController alertControllerWithTitle:@"切换控件布局"
                                                                   message:nil
                                                            preferredStyle:UIAlertControllerStyleActionSheet];
    for (NSArray<NSString *> *item in choices) {
        NSString *lid = item[0];
        NSString *label = [lid isEqualToString:currentId] ? [@"✓ " stringByAppendingString:item[1]] : item[1];
        [alert addAction:[UIAlertAction actionWithTitle:label
                                                  style:UIAlertActionStyleDefault
                                                handler:^(UIAlertAction * _Nonnull action) {
            (void)action;
            [[NSFileManager defaultManager] createDirectoryAtPath:ctrlDir withIntermediateDirectories:YES attributes:nil error:nil];
            NSData *out = [NSJSONSerialization dataWithJSONObject:@{@"id": lid} options:NSJSONWritingPrettyPrinted error:nil];
            if (out) [out writeToFile:[ctrlDir stringByAppendingPathComponent:@"active.json"] atomically:YES];
            [self reloadLayout];
            [self closeMenu];
        }]];
    }
    [alert addAction:[UIAlertAction actionWithTitle:@"取消" style:UIAlertActionStyleCancel handler:nil]];
    alert.popoverPresentationController.sourceView = _menuPanel;
    alert.popoverPresentationController.sourceRect = _menuPanel.bounds;
    [self presentTopmostViewController:alert];
}

- (void)showMpPanel {
    UIViewController *vc = self.window.rootViewController;
    if (!vc) return;
    NSString *mpPath = [q_ios_game_root() stringByAppendingPathComponent:@"multiplayer-status.json"];
    NSDictionary *status = q_ios_read_json_file(mpPath);
    if (![status isKindOfClass:[NSDictionary class]]) status = @{};
    id runningVal = status[@"running"];
    id peersVal = status[@"peers"];
    id forwardedVal = status[@"forwarded"];
    id portVal = status[@"localPort"];
    BOOL running = [runningVal isKindOfClass:[NSNumber class]] ? [runningVal boolValue] : NO;
    int peers = [peersVal isKindOfClass:[NSNumber class]] ? [peersVal intValue] : 0;
    BOOL forwarded = [forwardedVal isKindOfClass:[NSNumber class]] ? [forwardedVal boolValue] : NO;
    int port = [portVal isKindOfClass:[NSNumber class]] ? [portVal intValue] : 0;
    NSString *addr = (port >= 1 && port <= 65535) ? [NSString stringWithFormat:@"127.0.0.1:%d", port] : @"未配置";
    NSString *msg = [NSString stringWithFormat:@"联机内核：%@\n组网对端：%d 个\n端口转发：%@\n直连地址：%@",
        running ? @"运行中" : @"已停止", peers, forwarded ? @"已就位" : @"未就位", addr];
    UIAlertController *alert = [UIAlertController alertControllerWithTitle:@"联机（EasyTier）"
                                                                   message:msg
                                                            preferredStyle:UIAlertControllerStyleAlert];
    [alert addAction:[UIAlertAction actionWithTitle:@"复制直连地址" style:UIAlertActionStyleDefault handler:^(UIAlertAction * _Nonnull action) {
        (void)action;
        [UIPasteboard generalPasteboard].string = addr;
    }]];
    [alert addAction:[UIAlertAction actionWithTitle:@"返回启动器管理联机" style:UIAlertActionStyleDefault handler:^(UIAlertAction * _Nonnull action) {
        (void)action;
        [self minimizeToLauncher];
    }]];
    [alert addAction:[UIAlertAction actionWithTitle:@"关闭" style:UIAlertActionStyleCancel handler:nil]];
    [self presentTopmostViewController:alert];
}

- (void)toggleMouse {
    BOOL next = ![self.surfaceDelegate quartzIsVirtualMouseEnabled];
    [self.surfaceDelegate quartzSetVirtualMouseEnabled:next];
    q_ios_update_settings(^(NSMutableDictionary *d) {
        d[@"virtualMouseEnabled"] = @(next);
    });
    [self syncVirtualMouseBadge:next];
    [self refreshMenuPanelState];
}

- (void)toggleGrabMode {
    if ([self.surfaceDelegate respondsToSelector:@selector(quartzToggleManualGrabbed)]) {
        [self.surfaceDelegate quartzToggleManualGrabbed];
    } else {
        [self setGrabbed:!_isGrabbed];
    }
    [self refreshMenuPanelState];
}

- (void)openIme {
    [self closeMenu];
    if ([_hiddenInput isFirstResponder]) {
        [_hiddenInput resignFirstResponder];
    } else {
        [_hiddenInput becomeFirstResponder];
    }
}

- (void)screenshot {
    [self quickKeyTap:291];
}

// ---- Wave 3: 局内 FPS / 内存折线图 HUD、快捷聊天指令与一键截屏 ----

static double q_ios_memory_footprint_mb(void) {
    task_vm_info_data_t info;
    mach_msg_type_number_t count = TASK_VM_INFO_COUNT;
    kern_return_t kr = task_info(mach_task_self(), TASK_VM_INFO, (task_info_t)&info, &count);
    if (kr == KERN_SUCCESS) {
        return (double)info.phys_footprint / (1024.0 * 1024.0);
    }
    return 0.0;
}

- (void)togglePerfHud {
    [self closeMenu];
    _perfHudVisible = !_perfHudVisible;
    if (_perfHudVisible) {
        if (!_perfHudView) {
            CGFloat w = 148.0;
            CGFloat h = 48.0;
            CGFloat x = MAX(12.0, self.bounds.size.width - w - 16.0);
            _perfHudView = [[UIView alloc] initWithFrame:CGRectMake(x, 14.0, w, h)];
            _perfHudView.autoresizingMask = UIViewAutoresizingFlexibleLeftMargin | UIViewAutoresizingFlexibleBottomMargin;
            _perfHudView.backgroundColor = [UIColor colorWithWhite:0.06 alpha:0.72];
            _perfHudView.layer.cornerRadius = 10.0;
            _perfHudView.layer.borderWidth = 0.5;
            _perfHudView.layer.borderColor = [UIColor colorWithWhite:1.0 alpha:0.18].CGColor;
            _perfHudView.userInteractionEnabled = NO;

            _perfHudLabel = [[UILabel alloc] initWithFrame:CGRectMake(8.0, 4.0, w - 16.0, 16.0)];
            _perfHudLabel.font = [UIFont monospacedDigitSystemFontOfSize:10.5 weight:UIFontWeightSemibold];
            _perfHudLabel.textColor = [UIColor colorWithRed:0.35 green:0.92 blue:0.65 alpha:1.0];
            _perfHudLabel.text = @"FPS -- · RAM -- MB";
            [_perfHudView addSubview:_perfHudLabel];

            _perfGraphLayer = [CAShapeLayer layer];
            _perfGraphLayer.frame = CGRectMake(8.0, 22.0, w - 16.0, 20.0);
            _perfGraphLayer.strokeColor = [UIColor colorWithRed:0.22 green:0.74 blue:0.97 alpha:1.0].CGColor;
            _perfGraphLayer.fillColor = [UIColor clearColor].CGColor;
            _perfGraphLayer.lineWidth = 1.5;
            [_perfHudView.layer addSublayer:_perfGraphLayer];
            [self addSubview:_perfHudView];
        }
        _perfHudView.hidden = NO;
        _perfLastTimestamp = 0;
        _perfFrameCount = 0;
        _perfHistoryCount = 0;
        if (!_perfDisplayLink) {
            _perfDisplayLink = [CADisplayLink displayLinkWithTarget:self selector:@selector(onPerfDisplayLink:)];
            [_perfDisplayLink addToRunLoop:[NSRunLoop mainRunLoop] forMode:NSRunLoopCommonModes];
        }
    } else {
        _perfHudView.hidden = YES;
        [_perfDisplayLink invalidate];
        _perfDisplayLink = nil;
    }
}

- (void)onPerfDisplayLink:(CADisplayLink *)link {
    if (_perfLastTimestamp <= 0) {
        _perfLastTimestamp = link.timestamp;
        _perfFrameCount = 0;
        return;
    }
    _perfFrameCount += 1;
    CFTimeInterval dt = link.timestamp - _perfLastTimestamp;
    if (dt < 0.5) return;

    CGFloat fps = (CGFloat)_perfFrameCount / (CGFloat)dt;
    _perfLastTimestamp = link.timestamp;
    _perfFrameCount = 0;

    if (_perfHistoryCount < 24) {
        _perfFpsHistory[_perfHistoryCount++] = fps;
    } else {
        memmove(&_perfFpsHistory[0], &_perfFpsHistory[1], sizeof(CGFloat) * 23);
        _perfFpsHistory[23] = fps;
    }

    double ramMb = q_ios_memory_footprint_mb();
    _perfHudLabel.text = [NSString stringWithFormat:@"%.0f FPS · %.0f MB", fps, ramMb];

    UIBezierPath *path = [UIBezierPath bezierPath];
    CGFloat gw = _perfGraphLayer.bounds.size.width;
    CGFloat gh = _perfGraphLayer.bounds.size.height;
    for (NSInteger i = 0; i < _perfHistoryCount; i++) {
        CGFloat px = (_perfHistoryCount > 1) ? ((CGFloat)i / 23.0) * gw : 0.0;
        CGFloat norm = MIN(1.0, MAX(0.0, _perfFpsHistory[i] / 60.0));
        CGFloat py = gh - norm * gh;
        if (i == 0) [path moveToPoint:CGPointMake(px, py)];
        else [path addLineToPoint:CGPointMake(px, py)];
    }
    _perfGraphLayer.path = path.CGPath;
}

- (void)sendQuickChatCommand:(NSString *)cmd {
    if (cmd.length == 0) return;
    // 打开聊天框 (T = GLFW 84)，延迟注入文本并按 Enter (GLFW 257)
    [self quickKeyTap:84];
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(80 * NSEC_PER_MSEC)), dispatch_get_main_queue(), ^{
        q_ios_send_text(self->_sunriseMode, cmd);
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(50 * NSEC_PER_MSEC)), dispatch_get_main_queue(), ^{
            [self quickKeyTap:257];
        });
    });
}

- (void)openQuickCommandsSheet {
    [self closeMenu];
    UIViewController *vc = self.window.rootViewController;
    if (!vc) return;
    UIAlertController *sheet = [UIAlertController alertControllerWithTitle:@"快捷聊天指令"
                                                                   message:@"点击即可自动向游戏内聊天框发送指令"
                                                            preferredStyle:UIAlertControllerStyleActionSheet];
    NSArray<NSString *> *cmds = @[
        @"/home",
        @"/gamemode creative",
        @"/gamemode survival",
        @"/time set day",
        @"/weather clear",
        @"/tp ~ ~10 ~"
    ];
    for (NSString *cmd in cmds) {
        [sheet addAction:[UIAlertAction actionWithTitle:cmd style:UIAlertActionStyleDefault handler:^(UIAlertAction * _Nonnull action) {
            (void)action;
            [self sendQuickChatCommand:cmd];
        }]];
    }
    [sheet addAction:[UIAlertAction actionWithTitle:@"取消" style:UIAlertActionStyleCancel handler:nil]];
    if (sheet.popoverPresentationController) {
        sheet.popoverPresentationController.sourceView = self;
        sheet.popoverPresentationController.sourceRect = CGRectMake(CGRectGetMidX(self.bounds), CGRectGetMidY(self.bounds), 1, 1);
    }
    [self presentTopmostViewController:sheet];
}

- (void)captureOverlayScreenshot {
    [self closeMenu];
    // 先触发游戏内原生 F2 截图，同时将当前画面 PNG 落盘到 Documents/quartz-game/screenshots/
    [self quickKeyTap:291];
    UIWindow *win = self.window;
    if (!win) return;
    UIGraphicsImageRenderer *renderer = [[UIGraphicsImageRenderer alloc] initWithBounds:win.bounds];
    UIImage *img = [renderer imageWithActions:^(UIGraphicsImageRendererContext * _Nonnull ctx) {
        (void)ctx;
        [win drawViewHierarchyInRect:win.bounds afterScreenUpdates:NO];
    }];
    NSData *png = UIImagePNGRepresentation(img);
    if (png.length > 0) {
        NSString *dir = [q_ios_game_root() stringByAppendingPathComponent:@"screenshots"];
        [[NSFileManager defaultManager] createDirectoryAtPath:dir withIntermediateDirectories:YES attributes:nil error:nil];
        NSString *fname = [NSString stringWithFormat:@"quartz-ios-%ld.png", (long)[[NSDate date] timeIntervalSince1970]];
        [png writeToFile:[dir stringByAppendingPathComponent:fname] atomically:YES];
    }
}

- (void)minimizeToLauncher {
    [self closeMenu];
    quartz_ios_minimize_game_to_launcher();
}

- (void)confirmStopGame {
    UIViewController *vc = self.window.rootViewController;
    if (!vc) {
        [self stopGame];
        return;
    }
    UIAlertController *alert = [UIAlertController alertControllerWithTitle:@"结束当前游戏？"
                                                                   message:@"建议先在游戏内保存进度，确认强制退出游戏进程吗？"
                                                            preferredStyle:UIAlertControllerStyleAlert];
    [alert addAction:[UIAlertAction actionWithTitle:@"确认结束" style:UIAlertActionStyleDestructive handler:^(UIAlertAction * _Nonnull action) {
        (void)action;
        [self stopGame];
    }]];
    [alert addAction:[UIAlertAction actionWithTitle:@"取消" style:UIAlertActionStyleCancel handler:nil]];
    [self presentTopmostViewController:alert];
}

- (void)stopGame {
    [self closeMenu];
    quartz_ios_stop_active_game();
}

- (void)closeMenu {
    _menuOpen = NO;
    _menuBackdrop.hidden = YES;
    _menuPanel.hidden = YES;
    _menuBall.menuOpen = NO;
    [self scheduleBallIdleHide];
}

- (void)toggleMenu {
    if (_menuOpen) {
        [self closeMenu];
        return;
    }
    [self wakeBall];
    _menuOpen = YES;
    _menuBall.menuOpen = YES;
    [self layoutMenuPanelInBounds];
    [self refreshMenuPanelState];
    _menuBackdrop.hidden = NO;
    _menuPanel.hidden = NO;
    [self bringSubviewToFront:_menuBackdrop];
    [self bringSubviewToFront:_menuPanel];
    [self bringSubviewToFront:_menuBall];
    _menuPanel.alpha = 0.0;
    _menuPanel.transform = CGAffineTransformMakeScale(0.94, 0.94);
    [UIView animateWithDuration:0.15 animations:^{
        self->_menuPanel.alpha = 1.0;
        self->_menuPanel.transform = CGAffineTransformIdentity;
    }];
}

- (void)openSens {
    if (!_menuOpen) [self toggleMenu];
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
    [self applyControlsOpacity];
    [self bringSubviewToFront:_menuBackdrop];
    [self bringSubviewToFront:_menuPanel];
    [self bringSubviewToFront:_menuBall];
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
        q_ios_send_text(_sunriseMode, text);
        if (sendEnter) {
            dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(40 * NSEC_PER_MSEC)), dispatch_get_main_queue(), ^{
                q_ios_send_key(self->_sunriseMode, 257, 1);
                q_ios_send_key(self->_sunriseMode, 257, 0);
            });
        }
    };
    if (_isGrabbed) {
        q_ios_send_key(_sunriseMode, 84, 1);
        q_ios_send_key(_sunriseMode, 84, 0);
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
    if (_menuBall && !_ballDragging && self.bounds.size.width > 80.0 && self.bounds.size.height > 80.0) {
        [self applyBallNormalizedPositionAnimated:NO];
        if (!_menuOpen) [self scheduleBallIdleHide];
    }
    [self layoutMenuPanelInBounds];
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
            v.frame = [self frameWithCustomOffset:CGRectMake(x, y, w, h) forView:v];
        }
        [self layoutHotbarAndEditBanner:safe];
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

        v.frame = [self frameWithCustomOffset:CGRectMake(contentX + px, contentY + py, sw, sh) forView:v];
    }
    [self layoutHotbarAndEditBanner:safe];
}

- (void)setGrabbed:(BOOL)grabbed {
    if (_isGrabbed == grabbed) return;
    _isGrabbed = grabbed;
    [self refreshVisibility];
    if (_menuOpen) [self refreshMenuPanelState];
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
    BOOL hwAutoHidden = (!_editMode) && [[QuartzGameControllerManager shared] shouldAutoHideTouchControls];
    BOOL effectiveHidden = (_guiHidden || hwAutoHidden) && !_editMode;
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
        if (hwAutoHidden || (_guiHidden && !isGuiToggle)) {
            v.hidden = YES;
            continue;
        }
        BOOL layerOk = (lid == nil) || (_layerVisible[lid] ? [_layerVisible[lid] boolValue] : YES);
        BOOL modeOk = [vis isEqualToString:@"menu"] ? !_isGrabbed : ([vis isEqualToString:@"game"] ? _isGrabbed : YES);
        v.hidden = !(layerOk && modeOk);
    }
    if (_hotbarTapBar) {
        _hotbarTapBar.hidden = (!_isGrabbed || effectiveHidden || _editMode);
    }
    if (_menuBall) {
        _menuBall.controlsHidden = effectiveHidden;
        if (!_menuOpen && !_ballDragging) {
            _menuBall.alpha = hwAutoHidden ? 0.26 : (_ballTucked ? 0.35 : 0.92);
        }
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


#pragma mark - In-Game Layout Edit Mode & Hotbar Direct Tap

static NSString *const kQuartzCustomOffsetsKey = @"quartz.overlay.customOffsets.v1";

- (NSString *)itemKeyForView:(UIView *)v {
    NSDictionary *spec = [v isKindOfClass:[QuartzControlButtonView class]]
        ? ((QuartzControlButtonView *)v).spec
        : (NSDictionary *)[v.layer valueForKey:@"quartzSpec"];
    if ([spec[@"id"] isKindOfClass:[NSString class]] && [spec[@"id"] length] > 0) {
        return spec[@"id"];
    }
    if ([spec[@"label"] isKindOfClass:[NSString class]] && [spec[@"label"] length] > 0) {
        return [NSString stringWithFormat:@"lbl:%@", spec[@"label"]];
    }
    return [NSString stringWithFormat:@"idx:%lu", (unsigned long)[_items indexOfObject:v]];
}

- (void)loadCustomOffsets {
    NSDictionary *saved = [[NSUserDefaults standardUserDefaults] dictionaryForKey:kQuartzCustomOffsetsKey];
    _customOffsets = saved ? [saved mutableCopy] : [NSMutableDictionary dictionary];
}

- (void)saveCustomOffsets {
    [[NSUserDefaults standardUserDefaults] setObject:_customOffsets forKey:kQuartzCustomOffsetsKey];
}

- (CGRect)frameWithCustomOffset:(CGRect)base forView:(UIView *)v {
    NSString *key = [self itemKeyForView:v];
    NSArray<NSNumber *> *off = _customOffsets[key];
    if ([off isKindOfClass:[NSArray class]] && off.count >= 2 &&
        self.bounds.size.width > 1.0 && self.bounds.size.height > 1.0) {
        CGFloat dx = [off[0] doubleValue] * self.bounds.size.width;
        CGFloat dy = [off[1] doubleValue] * self.bounds.size.height;
        CGFloat nx = MAX(0.0, MIN(self.bounds.size.width - base.size.width, base.origin.x + dx));
        CGFloat ny = MAX(0.0, MIN(self.bounds.size.height - base.size.height, base.origin.y + dy));
        return CGRectMake(nx, ny, base.size.width, base.size.height);
    }
    return base;
}

- (void)setupEditBanner {
    _editBanner = [[UIView alloc] initWithFrame:CGRectZero];
    _editBanner.backgroundColor = [UIColor clearColor];
    _editBanner.layer.cornerRadius = 14.0;
    _editBanner.clipsToBounds = YES;
    UIVisualEffectView *bannerGlass = q_ios_make_glass_view(_editBanner.bounds, 14.0, 0.30);
    [_editBanner insertSubview:bannerGlass atIndex:0];
    _editBanner.layer.borderWidth = 1.0;
    _editBanner.layer.borderColor = [UIColor colorWithRed:0.22 green:0.74 blue:0.97 alpha:0.85].CGColor;
    _editBanner.hidden = YES;

    UILabel *lbl = [[UILabel alloc] initWithFrame:CGRectMake(12, 0, 175, 36)];
    lbl.text = @"拖动控件调整位置";
    lbl.textColor = [UIColor whiteColor];
    lbl.font = [UIFont systemFontOfSize:12 weight:UIFontWeightSemibold];
    [_editBanner addSubview:lbl];

    UIButton *resetBtn = [UIButton buttonWithType:UIButtonTypeSystem];
    resetBtn.frame = CGRectMake(190, 4, 52, 28);
    [resetBtn setTitle:@"重置" forState:UIControlStateNormal];
    [resetBtn setTitleColor:[UIColor colorWithRed:0.98 green:0.75 blue:0.14 alpha:1.0] forState:UIControlStateNormal];
    resetBtn.titleLabel.font = [UIFont systemFontOfSize:12 weight:UIFontWeightBold];
    [resetBtn addTarget:self action:@selector(resetCustomOffsets) forControlEvents:UIControlEventTouchUpInside];
    [_editBanner addSubview:resetBtn];

    UIButton *doneBtn = [UIButton buttonWithType:UIButtonTypeSystem];
    doneBtn.frame = CGRectMake(246, 4, 54, 28);
    doneBtn.backgroundColor = [UIColor colorWithRed:0.22 green:0.74 blue:0.97 alpha:0.9];
    doneBtn.layer.cornerRadius = 10.0;
    [doneBtn setTitle:@"完成" forState:UIControlStateNormal];
    [doneBtn setTitleColor:[UIColor blackColor] forState:UIControlStateNormal];
    doneBtn.titleLabel.font = [UIFont systemFontOfSize:12 weight:UIFontWeightBold];
    [doneBtn addTarget:self action:@selector(exitLayoutEditMode) forControlEvents:UIControlEventTouchUpInside];
    [_editBanner addSubview:doneBtn];

    [self addSubview:_editBanner];
}

- (void)enterLayoutEditMode {
    if (_menuOpen) [self toggleMenu];
    _editMode = YES;
    _editBanner.hidden = NO;
    [self bringSubviewToFront:_editBanner];
    for (UIView *v in _items) {
        v.layer.borderWidth = 1.5;
        v.layer.borderColor = [UIColor colorWithRed:0.22 green:0.74 blue:0.97 alpha:0.9].CGColor;
        BOOL hasPan = NO;
        for (UIGestureRecognizer *gr in v.gestureRecognizers) {
            if ([gr isKindOfClass:[UIPanGestureRecognizer class]] && gr.name && [gr.name isEqualToString:@"quartzEditPan"]) {
                hasPan = YES;
                gr.enabled = YES;
            }
        }
        if (!hasPan) {
            UIPanGestureRecognizer *pan = [[UIPanGestureRecognizer alloc] initWithTarget:self action:@selector(onEditItemPan:)];
            pan.name = @"quartzEditPan";
            [v addGestureRecognizer:pan];
        }
    }
    [self refreshVisibility];
}

- (void)exitLayoutEditMode {
    _editMode = NO;
    _editBanner.hidden = YES;
    for (UIView *v in _items) {
        v.layer.borderWidth = 0.0;
        for (UIGestureRecognizer *gr in v.gestureRecognizers) {
            if ([gr.name isEqualToString:@"quartzEditPan"]) {
                gr.enabled = NO;
            }
        }
    }
    [self saveCustomOffsets];
    [self refreshVisibility];
}

- (void)resetCustomOffsets {
    [_customOffsets removeAllObjects];
    [self saveCustomOffsets];
    [self setNeedsLayout];
    [self layoutIfNeeded];
}

- (void)onEditItemPan:(UIPanGestureRecognizer *)gr {
    if (!_editMode) return;
    UIView *v = gr.view;
    if (!v || self.bounds.size.width <= 1.0 || self.bounds.size.height <= 1.0) return;
    CGPoint delta = [gr translationInView:self];
    [gr setTranslation:CGPointZero inView:self];

    CGRect f = v.frame;
    CGFloat nx = MAX(0.0, MIN(self.bounds.size.width - f.size.width, f.origin.x + delta.x));
    CGFloat ny = MAX(0.0, MIN(self.bounds.size.height - f.size.height, f.origin.y + delta.y));
    CGFloat appliedDx = nx - f.origin.x;
    CGFloat appliedDy = ny - f.origin.y;
    v.frame = CGRectMake(nx, ny, f.size.width, f.size.height);

    NSString *key = [self itemKeyForView:v];
    NSArray<NSNumber *> *prev = _customOffsets[key];
    double curDx = (prev.count >= 2) ? [prev[0] doubleValue] : 0.0;
    double curDy = (prev.count >= 2) ? [prev[1] doubleValue] : 0.0;
    curDx += (double)(appliedDx / self.bounds.size.width);
    curDy += (double)(appliedDy / self.bounds.size.height);
    _customOffsets[key] = @[@(curDx), @(curDy)];
    if (gr.state == UIGestureRecognizerStateEnded || gr.state == UIGestureRecognizerStateCancelled) {
        [self saveCustomOffsets];
    }
}

- (void)setupHotbarTapBar {
    _hotbarTapBar = [[UIView alloc] initWithFrame:CGRectZero];
    _hotbarTapBar.backgroundColor = [UIColor clearColor];
    _hotbarTapBar.userInteractionEnabled = YES;
    _hotbarTapBar.hidden = YES;
    UITapGestureRecognizer *tap = [[UITapGestureRecognizer alloc] initWithTarget:self action:@selector(onHotbarTap:)];
    [_hotbarTapBar addGestureRecognizer:tap];
    [self insertSubview:_hotbarTapBar atIndex:0];
}

- (void)onHotbarTap:(UITapGestureRecognizer *)gr {
    if (!_isGrabbed || _guiHidden || _editMode) return;
    CGPoint pt = [gr locationInView:_hotbarTapBar];
    CGFloat w = _hotbarTapBar.bounds.size.width;
    if (w < 18.0) return;
    int slot = (int)floor((pt.x / w) * 9.0);
    if (slot < 0) slot = 0;
    if (slot > 8) slot = 8;
    int glfwKey = 49 + slot; // GLFW_KEY_1 .. GLFW_KEY_9
    BOOL sr = self.sunriseMode;
    q_ios_send_key(sr, glfwKey, 1);
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(40 * NSEC_PER_MSEC)), dispatch_get_main_queue(), ^{
        q_ios_send_key(sr, glfwKey, 0);
    });
}

- (void)layoutHotbarAndEditBanner:(UIEdgeInsets)safe {
    CGFloat W = self.bounds.size.width;
    CGFloat H = self.bounds.size.height;
    if (_editBanner) {
        CGFloat bw = 308.0;
        _editBanner.frame = CGRectMake((W - bw) * 0.5, MAX(10.0, safe.top + 8.0), bw, 36.0);
    }
    if (_hotbarTapBar && W > 200.0 && H > 120.0) {
        // Minecraft hotbar spans ~182 GUI px (9 slots) centered at the bottom.
        CGFloat hbW = MIN(W * 0.52, MAX(252.0, MIN(432.0, H * 0.62)));
        CGFloat hbH = MAX(38.0, hbW / 9.0);
        CGFloat hbX = (W - hbW) * 0.5;
        CGFloat hbY = H - hbH - MAX(4.0, safe.bottom * 0.35);
        _hotbarTapBar.frame = CGRectMake(hbX, hbY, hbW, hbH);
    }
}

@end
