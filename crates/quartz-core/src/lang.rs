//! MC 语言自动同步：BCP-47 / 系统 Locale 标签 → 版本感知 MC 语言代码 + options.txt 落盘。
//!
//! 覆盖所有平台与引擎（Android Java / Android Sunrise / iOS Java / iOS Sunrise / 桌面端）：
//! - 脚本优先的中文判定：`zh-Hans-HK` / `zh-Hans-MO` / `zh-Hans-SG` → `zh_cn`，不误判为繁体或非法 `zh_hans`；
//! - 单段语言标签默认地区补全：`ja` → `ja_jp`、`ko` → `ko_kr`、`ru` → `ru_ru`、`es` → `es_es` 等；
//! - MC 版本兼容：
//!   - MC `< 1.13` 不存在 `zh_hk` 语言包，自动降级为 `zh_tw`；
//!   - MC `<= 1.10.2` 资源文件要求地区码大写（`zh_CN`、`zh_TW`、`en_US`），自动转换大小写；
//! - 仅在 `options.txt` 缺失 `lang:` 行时写入，永不覆盖用户在游戏内手动选择的语言。

/// 从版本 ID（如 `"1.12.2"`、`"1.10.2-forge-12.18.3.2511"`、`"fabric-loader-0.16.5-1.20.4"`、`"26.1"`）
/// 中解析 Minecraft 主/次/修订版本号 `(major, minor, patch)`。
pub fn parse_mc_version(mc_version: &str) -> Option<(u32, u32, u32)> {
    // 按非版本号分隔符拆段扫描，优先找 `1.<minor>[.<patch>]` 或新纪元 `<20+>.<minor>`
    for token in mc_version.split(|c: char| !(c.is_ascii_digit() || c == '.')) {
        if token.is_empty() || !token.contains('.') {
            continue;
        }
        let nums: Vec<u32> = token
            .split('.')
            .filter_map(|p| p.parse::<u32>().ok())
            .collect();
        if nums.len() >= 2 {
            let major = nums[0];
            let minor = nums[1];
            let patch = nums.get(2).copied().unwrap_or(0);
            if major == 1 || major >= 20 {
                return Some((major, minor, patch));
            }
        }
    }
    None
}

/// 单段语言标签的默认地区映射（防止系统仅返回 `ja`/`ko`/`ru` 时落盘为 MC 无法识别的单段码）。
fn default_region_for_lang(lang: &str) -> Option<&'static str> {
    match lang {
        "en" => Some("en_us"),
        "ja" => Some("ja_jp"),
        "ko" => Some("ko_kr"),
        "ru" => Some("ru_ru"),
        "es" => Some("es_es"),
        "vi" => Some("vi_vn"),
        "fr" => Some("fr_fr"),
        "de" => Some("de_de"),
        "pt" => Some("pt_br"),
        "it" => Some("it_it"),
        "nl" => Some("nl_nl"),
        "pl" => Some("pl_pl"),
        "tr" => Some("tr_tr"),
        "uk" => Some("uk_ua"),
        "th" => Some("th_th"),
        "id" => Some("id_id"),
        "ar" => Some("ar_sa"),
        "sv" => Some("sv_se"),
        "cs" => Some("cs_cz"),
        "hu" => Some("hu_hu"),
        "ro" => Some("ro_ro"),
        "fi" => Some("fi_fi"),
        "da" => Some("da_dk"),
        "no" | "nb" => Some("no_no"),
        _ => None,
    }
}

