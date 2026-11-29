# -*- coding: utf-8 -*-
"""生成 ui/src/styles/zl2.css —— ZL2 UI 设计语言 1:1 迁移的 Token 层。

蓝本（唯一来源）：
  ZalithLauncher/ZalithLauncher2 ui/theme/Color.kt
    —— 七套预设 MD3 色板（Embermire/VelvetRose/Mistwave/Glacier/
       VerdantField/UrbanAsh/VerdantDawn）× 明暗两版，全部精确抄录。
  ui/theme/Palette.kt 的语义映射：
    backgroundColor()  = colorScheme.surfaceContainer      → --bg-app
    onBackgroundColor()= colorScheme.onSurfaceVariant      → --text-dim / 正文
    cardColor()        = colorScheme.surfaceBright         → --bg-panel
    onCardColor()      = colorScheme.onSurface             → --text
    itemColor()        = dark: surfaceVariant / light: surface@2dp → --bg-inset
    cardTitleColor()   = surface @ 50%                     → 卡片标题条
  ui/theme/Theme.kt：MaterialExpressiveTheme + Typography()（MD3 原生字阶）
  ui/components/BackgroundCard.kt：平面卡（elevation 0，无边框），CardDefaults.shape=12dp
  ui/components/_SimpleRail.kt TextRailItem：选中胶囊 = secondaryContainer /
    onSecondaryContainer，extraLarge 圆角，300ms FastOutSlowIn 中心扩散。

运行：python scripts/gen_zl2_css.py  （幂等重写 zl2.css）
"""
import os

# 每套主题： (id, 中文名, 英文名, 明, 暗)
# scheme 键为 MD3 colorScheme 语义槽；值取自 ZL2 Color.kt 逐字抄录。
def hx(v: str) -> str:
    """0xRRGGBB / 0xAARRGGBB(alpha=FF) → #RRGGBB"""
    assert v.startswith("0x"), v
    body = v[2:]
    if len(body) == 8:
        assert body[:2].upper() == "FF", (v, "ZL2 色值应全不透明")
        body = body[2:]
    assert len(body) == 6, v
    return "#" + body.upper()


def _rgb(h: str) -> tuple:
    return (int(h[1:3], 16), int(h[3:5], 16), int(h[5:7], 16))


def _solid(hex_color: str, alpha: float) -> str:
    r, g, b = _rgb(hex_color)
    return "rgba(%d, %d, %d, %.2f)" % (r, g, b, alpha)


def scheme(
    primary, on_primary, primary_container, on_primary_container,
    secondary, on_secondary, secondary_container, on_secondary_container,
    tertiary, on_tertiary, tertiary_container, on_tertiary_container,
    error, on_error, error_container, on_error_container,
    surface, on_surface, surface_variant, on_surface_variant,
    outline, outline_variant,
    inverse_surface, inverse_on_surface,
    surface_dim, surface_bright,
    sc_lowest, sc_low, sc, sc_high, sc_highest,
):
    return {k: hx(v) for k, v in dict(
        primary=primary, on_primary=on_primary,
        primary_container=primary_container, on_primary_container=on_primary_container,
        secondary=secondary, on_secondary=on_secondary,
        secondary_container=secondary_container, on_secondary_container=on_secondary_container,
        tertiary=tertiary, on_tertiary=on_tertiary,
        tertiary_container=tertiary_container, on_tertiary_container=on_tertiary_container,
        error=error, on_error=on_error,
        error_container=error_container, on_error_container=on_error_container,
        surface=surface, on_surface=on_surface,
        surface_variant=surface_variant, on_surface_variant=on_surface_variant,
        outline=outline, outline_variant=outline_variant,
        inverse_surface=inverse_surface, inverse_on_surface=inverse_on_surface,
        surface_dim=surface_dim, surface_bright=surface_bright,
        sc_lowest=sc_lowest, sc_low=sc_low, sc=sc, sc_high=sc_high, sc_highest=sc_highest,
    ).items()}

