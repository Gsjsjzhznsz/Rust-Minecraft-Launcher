use crate::abi::HostError;
use std::path::{Path, PathBuf};

/// Prisma2/Amethyst launch inputs, reduced to a deterministic Rust value.
///
/// Ordering invariant: `jvm_args` are emitted in the given order, followed by
/// `-cp <classpath>`, `main_class`, then `game_args`.  The host must not add
/// another classpath flag.
#[derive(Debug, Clone)]
pub struct LaunchSpec {
    pub jre_root: PathBuf,
    pub jli_path: PathBuf,
    pub classpath: Vec<PathBuf>,
    pub main_class: String,
    pub game_args: Vec<String>,
    pub jvm_args: Vec<String>,
    pub working_dir: PathBuf,
    pub natives_dir: PathBuf,
    pub log_file: Option<PathBuf>,
    pub bundle_path: PathBuf,
    pub executable_name: String,
    pub screen_w: u32,
    pub screen_h: u32,
}

impl LaunchSpec {
    pub fn validate(&self) -> Result<(), HostError> {
        if self.jre_root.as_os_str().is_empty() {
            return Err(HostError::InvalidSpec("jre_root is empty".into()));
        }
        if !self.jli_path.is_file() {
            return Err(HostError::InvalidSpec(format!(
                "libjli missing: {}",
                self.jli_path.display()
            )));
        }
        if self.classpath.is_empty() {
            return Err(HostError::InvalidSpec("classpath is empty".into()));
        }
        if self.main_class.is_empty() {
            return Err(HostError::InvalidSpec("main_class is empty".into()));
        }
        Ok(())
    }

    /// The plan's JVM args already contain `-cp <classpath>` (jvmops owns that
    /// section); the host also owns the canonical classpath. Strip the copy
    /// instead of rejecting the launch or emitting `-cp` twice.
    fn normalized_jvm_args(&self) -> Vec<String> {
        let mut out = Vec::with_capacity(self.jvm_args.len());
        let mut i = 0;
        while i < self.jvm_args.len() {
            let a = &self.jvm_args[i];
            if a == "-cp" || a == "-classpath" {
                i += 2;
                continue;
            }
            if a.starts_with("-cp=") || a.starts_with("-classpath=") {
                i += 1;
                continue;
            }
            out.push(a.clone());
            i += 1;
        }
        out
    }

    /// Missing classpath entries are a JVM-visible launch problem, not a host
    /// validation failure: Prisma does not refuse to start for a missing jar,
    /// it lets the JVM report ClassNotFoundException in the launch log.
    pub fn missing_classpath(&self) -> Vec<&Path> {
        self.classpath
            .iter()
            .filter(|p| !p.is_file())
            .map(|p| p.as_path())
            .collect()
    }

    pub fn classpath_string(&self) -> String {
        std::env::join_paths(&self.classpath)
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default()
    }

    /// Prisma's argument order, but generated once and testable.
    pub fn argv(&self) -> Result<Vec<String>, HostError> {
        self.validate()?;
        // OpenJDK JLI expects argv[0] to be the launcher name (Prisma uses
        // "java"); without it the first -Xmx is consumed as the program name.
        let mut args = vec!["java".to_string()];
        args.extend(self.normalized_jvm_args());
        args.push("-cp".into());
        args.push(self.classpath_string());
        args.push(self.main_class.clone());
        args.extend(self.game_args.clone());
        Ok(args)
    }

    /// Environment ordering matters for dyld: JRE lib dirs first, then the
    /// managed native/renderer directory.
    pub fn environment(&self) -> Vec<(String, String)> {
        let ld = [
            self.natives_dir.to_string_lossy().into_owned(),
            self.jre_root.join("lib").to_string_lossy().into_owned(),
            self.jre_root.join("lib/jli").to_string_lossy().into_owned(),
            self.jre_root
                .join("lib/server")
                .to_string_lossy()
                .into_owned(),
            self.jre_root.join("bin").to_string_lossy().into_owned(),
        ];
        vec![
            ("LD_LIBRARY_PATH".into(), ld.join(":")),
            ("DYLD_LIBRARY_PATH".into(), ld.join(":")),
            (
                "BUNDLE_PATH".into(),
                self.bundle_path.to_string_lossy().into_owned(),
            ),
        ]
    }

    pub fn log_file(&self) -> Option<&Path> {
        self.log_file.as_deref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec() -> LaunchSpec {
        LaunchSpec {
            jre_root: "/jre".into(),
            jli_path: "/jre/lib/libjli.dylib".into(),
            classpath: vec!["/game/a.jar".into(), "/game/b.jar".into()],
            main_class: "net.minecraft.client.main.Main".into(),
            game_args: vec!["--version".into(), "26.2".into()],
            jvm_args: vec!["-Xmx2048M".into(), "-Djava.library.path=/native".into()],
            working_dir: "/game".into(),
            natives_dir: "/native".into(),
            log_file: Some("/game/log.txt".into()),
            bundle_path: "/app/Quartz.app".into(),
            executable_name: "AngelAuraAmethyst".into(),
            screen_w: 2360,
            screen_h: 1640,
        }
    }

    #[test]
    fn argv_order_is_cp_then_main() {
        // validate() needs real files, so test ordering via a temp fixture.
        let dir = std::env::temp_dir().join(format!("quartz-spec-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let jre = dir.join("jre/lib");
        std::fs::create_dir_all(&jre).unwrap();
        let jli = jre.join("libjli.dylib");
        std::fs::write(&jli, b"x").unwrap();
        let a = dir.join("a.jar");
        let b = dir.join("b.jar");
        std::fs::write(&a, b"x").unwrap();
        std::fs::write(&b, b"x").unwrap();
        let natives = dir.join("natives");
        std::fs::create_dir_all(&natives).unwrap();
        let mut s = spec();
        s.jre_root = dir.join("jre");
        s.jli_path = jli;
        s.classpath = vec![a, b];
        s.working_dir = dir.clone();
        s.natives_dir = natives;
        let args = s.argv().unwrap();
        let cp = args.iter().position(|a| a == "-cp").unwrap();
        assert_eq!(args[cp + 1].split(':').count(), 2);
        assert_eq!(args[cp + 2], "net.minecraft.client.main.Main");
        assert_eq!(args[0], "java");
        assert!(args[1].starts_with("-Xmx"));
        let env = s.environment();
        assert!(env.iter().any(|(k, _)| k == "BUNDLE_PATH"));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn strips_duplicate_cp_from_plan_jvm_args() {
        let mut s = spec();
        s.jvm_args.push("-cp".into());
        s.jvm_args.push("/from/plan.jar".into());
        let args = s.normalized_jvm_args();
        assert!(!args.iter().any(|a| a == "-cp"));
        assert!(!args.iter().any(|a| a == "/from/plan.jar"));
    }
}
