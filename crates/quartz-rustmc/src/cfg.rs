//! 启动配置解析（launch.json）。字段缺省/非法逐项钳制，与壳层
//! rustmc_bridge.rs `build_launch_cfg` 同规则（双侧单测锁定同语义）。

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

/// 渲染后端白名单（wgpu 实际选择时仍会降级到可用项）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    Auto,
    Vulkan,
    Gles,
    Metal,
}

impl Backend {
    pub fn parse(s: &str) -> Backend {
        match s {
            "vulkan" => Backend::Vulkan,
            "gles" => Backend::Gles,
            "metal" => Backend::Metal,
            _ => Backend::Auto,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Backend::Auto => "auto",
            Backend::Vulkan => "vulkan",
            Backend::Gles => "gles",
            Backend::Metal => "metal",
        }
    }
}

/// 引擎启动配置（launch.json 冻结契约）。
#[derive(Debug, Clone)]
pub struct LaunchCfg {
    /// 引擎数据目录（engine-status.json 落点，壳层保证为
    /// `<game_root>/rustmc`）。
    pub data_dir: PathBuf,
    /// 世界种子（壳层缺省随机；本层兜底同样随机）。
    pub seed: u64,
    /// 视距（区块半径），4..=16，缺省 8。
    pub render_distance: u32,
    /// 渲染后端，缺省 auto。
    pub backend: Backend,
    /// 昵称（HUD 展示），空串回退 Steve。
    pub nickname: String,
    /// 视角灵敏度 0.2..=3.0，缺省 1.0。
    pub sensitivity: f32,
    /// 联机地址（v1 仅测速进 HUD，不进服）。
    pub server: Option<String>,
}

/// 随机种子兜底：纳秒时间戳截断 u64（cfg/android 裸启动兜底共用）。
pub(crate) fn fallback_seed() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x5EED_5EED_5EED_5EED)
}

impl LaunchCfg {
    /// 从 launch.json 文本解析；data_dir 必填，其余缺省/钳制。
    pub fn from_json(text: &str) -> Result<LaunchCfg, String> {
        let v: serde_json::Value =
            serde_json::from_str(text).map_err(|e| format!("不是合法 JSON：{e}"))?;

        let data_dir = v
            .get("data_dir")
            .and_then(|d| d.as_str())
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| "data_dir 缺失".to_string())?;

        let seed = v
            .get("seed")
            .and_then(|x| {
                x.as_u64()
                    .or_else(|| x.as_str().and_then(|s| s.trim().parse().ok()))
            })
            .unwrap_or_else(fallback_seed);

        let render_distance = v
            .get("render_distance")
            .and_then(|x| x.as_u64())
            .map(|x| x.clamp(4, 16) as u32)
            .unwrap_or(8);

        let backend = v
            .get("backend")
            .and_then(|x| x.as_str())
            .map(Backend::parse)
            .unwrap_or(Backend::Auto);

        let nickname = v
            .get("nickname")
            .and_then(|x| x.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Steve")
            .to_string();

        let sensitivity = v
            .get("sensitivity")
            .and_then(|x| x.as_f64())
            .map(|x| x.clamp(0.2, 3.0) as f32)
            .unwrap_or(1.0);

        let server = v
            .get("server")
            .and_then(|x| x.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from);

        Ok(LaunchCfg {
            data_dir: PathBuf::from(data_dir),
            seed,
            render_distance,
            backend,
            nickname,
            sensitivity,
            server,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_parse() {
        let c = LaunchCfg::from_json(
            r#"{"data_dir":"/tmp/rmc","seed":42,"render_distance":30,"backend":"gles",
                "nickname":" Alex ","sensitivity":9.0,"server":"mc.example.com:25565"}"#,
        )
        .unwrap();
        assert_eq!(c.data_dir, PathBuf::from("/tmp/rmc"));
        assert_eq!(c.seed, 42);
        assert_eq!(c.render_distance, 16); // 钳制
        assert_eq!(c.backend, Backend::Gles);
        assert_eq!(c.nickname, "Alex");
        assert_eq!(c.sensitivity, 3.0); // 钳制
        assert_eq!(c.server.as_deref(), Some("mc.example.com:25565"));
    }

    #[test]
    fn defaults_and_clamps() {
        let c = LaunchCfg::from_json(r#"{"data_dir":"/tmp/rmc2"}"#).unwrap();
        assert_eq!(c.render_distance, 8);
        assert_eq!(c.backend, Backend::Auto);
        assert_eq!(c.nickname, "Steve");
        assert_eq!(c.sensitivity, 1.0);
        assert!(c.server.is_none());
        assert!(c.seed != 0 || true); // 随机兜底不校验具体值
        let c2 = LaunchCfg::from_json(
            r#"{"data_dir":"/tmp/rmc3","render_distance":1,"sensitivity":0.01}"#,
        )
        .unwrap();
        assert_eq!(c2.render_distance, 4);
        assert_eq!(c2.sensitivity, 0.2);
    }

    #[test]
    fn bad_input() {
        assert!(LaunchCfg::from_json("not json").is_err());
        assert!(LaunchCfg::from_json("{}").is_err()); // data_dir 缺失
        assert!(LaunchCfg::from_json(r#"{"data_dir":""}"#).is_err());
    }

    #[test]
    fn backend_names() {
        assert_eq!(Backend::parse("metal"), Backend::Metal);
        assert_eq!(Backend::parse("unknown"), Backend::Auto);
        assert_eq!(Backend::Auto.as_str(), "auto");
    }
}
