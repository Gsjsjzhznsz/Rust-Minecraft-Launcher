//! MC 语言跟随系统：Android locale 标签 → MC 语言代码 + options.txt 落盘。
//!
//! v0.2.83 自 apps/shell-tauri/src-tauri/src/sunrise_native_bridge.rs 下沉：
//! 纯函数零平台依赖（a74cac2 的单测留在 src-tauri，而它是独立 workspace、
//! 根 `cargo test --workspace` 不覆盖 —— run 49090155518 实锤单测未执行）。
//! src-tauri 已 path 依赖 quartz-core，调用点全限定路径直调；单测随迁进
//! 根 workspace，CI Linux 腿实跑为准。

/// Android Locale 语言标签 → MC 语言代码（v0.2.81 引入，用户报障「为什么
/// mc 不是默认跟随系统语言」）。引擎语义实锤：
/// third_party/sunrise sunrise-client-render/src/settings.rs parse →
/// `language: f.string("lang")`（options.txt 的 lang 键），缺省回退
/// sunrise-game-data/src/lang.rs `pub const DEFAULT: &str = "en_us"`；
/// 加载点 resource_load_client.rs `Language::load(&[...], &settings.language)`。
/// 引擎不带系统 locale 探测 —— 跟随系统必须由启动器落 options.txt。
/// 中文三码特判：MC 语言文件只有 zh_cn/zh_tw/zh_hk（zh_sg 简体归 zh_cn、
/// zh_mo 粤语归 zh_hk）；其余语言 toLanguageTag 小写 + 首两段
/// （zh-CN→zh_cn，en-US→en_us），引擎缺语言文件时自动回退英文，无害。
/// BCP-47 文字子标签（v0.2.83）：Android 7+ 部分机型 Locale.toLanguageTag()
/// 对「中文(简体)」输出三段形式 zh-Hans-CN / zh-Hans —— 旧表产出 zh_hans
/// 等无效 MC 语言码（语言表只有 zh_cn/zh_tw/zh_hk），引擎回退 en_us。
/// 沙盒转录实跑发现（2026-12-13）：简体标志优先于地区、繁体按地区分流。
pub fn mc_lang_code(tag: &str) -> String {
    let t = tag.trim().to_ascii_lowercase().replace('-', "_");
    match t.as_str() {
        "zh" | "zh_cn" | "zh_sg" | "zh_hans" | "zh_hans_cn" | "zh_hans_sg" | "zh_hans_mo" => {
            "zh_cn".into()
        }
        "zh_tw" | "zh_hant" | "zh_hant_tw" => "zh_tw".into(),
        "zh_hk" | "zh_mo" | "zh_hant_hk" | "zh_hant_mo" => "zh_hk".into(),
        _ => t.split('_').take(2).collect::<Vec<&str>>().join("_"),
    }
}

/// options.txt 缺 lang 行时按系统语言补一行（「默认跟随系统、用户选择
/// 优先」：用户在游戏内改过语言后 options.txt 含 lang 行，此处不覆盖；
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

#[cfg(test)]
mod tests {
    use super::{ensure_options_lang, mc_lang_code};

    /// mc_lang_code 全映射表：四类中文标签 + BCP-47 文字子标签（v0.2.83
    /// 补的漏网 case：Android 7+ 部分机型输出 zh-Hans-CN 三段形式）+ 非
    /// 中文小写化。根 workspace cargo test 实跑。
    #[test]
    fn mc_lang_code_maps_all_zh_variants() {
        for tag in [
            "zh",
            "zh-CN",
            "zh_CN",
            "zh-SG",
            "zh-Hans-CN",
            "zh-Hans",
            "zh-Hans-SG",
        ] {
            assert_eq!(mc_lang_code(tag), "zh_cn", "tag={tag}");
        }
        for tag in ["zh-TW", "zh_TW", "zh-Hant-TW", "zh-Hant"] {
            assert_eq!(mc_lang_code(tag), "zh_tw", "tag={tag}");
        }
        for tag in ["zh-HK", "zh_MO", "zh-Hant-HK", "zh-Hant-MO"] {
            assert_eq!(mc_lang_code(tag), "zh_hk", "tag={tag}");
        }
        for tag in ["en-US", "pt-BR", "ja-JP"] {
            let want = tag.trim().to_ascii_lowercase().replace('-', "_");
            assert_eq!(mc_lang_code(tag), want, "tag={tag}");
        }
    }

    /// ensure_options_lang 三场景（真机 filesDir 的 options.txt 同款行为）：
    /// ① 缺 lang 行 → 补写且原文保留；② 已有 lang 行（用户选择优先）→
    /// 不覆盖；③ options.txt 不存在 → 新建。写失败静默由 std::fs 语义保证。
    #[test]
    fn ensure_options_lang_writes_once_and_respects_user_choice() {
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
        ensure_options_lang(dir.to_str().unwrap(), "zh_cn");
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(
            text, "musicVolume:0.5\nlang:zh_cn\n",
            "缺 lang 行补写且原文保留"
        );
        ensure_options_lang(dir.to_str().unwrap(), "en_us");
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text, "musicVolume:0.5\nlang:zh_cn\n", "已有 lang 行不覆盖");
        let dir2 = dir.join("fresh");
        std::fs::create_dir_all(&dir2).unwrap();
        ensure_options_lang(dir2.to_str().unwrap(), "zh_cn");
        let text = std::fs::read_to_string(dir2.join("options.txt")).unwrap();
        assert_eq!(text, "lang:zh_cn\n", "文件不存在时新建");
        std::fs::remove_dir_all(&dir).ok();
    }
}