THEMES = [
    ("zl2-embermire", "釉烬", "Embermire",
        # ---- Embermire Light（ZL2 默认主题）----
        scheme("0xA63A17", "0xFFFFFFFF", "0xFE7A52", "0x2F0700",
               "0x894F3D", "0xFFFFFFFF", "0xFFBBA7", "0x5C2B1C",
               "0x6E5E00", "0xFFFFFFFF", "0xBAA015", "0x1A1500",
               "0xBA1A1A", "0xFFFFFFFF", "0xFFDAD6", "0x410002",
               "0xFFF8F6", "0x241916", "0xFCDBD3", "0x58423B",
               "0x8B716A", "0xDFC0B7",
               "0x3B2D2A", "0xFFEDE8", "0xEBD5D0", "0xFFF8F6",
               "0xFFFFFFFF", "0xFFF1ED", "0xFFE9E4", "0xFAE3DD", "0xF4DED8"),
        # ---- Embermire Dark ----
        scheme("0xFFB59F", "0x5F1600", "0xC4502B", "0xFFFFFFFF",
               "0xFFB59F", "0x512214", "0x643122", "0xFFC8B9",
               "0xF0D44C", "0x393000", "0xC4AA22", "0x272000",
               "0xFFB4AB", "0x690005", "0x93000A", "0xFFDAD6",
               "0x1C110E", "0xF4DED8", "0x58423B", "0xDFC0B7",
               "0xA68B83", "0x58423B",
               "0xF4DED8", "0x3B2D2A", "0x1C110E", "0x443632",
               "0x160C09", "0x241916", "0x291D19", "0x342723", "0x3F322E")),
    ("zl2-velvet-rose", "绒玫", "Velvet Rose",
        scheme("0x723D57", "0xFFFFFFFF", "0x9B607C", "0xFFFFFFFF",
               "0x725762", "0xFFFFFFFF", "0xFFDAE8", "0x5B414D",
               "0x773F27", "0xFFFFFFFF", "0xA26247", "0xFFFFFFFF",
               "0xBA1A1A", "0xFFFFFFFF", "0xFFDAD6", "0x410002",
               "0xFFF8F8", "0x1F1A1C", "0xF1DEE4", "0x504348",
               "0x827378", "0xD4C2C8",
               "0x352F31", "0xF9EEF0", "0xE2D7DA", "0xFFF8F8",
               "0xFFFFFFFF", "0xFCF1F3", "0xF7EBED", "0xF1E5E8", "0xEBE0E2"),
        scheme("0xF9B2D2", "0x4F2039", "0x915873", "0xFFFFFFFF",
               "0xE0BDCB", "0x412A34", "0x4F3641", "0xEBC7D5",
               "0xFFB598", "0x52220C", "0x97593F", "0xFFFFFFFF",
               "0xFFB4AB", "0x690005", "0x93000A", "0xFFDAD6",
               "0x171214", "0xEBE0E2", "0x504348", "0xD4C2C8",
               "0x9D8C92", "0x504348",
               "0xEBE0E2", "0x352F31", "0x171214", "0x3E373A",
               "0x120D0F", "0x1F1A1C", "0x241E20", "0x2E282A", "0x393335")),
    ("zl2-mistwave", "雾澜", "Mistwave",
        scheme("0x426469", "0xFFFFFFFF", "0xB1D5DB", "0x1E4146",
               "0x546163", "0xFFFFFFFF", "0xD8E6E9", "0x3E4B4D",
               "0x655975", "0xFFFFFFFF", "0xD8C9E9", "0x423751",
               "0xBA1A1A", "0xFFFFFFFF", "0xFFDAD6", "0x410002",
               "0xFAF9F9", "0x1A1C1C", "0xDDE4E5", "0x414849",
               "0x71787A", "0xC1C8C9",
               "0x2F3131", "0xF1F1F0", "0xDADADA", "0xFAF9F9",
               "0xFFFFFFFF", "0xF4F3F3", "0xEEEEEE", "0xE8E8E8", "0xE3E2E2"),
        scheme("0xCEF3F9", "0x11353A", "0xA5C9CF", "0x14383D",
               "0xBBC9CB", "0x263335", "0x333F41", "0xC5D3D6",
               "0xF5E9FF", "0x362C45", "0xCCBDDD", "0x392F48",
               "0xFFB4AB", "0x690005", "0x93000A", "0xFFDAD6",
               "0x121414", "0xE3E2E2", "0x414849", "0xC1C8C9",
               "0x8B9293", "0x414849",
               "0xE3E2E2", "0x2F3131", "0x121414", "0x38393A",
               "0x0D0E0F", "0x1A1C1C", "0x1E2020", "0x292A2A", "0x333535")),
    ("zl2-glacier", "冰川", "Glacier",
        scheme("0x006684", "0xFFFFFFFF", "0x4CAFD6", "0x001B26",
               "0x426372", "0xFFFFFFFF", "0xCAECFE", "0x2E4F5D",
               "0x794C91", "0xFFFFFFFF", "0xC390DB", "0x2B0041",
               "0xBA1A1A", "0xFFFFFFFF", "0xFFDAD6", "0x410002",
               "0xF6FAFD", "0x181C1F", "0xDAE4EA", "0x3E484E",
               "0x6E797E", "0xBEC8CE",
               "0x2D3134", "0xEEF1F4", "0xD7DADE", "0xF6FAFD",
               "0xFFFFFFFF", "0xF0F4F7", "0xEBEEF1", "0xE5E9EC", "0xDFE3E6"),
        scheme("0x73D2FB", "0x003546", "0x007EA2", "0xFFFFFFFF",
               "0xAACBDD", "0x113442", "0x204250", "0xB4D6E8",
               "0xE7B3FF", "0x471C5F", "0xAF7EC7", "0x000000",
               "0xFFB4AB", "0x690005", "0x93000A", "0xFFDAD6",
               "0x101416", "0xDFE3E6", "0x3E484E", "0xBEC8CE",
               "0x889298", "0x3E484E",
               "0xDFE3E6", "0x2D3134", "0x101416", "0x353A3C",
               "0x0A0F11", "0x181C1F", "0x1C2023", "0x262B2D", "0x313538")),
    ("zl2-verdant-field", "原野暮光", "Verdant Field",
        scheme("0x676014", "0xFFFFFFFF", "0xEFE58B", "0x1F1C00",
               "0x635F41", "0xFFFFFFFF", "0xEAE3BE", "0x1E1C05",
               "0x406653", "0xFFFFFFFF", "0xC1ECD4", "0x002114",
               "0xBA1A1A", "0xFFFFFFFF", "0xFFDAD6", "0x410002",
               "0xFEF9EB", "0x1D1C14", "0xE7E3D0", "0x49473A",
               "0x7A7768", "0xCBC7B5",
               "0x323128", "0xF5F0E3", "0xDEDACC", "0xFEF9EB",
               "0xFFFFFFFF", "0xF8F3E6", "0xF2EEE0", "0xEDE8DA", "0xE7E2D5"),
        scheme("0xD2C972", "0x353100", "0x4E4800", "0xEFE58B",
               "0xCDC7A3", "0x343117", "0x4B482C", "0xEAE3BE",
               "0xA6D0B9", "0x0F3727", "0x284E3C", "0xC1ECD4",
               "0xFFB4AB", "0x690005", "0x93000A", "0xFFDAD6",
               "0x15140C", "0xE7E2D5", "0x49473A", "0xCBC7B5",
               "0x949181", "0x49473A",
               "0xE7E2D5", "0x323128", "0x15140C", "0x3B3930",
               "0x0F0E07", "0x1D1C14", "0x212017", "0x2C2A21", "0x37352C")),
    ("zl2-urban-ash", "钛影", "Urban Ash",
        scheme("0x5E5E5F", "0xFFFFFFFF", "0xAEAEAE", "0x222324",
               "0x5F5E5E", "0xFFFFFFFF", "0xE8E6E5", "0x4A4A4A",
               "0x615D5F", "0xFFFFFFFF", "0xB2ADAF", "0x252324",
               "0xBA1A1A", "0xFFFFFFFF", "0xFFDAD6", "0x410002",
               "0xFCF8F8", "0x1C1B1B", "0xE0E3E3", "0x444748",
               "0x747878", "0xC4C7C7",
               "0x313030", "0xF4F0EF", "0xDDD9D9", "0xFCF8F8",
               "0xFFFFFFFF", "0xF7F3F2", "0xF1EDEC", "0xEBE7E7", "0xE5E2E1"),
        scheme("0xC7C6C6", "0x2F3131", "0x9B9B9B", "0x0B0C0D",
               "0xC8C6C6", "0x303030", "0x3D3D3D", "0xD3D0D0",
               "0xCBC5C7", "0x323031", "0xA09B9D", "0x0F0D0F",
               "0xFFB4AB", "0x690005", "0x93000A", "0xFFDAD6",
               "0x141313", "0xE5E2E1", "0x444748", "0xC4C7C7",
               "0x8E9192", "0x444748",
               "0xE5E2E1", "0x313030", "0x141313", "0x3A3939",
               "0x0E0E0E", "0x1C1B1B", "0x201F1F", "0x2A2A2A", "0x353434")),
    ("zl2-verdant-dawn", "静林之晨", "Verdant Dawn",
        scheme("0x004814", "0xFFFFFFFF", "0x276E31", "0xFFFFFFFF",
               "0x4A6548", "0xFFFFFFFF", "0xCFEFCA", "0x365135",
               "0x003C77", "0xFFFFFFFF", "0x2960A6", "0xFFFFFFFF",
               "0xBA1A1A", "0xFFFFFFFF", "0xFFDAD6", "0x410002",
               "0xF7FBF2", "0x181D18", "0xDCE5D7", "0x40493E",
               "0x707A6D", "0xC0C9BB",
               "0x2D322C", "0xEEF2E9", "0xD8DBD3", "0xF7FBF2",
               "0xFFFFFFFF", "0xF1F5EC", "0xECEFE6", "0xE6E9E1", "0xE0E4DB"),
        scheme("0x8ED88E", "0x00390F", "0x005219", "0xA6F2A5",
               "0xB0CFAB", "0x1C361D", "0x294329", "0xB9D9B5",
               "0xA7C8FF", "0x003061", "0x004688", "0xD1E0FF",
               "0xFFB4AB", "0x690005", "0x93000A", "0xFFDAD6",
               "0x101410", "0xE0E4DB", "0x40493E", "0xC0C9BB",
               "0x8A9386", "0x40493E",
               "0xE0E4DB", "0x2D322C", "0x101410", "0x363A34",
               "0x0B0F0B", "0x181D18", "0x1C211B", "0x272B26", "0x323630")),
]


