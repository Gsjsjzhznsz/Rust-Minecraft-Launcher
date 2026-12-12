//! Quartz iOS Rust-first host.
//!
//! This crate is the replacement direction for the old incremental
//! `quartz-bridge::ios_bridge` + `QuartzIosBridge.m` game path.  It owns the
//! Prisma2-derived *contracts* that can live in Rust:
//!
//! * `spec`: one source of truth for JRE/classpath/native args/env ordering.
//! * `jli`: libjli loading + JLI_Launch invocation (C ABI).
//! * `renderer`: Prisma Frameworks/renderer candidate resolution.
//! * `abi`: the required pojav/JNI symbol manifest — fail before JVM launch.
//! * `appkit`: iOS ObjC-runtime AppKit stubs (later milestone).
//!
//! UIKit/CAMetalLayer/JIT remain in a deliberately thin ObjC layer.

pub mod abi;
pub mod host;

#[cfg(any(target_os = "ios", test))]
pub mod pojav {
    include!("pojav.inc");
}

pub mod renderer;
pub mod spec;
pub mod surface;

#[cfg(unix)]
pub mod egl;

#[cfg(unix)]
pub mod jli;

#[cfg(target_os = "ios")]
pub mod appkit {
    include!("appkit.inc");
}

pub use abi::HostError;
pub use spec::LaunchSpec;
