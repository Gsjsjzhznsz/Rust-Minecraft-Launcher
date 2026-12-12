//! Surface handle passed from the thin ObjC layer into Rust.
//!
//! UIKit/CAMetalLayer creation remains ObjC; Rust owns the lifecycle state and
//! passes the opaque layer pointer to the EGL/renderer layer.
use std::os::raw::c_void;
use std::sync::atomic::{AtomicPtr, AtomicU32, Ordering};

pub struct SurfaceState {
    layer: AtomicPtr<c_void>,
    width: AtomicU32,
    height: AtomicU32,
}

impl SurfaceState {
    pub const fn new() -> Self {
        Self {
            layer: AtomicPtr::new(std::ptr::null_mut()),
            width: AtomicU32::new(0),
            height: AtomicU32::new(0),
        }
    }

    pub fn set(&self, layer: *mut c_void, w: u32, h: u32) {
        self.width.store(w, Ordering::Release);
        self.height.store(h, Ordering::Release);
        self.layer.store(layer, Ordering::Release);
    }

    pub fn clear(&self) {
        self.layer.store(std::ptr::null_mut(), Ordering::Release);
        self.width.store(0, Ordering::Release);
        self.height.store(0, Ordering::Release);
    }

    pub fn get(&self) -> Option<(*mut c_void, u32, u32)> {
        let layer = self.layer.load(Ordering::Acquire);
        let w = self.width.load(Ordering::Acquire);
        let h = self.height.load(Ordering::Acquire);
        (!layer.is_null() && w > 0 && h > 0).then_some((layer, w, h))
    }
}

impl Default for SurfaceState {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn surface_lifecycle() {
        let s = SurfaceState::new();
        assert!(s.get().is_none());
        s.set(std::ptr::dangling_mut::<c_void>(), 100, 200);
        assert_eq!(s.get().unwrap().1, 100);
        s.clear();
        assert!(s.get().is_none());
    }
}