def mix(hex_color: str, other: tuple, ratio: float) -> str:
    """把 other（rgb 三元组 0-255）以 ratio 比例混入 hex_color（MD3 state layer 等效色）。"""
    r = int(hex_color[1:3], 16); g = int(hex_color[3:5], 16); b = int(hex_color[5:7], 16)
    r2 = round(r * (1 - ratio) + other[0] * ratio)
    g2 = round(g * (1 - ratio) + other[1] * ratio)
    b2 = round(b * (1 - ratio) + other[2] * ratio)
    return "#%02X%02X%02X" % (r2, g2, b2)


def token_block(s: dict, dark: bool) -> str:
    on = (0x00, 0x00, 0x00) if not dark else (0xFF, 0xFF, 0xFF)
    # itemColor()：light = surface@2dp ≈ surfaceContainerHigh；dark = surfaceVariant
    bg_inset = s["sc_high"] if not dark else s["surface_variant"]
    # 输入框/搜索条（MD3 filled field / SearchBar）
    bg_field = s["sc_high"] if not dark else s["surface_variant"]
    ok_c = "#1B6E3C" if not dark else "#8BD99B"
    warn_c = "#7A5900" if not dark else "#FFB947"
    L = []
    L.append("  color-scheme: %s;" % ("dark" if dark else "light"))
    # 表面
    L.append('  --bg-app: %s;' % s["sc"])
    L.append('  --bg-panel: %s;' % s["surface_bright"])
    L.append('  --bg-panel-2: %s;' % s["sc_high"])
    L.append('  --bg-inset: %s;' % bg_inset)
    L.append('  --bg-field: %s;' % bg_field)
    L.append('  --bg-nav: %s;' % s["sc"])
    L.append('  --bg-hover: rgba(%d, %d, %d, 0.08);' % _rgb(s["on_surface_variant"]))
    L.append('  --bg-active: rgba(%d, %d, %d, 0.12);' % _rgb(s["on_surface_variant"]))
    # 边框
    L.append('  --border-w: 1px;')
    L.append('  --border: %s;' % s["outline_variant"])
    L.append('  --border-strong: %s;' % s["outline"])
    L.append('  --border-dim: %s;' % s["outline_variant"])
    # 文本
    L.append('  --text: %s;' % s["on_surface"])
    L.append('  --text-dim: %s;' % s["on_surface_variant"])
    L.append('  --text-faint: %s;' % s["outline"])
    L.append('  --text-on-accent: %s;' % s["on_primary"])
    # 主色 / 语义色
    L.append('  --accent: %s;' % s["primary"])
    L.append('  --accent-hover: %s;' % mix(s["primary"], on, 0.10))
    L.append('  --accent-dim: rgba(%d, %d, %d, 0.12);' % _rgb(s["primary"]))
    L.append('  --accent-border: %s;' % s["primary"])
    L.append('  --accent-2: %s;' % s["tertiary"])
    L.append('  --accent-2-dim: rgba(%d, %d, %d, 0.10);' % _rgb(s["tertiary"]))
    L.append('  --ok: %s;  --ok-dim: %s;' % (ok_c, _solid(ok_c, 0.16)))
    L.append('  --warn: %s;  --warn-dim: %s;' % (warn_c, _solid(warn_c, 0.16)))
    L.append('  --err: %s;  --err-dim: %s;' % (s["error"], _solid(s["error"], 0.14)))
    L.append('  --info: %s;  --info-dim: %s;' % (s["secondary"], _solid(s["secondary"], 0.12)))
    L.append('  --purple: %s;  --purple-dim: %s;' % (s["tertiary"], _solid(s["tertiary"], 0.12)))
    # MD3 容器色（结构规则直接消费）
    L.append('  --secondary-container: %s;  --on-secondary-container: %s;'
             % (s["secondary_container"], s["on_secondary_container"]))
    L.append('  --primary-container: %s;  --on-primary-container: %s;'
             % (s["primary_container"], s["on_primary_container"]))
    L.append('  --inverse-surface: %s;  --inverse-on-surface: %s;'
             % (s["inverse_surface"], s["inverse_on_surface"]))
    # 形状（MD3：卡 medium 12 / 控件 small 8 / 对话框菜单 extraLarge 28）
    L.append('  --r-lg: 12px;')
    L.append('  --r-md: 16px;')
    L.append('  --r-sm: 8px;')
    L.append('  --r-pill: 999px;')
    # 阴影：ZL2 BackgroundCard elevation=0（平面卡）；弹层 = MD3 elevation3
    L.append('  --shadow-card: none;')
    L.append('  --shadow-pop: 0 8px 24px rgba(0, 0, 0, 0.28);')
    L.append('  --shadow-accent: none;')
    # 字体（ZL2 Typography() = MD3 原生字阶；Roboto / 系统黑体栈）
    L.append('  --font-body: "Roboto", "Noto Sans SC", "PingFang SC", "Microsoft YaHei", system-ui, -apple-system, "Segoe UI", sans-serif;')
    L.append('  --font-display: "Roboto", "Noto Sans SC", "PingFang SC", "Microsoft YaHei", system-ui, -apple-system, sans-serif;')
    L.append('  --font-mono: "JetBrains Mono", "Cascadia Code", ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;')
    L.append('  --fs-body: 15px;')
    L.append('  --weight-display: 400;')
    L.append('  --ls-display: 0;')
    L.append('  --tt-display: none;')
    L.append('  --tt-label: none;')
    L.append('  --ls-label: 0.01em;')
    # 控件姿态：ZL2 ScalingActionButton 按压缩放 0.95，无悬停位移
    L.append('  --btn-hover-t: none;')
    L.append('  --btn-active-t: scale(0.95);')
    L.append('  --nav-indicator: 0px;')
    # 动效（MaterialExpressive / MD3 曲线）
    L.append('  --motion-fast: 150ms;')
    L.append('  --motion-nav: 250ms;')
    L.append('  --motion-surface: 300ms;')
    L.append('  --motion-status: 200ms;')
    L.append('  --ease-out: cubic-bezier(0.05, 0.7, 0.1, 1);')
    L.append('  --ease-standard: cubic-bezier(0.2, 0, 0, 1);')
    L.append('  --ease-emphasized: cubic-bezier(0.05, 0.7, 0.1, 1);')
    # 材质：MD3 全部实色表面，无玻璃
    L.append('  --panel-blur: none;')
    # 控制台（MD3 深色代码面 = surfaceContainerLowest）
    L.append('  --console-bg: %s;' % s["sc_lowest"])
    L.append('  --console-text: %s;' % s["on_surface_variant"])
    L.append('  --console-err: %s;' % s["error"])
    L.append('  --console-sys: %s;' % s["tertiary"])
    L.append('  --console-dim: %s;' % s["outline"])
    L.append('  --selection-bg: rgba(%d, %d, %d, 0.30);' % _rgb(s["primary"]))
    # 结构
    L.append('  --sidebar-w: 232px;')
    L.append('  --card-pad: 16px;')
    return "\n".join(L)


