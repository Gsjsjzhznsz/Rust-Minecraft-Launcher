/* CurseForge / Modrinth 分类与加载器枚举 —— 从 参照实现 源码逐字提取（2026-11-29，
   脚本 scripts/extract_cf_enums.py；中文标签抄录 参照实现 values-zh-rCN）。
   CF 分类码 = CurseForge REST categoryId；MR 分类 = facets categories 值。 */

export interface AddonCategory { id: string; label: string }

/* ---- CurseForge 分类（参照实现 CurseForgeModCategory 等枚举同款码表） ---- */
export const CF_CATEGORIES: Record<string, AddonCategory[]> = {
  mod: [
    { id: "406", label: "世界元素" },
    { id: "407", label: "生物群系" },
    { id: "410", label: "维度" },
    { id: "408", label: "矿物与资源" },
    { id: "409", label: "天然结构" },
    { id: "412", label: "科技" },
    { id: "415", label: "管道与物流" },
    { id: "4843", label: "自动化" },
    { id: "417", label: "能源" },
    { id: "4558", label: "红石" },
    { id: "436", label: "食物与烹饪" },
    { id: "416", label: "农业" },
    { id: "414", label: "运输" },
    { id: "420", label: "仓储" },
    { id: "419", label: "魔法" },
    { id: "422", label: "冒险" },
    { id: "424", label: "装饰" },
    { id: "411", label: "生物" },
    { id: "434", label: "装备" },
    { id: "423", label: "信息显示" },
    { id: "6814", label: "性能优化" },
    { id: "435", label: "服务器" },
    { id: "5191", label: "改良" },
    { id: "421", label: "支持库" },
    { id: "6947", label: "其他" },
  ],
  modpack: [
    { id: "4484", label: "多人" },
    { id: "4479", label: "硬核" },
    { id: "4483", label: "战斗" },
    { id: "4478", label: "任务" },
    { id: "4472", label: "科技" },
    { id: "4473", label: "魔法" },
    { id: "4475", label: "冒险" },
    { id: "4476", label: "探险" },
    { id: "4477", label: "小游戏" },
    { id: "4471", label: "科幻" },
    { id: "4736", label: "空岛" },
    { id: "5128", label: "原版改良" },
    { id: "4487", label: "FTB团队制作" },
    { id: "4480", label: "基于地图" },
    { id: "4481", label: "轻量" },
    { id: "4482", label: "大型" },
  ],
  resourcepack: [
    { id: "403", label: "传统" },
    { id: "399", label: "蒸汽朋克" },
    { id: "401", label: "现代风格" },
    { id: "400", label: "仿真" },
    { id: "404", label: "动态效果" },
    { id: "4465", label: "模组支持" },
    { id: "405", label: "其他" },
    { id: "393", label: "16x16像素" },
    { id: "394", label: "32x32像素" },
    { id: "395", label: "64x64像素" },
    { id: "396", label: "128x128像素" },
    { id: "397", label: "256x256像素" },
    { id: "398", label: "512x512像素及更高" },
  ],
  shaderpack: [
    { id: "6554", label: "奇幻" },
    { id: "6553", label: "仿真" },
    { id: "6555", label: "原版改良" },
  ],
  saves: [
    { id: "253", label: "冒险模式" },
    { id: "248", label: "生存模式" },
    { id: "249", label: "创造模式" },
    { id: "250", label: "游戏挑战" },
    { id: "4464", label: "模组地图" },
    { id: "251", label: "跑酷" },
    { id: "252", label: "解密" },
  ],
};

/* ---- CurseForge 加载器（参照实现 curseForgeModLoaderFilters 同款 + modLoaderType 码） ---- */
export const CF_LOADERS: { id: string; label: string; code: number }[] = [
  { id: "forge", label: "Forge", code: 1 },
  { id: "fabric", label: "Fabric", code: 4 },
  { id: "quilt", label: "Quilt", code: 5 },
  { id: "neoforge", label: "NeoForge", code: 6 },
];

/* ---- Modrinth 分类（参照实现 ModrinthModCategory 等枚举同款 facets 值） ---- */
export const MR_CATEGORIES: Record<string, AddonCategory[]> = {
  mod: [
    { id: "worldgen", label: "世界元素" },
    { id: "technology", label: "科技" },
    { id: "food", label: "食物与烹饪" },
    { id: "game-mechanics", label: "游戏机制" },
    { id: "transportation", label: "运输" },
    { id: "storage", label: "仓储" },
    { id: "magic", label: "魔法" },
    { id: "adventure", label: "冒险" },
    { id: "decoration", label: "装饰" },
    { id: "mobs", label: "生物" },
    { id: "equipment", label: "装备" },
    { id: "optimization", label: "性能优化" },
    { id: "social", label: "服务器" },
    { id: "utility", label: "改良" },
    { id: "library", label: "支持库" },
  ],
  modpack: [
    { id: "multiplayer", label: "多人" },
    { id: "optimization", label: "性能优化" },
    { id: "challenging", label: "硬核" },
    { id: "combat", label: "战斗" },
    { id: "quests", label: "任务" },
    { id: "technology", label: "科技" },
    { id: "magic", label: "魔法" },
    { id: "adventure", label: "冒险" },
    { id: "kitchen-sink", label: "大杂烩" },
    { id: "lightweight", label: "轻量" },
  ],
  resourcepack: [
    { id: "combat", label: "战斗" },
    { id: "decoration", label: "装饰" },
    { id: "vanilla-like", label: "原版改良" },
    { id: "realistic", label: "仿真" },
    { id: "modded", label: "模组支持" },
  ],
  shaderpack: [
    { id: "cartoon", label: "卡通" },
    { id: "cursed", label: "邪门" },
    { id: "fantasy", label: "奇幻" },
    { id: "realistic", label: "仿真" },
    { id: "semi-realistic", label: "半写实" },
    { id: "vanilla-like", label: "原版改良" },
    { id: "atmosphere", label: "氛围" },
    { id: "bloom", label: "泛光" },
    { id: "colored-lighting", label: "彩色照明" },
    { id: "foliage", label: "植被" },
    { id: "path-tracing", label: "路径追踪" },
    { id: "pbr", label: "PBR" },
    { id: "reflections", label: "反射" },
    { id: "shadows", label: "阴影" },
    { id: "potato", label: "“土豆”配置" },
    { id: "low", label: "低等配置" },
    { id: "medium", label: "中等配置" },
    { id: "high", label: "高等配置" },
    { id: "screenshot", label: "截图" },
  ],
};

/* ---- Modrinth Features（参照实现 ModrinthFeatures：模组分区的补充分类 facet） ---- */
export const MR_FEATURES: AddonCategory[] = [
  { id: "audio", label: "音频" },
  { id: "blocks", label: "方块" },
  { id: "core-shaders", label: "核心着色器" },
  { id: "entities", label: "实体" },
  { id: "environment", label: "环境" },
  { id: "fonts", label: "字体" },
  { id: "gui", label: "GUI" },
  { id: "items", label: "物品" },
  { id: "locale", label: "本地化" },
  { id: "models", label: "模型" },
];

/* ---- 加载器（参照实现 modrinthModLoaderFilters 同款顺序：Fabric 先） ---- */
export const MR_LOADERS: AddonCategory[] = [
  { id: "fabric", label: "Fabric" },
  { id: "forge", label: "Forge" },
  { id: "neoforge", label: "NeoForge" },
  { id: "quilt", label: "Quilt" },
];
