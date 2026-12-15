use crate::abi::HostError;
use std::path::{Path, PathBuf};

pub fn egl_lib_for_pack(pack_id: &str) -> Option<&'static str> {
    match pack_id {
        "ios-moltenvk" => Some("libMoltenVK.dylib"),
        "ios-mobilegl-moltenvk" => Some("libMobileGL.dylib"),
        "ios-mobileglues" => Some("libmobileglues.dylib"),
        "ios-zink26" => Some("libOSMesa26.dylib"),
        "ios-zink" => Some("libOSMesa.8.dylib"),
        "ios-mobilegl2611" => Some("libMobileGL.dylib"),
        "ios-metallum" => Some("libmetallum.dylib"),
        "ios-mithril" => Some("libmithril.dylib"),
        "ios-angle" => Some("libEGL.dylib"),
        "ios-nggl4es" => Some("libEGL.dylib"),
        "ios-gl4es" => Some("libgl4es.dylib"),
        _ => None,
    }
}

/// Prisma uses a single `Frameworks/` directory; Quartz stages every iOS
/// native in one managed directory and exposes it as
/// `<game_root>/renderers/<pack>/` via a relative symlink.
pub fn candidates(base_dir: &Path, pack_id: &str, egl_lib: &str) -> Vec<PathBuf> {
    let dir = base_dir.join("renderers").join(pack_id);
    let mut out = vec![dir.join(egl_lib)];
    let full = format!(
        "lib{}.dylib",
        egl_lib.trim_start_matches("lib").trim_end_matches(".dylib")
    );
    if full != egl_lib {
        out.push(dir.join(&full));
    }
    out.push(PathBuf::from(full));
    out
}

pub fn resolve_existing(base_dir: &Path, pack_id: &str) -> Result<PathBuf, HostError> {
    let lib = egl_lib_for_pack(pack_id)
        .ok_or_else(|| HostError::Renderer(format!("unknown renderer pack: {pack_id}")))?;
    candidates(base_dir, pack_id, lib)
        .into_iter()
        .find(|p| p.exists())
        .ok_or_else(|| {
            HostError::Renderer(format!(
                "renderer dylib missing for {pack_id} under {}",
                base_dir.display()
            ))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mobilegl_candidate() {
        let c = candidates(
            Path::new("/game"),
            "ios-mobilegl-moltenvk",
            "libMobileGL.dylib",
        );
        assert_eq!(
            c[0],
            PathBuf::from("/game/renderers/ios-mobilegl-moltenvk/libMobileGL.dylib")
        );
        assert_eq!(c.last().unwrap(), &PathBuf::from("libMobileGL.dylib"));
    }

    #[test]
    fn unknown_pack_fails() {
        assert!(resolve_existing(Path::new("/game"), "nope").is_err());
    }
}