def _rgb_removed():
    pass


STRUCTURAL = r'''
/* ============================================================
   ZL2 结构规则（组件语言层，全部消费上方 Token，七套共享）
   蓝本：BackgroundCard（平面卡无边框）、TextRailItem（胶囊选中）、
   ScalingActionButton（按压缩放）、Palette.kt 语义映射、
   MainScreen.kt（顶栏 40dp 无底色）、TaskMenu（extraLarge 圆角浮层）。
   ============================================================ */

/* 表面：卡片无边框平面（BackgroundCard elevation 0） */
[data-theme^="zl2-"] .panel { border-color: transparent; }
[data-theme^="zl2-"] .version-list { border-color: transparent; }
[data-theme^="zl2-"] .backdrop { background-image: none; }

/* 侧栏 = ZL2 直接坐在 surfaceContainer 上，无玻璃层 */
[data-theme^="zl2-"] .sidebar {
  background: transparent;
  border-right-color: transparent;
  -webkit-backdrop-filter: none;
  backdrop-filter: none;
}
/* 顶栏 = MainScreen 40dp 窄条，无底色无描边 */
[data-theme^="zl2-"] .topbar {
  background: transparent;
  border-bottom-color: transparent;
  -webkit-backdrop-filter: none;
  backdrop-filter: none;
  padding: 6px 12px;
}
[data-theme^="zl2-"] .topbar .brand-name { font-weight: 500; font-size: 15px; }
[data-theme^="zl2-"] .topbar-rail-btn { border-color: transparent; }
[data-theme^="zl2-"] .topbar-rail-btn:hover { background: var(--bg-hover); }

/* 导航项 = TextRailItem：选中胶囊 secondaryContainer，无左侧指示条 */
[data-theme^="zl2-"] .nav { padding: 0 6px; }
[data-theme^="zl2-"] .nav-item { border-radius: 999px; font-weight: 500; }
[data-theme^="zl2-"] .nav-item.active::before { display: none; }
[data-theme^="zl2-"] .nav-item.active {
  background: var(--secondary-container);
  color: var(--on-secondary-container);
}
[data-theme^="zl2-"] .bottom-nav { border-radius: 28px; border-color: transparent; }
[data-theme^="zl2-"] .bottom-nav .nav-item { border-radius: 999px; }

/* 按钮 = MD3 pill + 无描边；主按钮无彩色投影 */
[data-theme^="zl2-"] .btn {
  border-color: transparent;
  border-radius: 999px;
  min-height: 40px;
  font-weight: 500;
}
[data-theme^="zl2-"] .btn-primary { box-shadow: none; }
[data-theme^="zl2-"] .btn-ghost:hover { border-color: transparent; background: var(--bg-hover); }
[data-theme^="zl2-"] .btn-danger { background: var(--err-dim); border-color: transparent; color: var(--err); }
[data-theme^="zl2-"] .btn-danger:hover { border-color: transparent; filter: brightness(0.96); }
/* 启动按钮 = MD3 FAB：primaryContainer + 16dp 圆角 + primary 图标 */
[data-theme^="zl2-"] .btn-launch {
  border-color: transparent;
  border-radius: 16px;
  background: var(--primary-container);
  color: var(--on-primary-container);
  box-shadow: none;
  font-weight: 500;
  font-size: 16px;
}
[data-theme^="zl2-"] .btn-launch:hover { background: var(--primary-container); filter: brightness(0.95); transform: none; }

/* Chips = MD3 8dp；选中 = secondaryContainer */
[data-theme^="zl2-"] .chip { border-radius: 8px; }
[data-theme^="zl2-"] .chip.active {
  background: var(--secondary-container);
  border-color: transparent;
  color: var(--on-secondary-container);
}

/* 输入 = MD3 filled field：surfaceVariant 实底、无描边、8dp；焦点 primary 描边 */
[data-theme^="zl2-"] input, [data-theme^="zl2-"] select, [data-theme^="zl2-"] textarea {
  background: var(--bg-field);
  border-color: transparent;
  border-radius: 8px;
}
[data-theme^="zl2-"] input:focus, [data-theme^="zl2-"] select:focus, [data-theme^="zl2-"] textarea:focus {
  border-color: var(--accent);
  box-shadow: none;
  background: var(--bg-field);
}
[data-theme^="zl2-"] .search-box {
  border-color: transparent;
  border-radius: 999px;
  background: var(--bg-field);
  -webkit-backdrop-filter: none;
  backdrop-filter: none;
}
[data-theme^="zl2-"] .search-box:focus-within { border-color: var(--accent); box-shadow: none; }
[data-theme^="zl2-"] select option, [data-theme^="zl2-"] select optgroup { background: var(--bg-panel-2); }

/* 文字 = MD3 字阶：页面标题 headlineSmall 22/400，卡题 titleSmall 500 */
[data-theme^="zl2-"] .page-head h2 { font-size: 22px; font-weight: 400; }
[data-theme^="zl2-"] .card-title-row h3 { font-weight: 500; }
[data-theme^="zl2-"] .brand-name { font-weight: 500; }

/* Toast = MD3 snackbar：inverseSurface 实底 */
[data-theme^="zl2-"] .toast {
  background: var(--inverse-surface);
  color: var(--inverse-on-surface);
  border: none;
  border-radius: 8px;
  -webkit-backdrop-filter: none;
  backdrop-filter: none;
}
[data-theme^="zl2-"] .toast.ok, [data-theme^="zl2-"] .toast.err { border-color: transparent; }

/* 进度 = MD3 LinearProgressIndicator：4dp、无描边 */
[data-theme^="zl2-"] .progress-bar { border: none; height: 6px; background: var(--bg-inset); }
[data-theme^="zl2-"] .task-bar { border-radius: 2px; background: var(--bg-inset); }

/* 品牌图形 */
[data-theme^="zl2-"] .logo { border-radius: 24px; box-shadow: none; }
[data-theme^="zl2-"] .avatar { border-color: transparent; }
[data-theme^="zl2-"] .td-dot, [data-theme^="zl2-"] .tp-btn { border-radius: 8px; }
[data-theme^="zl2-"] .tp-btn { border-color: transparent; box-shadow: none; }
[data-theme^="zl2-"] .tp-preview .tp-btn { border-color: transparent; }
[data-theme^="zl2-"] .tp-card { border-radius: 12px; }

/* 状态徽标：MD3 容器语义（无边框） */
[data-theme^="zl2-"] .badge { border: none; }
[data-theme^="zl2-"] .badge-dim { background: var(--bg-inset); }
[data-theme^="zl2-"] .account-card.selected { border-color: var(--accent); background: var(--bg-hover); }

/* 分隔线（MD3 divider = outlineVariant） */
[data-theme^="zl2-"] .v-row { border-bottom-color: var(--border-dim); }
[data-theme^="zl2-"] .kv { border-bottom-color: var(--border-dim); }
[data-theme^="zl2-"] .sidebar-foot { border-top-color: var(--border-dim); }
[data-theme^="zl2-"] .instance-settings { border-top-color: var(--border-dim); }
[data-theme^="zl2-"] .perm-banner { border-radius: 12px; }

/* 任务侧板 = ZL2 TaskMenu：实色 surfaceContainer + elevation 阴影，无玻璃 */
[data-theme^="zl2-"] .task-panel {
  background: var(--bg-app) !important;
  border-left: none;
  box-shadow: 0 6px 24px rgba(0, 0, 0, 0.32) !important;
  -webkit-backdrop-filter: none !important;
  backdrop-filter: none !important;
}
[data-theme^="zl2-"] .task-card {
  background: var(--bg-panel) !important;
  border: none;
  -webkit-backdrop-filter: none !important;
  backdrop-filter: none !important;
}
[data-theme^="zl2-"] .task-card.task-err { border: none; box-shadow: inset 0 0 0 1px var(--err); }

/* 选中态文字统一 onSecondaryContainer */
[data-theme^="zl2-"] .motion-switch.on .knob { background: var(--secondary-container); border-color: var(--secondary-container); }
[data-theme^="zl2-"] .motion-switch.on .knob::after { background: var(--on-secondary-container); }
'''


