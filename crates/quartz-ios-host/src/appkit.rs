//! AppKit compatibility stubs for iOS (Prisma Task99/100/229).
//!
//! Implementation milestone: raw ObjC runtime registration of
//! NSApplication/NSMenu/NSMenuItem/NSImage and the legacy NSData selector.
//! The module is intentionally isolated so the Rust host never links UIKit
//! into the core crate.
#![cfg(target_os = "ios")]

pub fn install() {
    // TODO(next milestone): objc_allocateClassPair/class_addMethod/register.
    // Kept as a typed seam so the old ObjC QuartzIosBridge is not the owner.
}