/// 将任意 BCP-47 / POSIX 语言标签转换为适配指定 Minecraft 版本的 `lang:` 代码。
pub fn mc_lang_code_for_version(tag: &str, mc_version: &str) -> String {
    // 去掉 POSIX 编码后缀（如 zh_CN.UTF-8、en_US@euro）
    let cleaned = tag
        .trim()
        .split(['.', '@'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
        .replace('-', "_");
    if cleaned.is_empty() {
        return String::new();
    }

    let parts: Vec<&str> = cleaned.split('_').filter(|s| !s.is_empty()).collect();
    if parts.is_empty() {
        return String::new();
    }

    let mut code = if parts[0] == "zh" {
        // 脚本优先：含 hans 一律简体（覆盖 zh-Hans-HK / zh-Hans-MO / zh-Hans-SG）
        let has_hans = parts.iter().any(|p| *p == "hans");
        let has_hant = parts.iter().any(|p| *p == "hant");
        let has_hk_mo = parts.iter().any(|p| *p == "hk" || *p == "mo");
        let has_tw = parts.iter().any(|p| *p == "tw");
        if has_hans {
            "zh_cn".to_string()
        } else if has_hk_mo {
            "zh_hk".to_string()
        } else if has_hant || has_tw {
            "zh_tw".to_string()
        } else {
            "zh_cn".to_string()
        }
    } else {
        match parts.as_slice() {
            [lang] => default_region_for_lang(lang)
                .map(str::to_string)
                .unwrap_or_else(|| "en_us".to_string()),
            // 跳过 BCP-47 四字母文字子标签（如 sr_Latn_RS -> sr_rs）
            [lang, second, third, ..] if second.len() == 4 => format!("{lang}_{third}"),
            [lang, region, ..] => format!("{lang}_{region}"),
            _ => "en_us".to_string(),
        }
    };

    if let Some((major, minor, patch)) = parse_mc_version(mc_version) {
        // L4：MC 1.13 才新增 zh_hk，1.12.2 及以下自动降级为 zh_tw
        if code == "zh_hk" && major == 1 && minor < 13 {
            code = "zh_tw".to_string();
        }
        // L3：MC 1.10.2 及以下资源文件要求地区码大写（zh_CN / zh_TW / en_US）
        if major == 1 && (minor < 10 || (minor == 10 && patch <= 2)) {
            if let Some((l, r)) = code.split_once('_') {
                code = format!("{l}_{}", r.to_ascii_uppercase());
            }
        }
    }

    code
}

/// 现代 MC 版本（>= 1.13）的便捷语言码映射。
pub fn mc_lang_code(tag: &str) -> String {
    mc_lang_code_for_version(tag, "1.21.4")
}

/// options.txt 缺 lang 行时按目标语言补一行（「默认跟随、用户选择优先」：
/// 用户在游戏内改过语言后 options.txt 含 lang 行，此处不覆盖；
/// 文件缺失/写失败静默 —— 语言跟随是体验增强，不得阻塞启动链）。
pub fn ensure_options_lang(game_dir: &str, code: &str) {
    if code.is_empty() {
        return;
    }
    let path = std::path::Path::new(game_dir).join("options.txt");
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    if text.lines().any(|l| l.trim_start().starts_with("lang:")) {
        return;
    }
    let mut out = text;
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(&format!("lang:{code}\n"));
    let _ = std::fs::write(&path, out);
}

/// 根据设置模式（`"launcher"` / `"system"` / `"off"`）与 MC 版本号同步 `options.txt`。
/// 返回实际写入/解析出的 MC 语言码（关闭或空标签返回 `None`）。
pub fn ensure_options_lang_for_version(
    game_dir: &str,
    tag: &str,
    mc_version: &str,
    mode: &str,
) -> Option<String> {
    if mode.eq_ignore_ascii_case("off") || tag.trim().is_empty() {
        return None;
    }
    let code = mc_lang_code_for_version(tag, mc_version);
    if code.is_empty() {
        return None;
    }
    ensure_options_lang(game_dir, &code);
    Some(code)
}

#[cfg(test)]
mod tests {
    use super::{
        ensure_options_lang, ensure_options_lang_for_version, mc_lang_code,
        mc_lang_code_for_version, parse_mc_version,
    };

    #[test]
    fn mc_lang_code_maps_all_zh_variants_including_zh_hans_hk() {
        for tag in [
            "zh",
            "zh-CN",
            "zh_CN",
            "zh_CN.UTF-8",
            "zh-SG",
            "zh-Hans",
            "zh-Hans-CN",
            "zh-Hans-SG",
            "zh-Hans-HK",
            "zh-Hans-MO",
        ] {
            assert_eq!(mc_lang_code(tag), "zh_cn", "tag={tag}");
        }
        for tag in ["zh-TW", "zh_TW", "zh-Hant-TW", "zh-Hant"] {
            assert_eq!(mc_lang_code(tag), "zh_tw", "tag={tag}");
        }
        for tag in ["zh-HK", "zh-MO", "zh-Hant-HK", "zh-Hant-MO"] {
            assert_eq!(mc_lang_code(tag), "zh_hk", "tag={tag}");
        }
    }

    #[test]
    fn mc_lang_code_handles_single_segment_tags() {
        assert_eq!(mc_lang_code("ja"), "ja_jp");
        assert_eq!(mc_lang_code("ko"), "ko_kr");
        assert_eq!(mc_lang_code("ru"), "ru_ru");
        assert_eq!(mc_lang_code("es"), "es_es");
        assert_eq!(mc_lang_code("vi"), "vi_vn");
        assert_eq!(mc_lang_code("fr"), "fr_fr");
        assert_eq!(mc_lang_code("de"), "de_de");
        assert_eq!(mc_lang_code("en"), "en_us");
        assert_eq!(mc_lang_code("en-US"), "en_us");
        assert_eq!(mc_lang_code("pt-BR"), "pt_br");
    }

    #[test]
    fn mc_lang_code_for_version_handles_legacy_case_and_zh_hk_downgrade() {
        // L4: MC < 1.13 无 zh_hk -> 降级 zh_tw
        assert_eq!(mc_lang_code_for_version("zh-HK", "1.12.2"), "zh_tw");
        assert_eq!(mc_lang_code_for_version("zh-Hant-HK", "1.12.2-forge-14.23.5.2859"), "zh_tw");
        assert_eq!(mc_lang_code_for_version("zh-HK", "1.13"), "zh_hk");
        assert_eq!(mc_lang_code_for_version("zh-HK", "1.21.4"), "zh_hk");
        assert_eq!(mc_lang_code_for_version("zh-HK", "26.1"), "zh_hk");

        // L3: MC <= 1.10.2 地区码大写（且 zh-HK 先降级 zh_tw 再大写为 zh_TW）
        assert_eq!(mc_lang_code_for_version("zh-CN", "1.10.2"), "zh_CN");
        assert_eq!(mc_lang_code_for_version("zh-Hans-HK", "1.8.9"), "zh_CN");
        assert_eq!(mc_lang_code_for_version("zh-HK", "1.7.10"), "zh_TW");
        assert_eq!(mc_lang_code_for_version("en", "1.8.9"), "en_US");
        assert_eq!(mc_lang_code_for_version("ja", "1.10.2"), "ja_JP");

        // MC >= 1.11 保持小写
        assert_eq!(mc_lang_code_for_version("zh-CN", "1.11"), "zh_cn");
        assert_eq!(mc_lang_code_for_version("en-US", "1.11.2"), "en_us");

        // 版本号解析
        assert_eq!(parse_mc_version("1.12.2-forge-14.23.5.2859"), Some((1, 12, 2)));
        assert_eq!(parse_mc_version("fabric-loader-0.16.5-1.20.4"), Some((1, 20, 4)));
        assert_eq!(parse_mc_version("26.1"), Some((26, 1, 0)));
    }

    #[test]
    fn ensure_options_lang_writes_once_and_respects_user_choice_and_off_mode() {
        let dir = std::env::temp_dir().join(format!(
            "quartz_lang_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("options.txt");
        std::fs::write(&path, "musicVolume:0.5\n").unwrap();

        // mode = off 不写入
        assert_eq!(
            ensure_options_lang_for_version(dir.to_str().unwrap(), "zh-CN", "1.21.4", "off"),
            None
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "musicVolume:0.5\n");

        // 首次写入
        ensure_options_lang(dir.to_str().unwrap(), "zh_cn");
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(
            text, "musicVolume:0.5\nlang:zh_cn\n",
            "缺 lang 行补写且原文保留"
        );
        // 已有 lang 行不覆盖
        ensure_options_lang(dir.to_str().unwrap(), "en_us");
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text, "musicVolume:0.5\nlang:zh_cn\n", "已有 lang 行不覆盖");

        // 新目录 + 1.8.9 大写地区码
        let dir2 = dir.join("fresh_189");
        std::fs::create_dir_all(&dir2).unwrap();
        assert_eq!(
            ensure_options_lang_for_version(dir2.to_str().unwrap(), "zh-HK", "1.8.9", "launcher"),
            Some("zh_TW".to_string())
        );
        let text = std::fs::read_to_string(dir2.join("options.txt")).unwrap();
        assert_eq!(text, "lang:zh_TW\n");
        std::fs::remove_dir_all(&dir).ok();
    }
}