def main():
    out = []
    out.append("/* ================================================================")
    out.append("   Quartz —— ZL2 设计语言层（zl2.css，由 scripts/gen_zl2_css.py 生成）")
    out.append("   ----------------------------------------------------------------")
    out.append("   蓝本：ZalithLauncher2 ui/theme/Color.kt 七套预设 MD3 色板逐字抄录，")
    out.append("   Palette.kt 语义映射（背景=surfaceContainer / 卡=surfaceBright /")
    out.append("   正文=onSurfaceVariant / 卡上文字=onSurface / 条目=itemColor），")
    out.append("   BackgroundCard 平面卡（0 阴影无边框）、TextRailItem 胶囊选中、")
    out.append("   MaterialExpressiveTheme + MD3 Typography。")
    out.append("   深色模式：html[data-mode=\"dark\"]（跟随系统/浅色/深色，仅 ZL2 族响应）。")
    out.append("   请勿手改本文件——修改请编辑生成脚本后重跑。")
    out.append("   ================================================================ */")
    out.append("")
    for tid, zh, en, light, dark in THEMES:
        out.append("/* ---- %s（%s）· Light ---- */" % (zh, en))
        out.append('[data-theme="%s"] {' % tid)
        out.append(token_block(light, dark=False))
        out.append("}")
        out.append("")
        out.append("/* ---- %s（%s）· Dark ---- */" % (zh, en))
        out.append('[data-theme="%s"][data-mode="dark"] {' % tid)
        out.append(token_block(dark, dark=True))
        out.append("}")
        out.append("")
    out.append(STRUCTURAL)
    target = os.path.join(os.path.dirname(__file__), "..",
                          "apps/shell-tauri/ui/src/styles/zl2.css")
    target = os.path.normpath(target)
    with open(target, "w", encoding="utf-8") as f:
        f.write("\n".join(out))
    print("written:", target, len("\n".join(out)), "bytes")


if __name__ == "__main__":
    main()
