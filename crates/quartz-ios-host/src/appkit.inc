// AppKit compatibility stubs for iOS, ported from Prisma Task99/100/229.
//
// iPhone has UIKit, not AppKit.  Minecraft sees `os.name = Mac OS X`
// (the JRE is a macOS/iOS mobile build) and calls `MacosUtil` through
// `ca.weblite.objc`; a few AppKit classes/selectors must exist or the Java
// bridge throws NoSuchMethodException.  Prisma registers these classes via
// the ObjC runtime; this is the Rust equivalent.
use std::ffi::{c_char, c_void, CString};
use std::sync::Once;

type Id = *mut c_void;
type Sel = *mut c_void;
type Class = *mut c_void;

#[link(name = "objc")]
extern "C" {
    fn objc_getClass(name: *const c_char) -> Class;
    fn sel_registerName(name: *const c_char) -> Sel;
    fn objc_allocateClassPair(superclass: Class, name: *const c_char, extra: usize) -> Class;
    fn class_addMethod(cls: Class, sel: Sel, imp: *const c_void, types: *const c_char) -> bool;
    fn objc_registerClassPair(cls: Class);
    fn object_getClass(obj: Id) -> Class;
    fn class_createInstance(cls: Class, extra: usize) -> Id;
}

fn cstr(s: &str) -> CString {
    CString::new(s).expect("static selector contains no NUL")
}

fn sel(name: &str) -> Sel {
    let s = cstr(name);
    unsafe { sel_registerName(s.as_ptr()) }
}

fn cls(name: &str) -> Class {
    let s = cstr(name);
    unsafe { objc_getClass(s.as_ptr()) }
}

fn add_method(cls: Class, name: &str, imp: *const c_void, types: &str) {
    let types = cstr(types);
    unsafe {
        class_addMethod(cls, sel(name), imp, types.as_ptr());
    }
}

// Every IMP uses id/self/_cmd + up to eight id args; iOS arm64 ignores unused
// argument registers for selectors with fewer colons.  Type encodings are
// derived per selector by `generic_types`.
unsafe extern "C" fn generic_nil(
    _self: Id,
    _cmd: Sel,
    _a1: Id,
    _a2: Id,
    _a3: Id,
    _a4: Id,
    _a5: Id,
    _a6: Id,
    _a7: Id,
    _a8: Id,
) -> Id {
    std::ptr::null_mut()
}

fn generic_types(selector: &str) -> CString {
    let cols = selector.bytes().filter(|b| *b == b':').count().min(8);
    let mut t = String::from("@@:");
    t.push_str(&"@".repeat(cols));
    cstr(&t)
}

unsafe extern "C" fn resolve_instance_method(_self: Id, _cmd: Sel, name: Sel) -> bool {
    // `name` is a SEL; read its C string via sel_getName to derive arity.
    unsafe extern "C" {
        fn sel_getName(s: Sel) -> *const c_char;
    }
    let p = unsafe { sel_getName(name) };
    if p.is_null() {
        return false;
    }
    let selector = unsafe { std::ffi::CStr::from_ptr(p) }.to_string_lossy();
    let types = generic_types(&selector);
    let r = unsafe { class_addMethod(_self as Class, name, generic_nil as *const c_void, types.as_ptr()) };
    r
}

unsafe extern "C" fn shared_application(_self: Id, _cmd: Sel) -> Id {
    static ONCE: Once = Once::new();
    static mut APP: Id = std::ptr::null_mut();
    ONCE.call_once(|| {
        let c = cls("NSApplication");
        if !c.is_null() {
            APP = unsafe { class_createInstance(c, 0) };
        }
    });
    unsafe { APP }
}

unsafe extern "C" fn main_menu(_self: Id, _cmd: Sel) -> Id {
    menu_stub()
}

unsafe extern "C" fn menu_stub() -> Id {
    static ONCE: Once = Once::new();
    static mut MENU: Id = std::ptr::null_mut();
    ONCE.call_once(|| {
        let c = cls("NSMenu");
        if !c.is_null() {
            MENU = unsafe { class_createInstance(c, 0) };
        }
    });
    unsafe { MENU }
}

unsafe extern "C" fn menu_count(_self: Id, _cmd: Sel) -> i64 {
    0
}
unsafe extern "C" fn menu_item_at(_self: Id, _cmd: Sel, _index: i64) -> Id {
    std::ptr::null_mut()
}
unsafe extern "C" fn void_noop(_self: Id, _cmd: Sel) {}
unsafe extern "C" fn void_noop_id(_self: Id, _cmd: Sel, _arg: Id) {}
unsafe extern "C" fn void_noop_bool(_self: Id, _cmd: Sel, _arg: bool) {}
unsafe extern "C" fn void_noop_i64(_self: Id, _cmd: Sel, _arg: i64) {}
unsafe extern "C" fn bool_false(_self: Id, _cmd: Sel) -> bool {
    false
}
unsafe extern "C" fn nil_return(_self: Id, _cmd: Sel) -> Id {
    std::ptr::null_mut()
}
unsafe extern "C" fn windows_array(_self: Id, _cmd: Sel) -> Id {
    // Prisma returns an empty NSArray.  The menu walk only checks count==0.
    nil_return(_self, _cmd)
}
unsafe extern "C" fn image_init_with_data(self_: Id, _cmd: Sel, _data: Id) -> Id {
    self_
}
unsafe extern "C" fn data_init_legacy_b64(self_: Id, _cmd: Sel, _data: Id) -> Id {
    self_
}

fn install_menu() {
    let c = unsafe { objc_allocateClassPair(cls("NSObject"), cstr("NSMenu").as_ptr(), 0) };
    if c.is_null() {
        return;
    }
    add_method(c, "numberOfItems", menu_count as *const c_void, "q@:");
    add_method(c, "itemAtIndex:", menu_item_at as *const c_void, "@@:q");
    add_method(c, "title", nil_return as *const c_void, "@@:");
    add_method(c, "setTitle:", void_noop_id as *const c_void, "v@:@");
    add_method(c, "setAutoenablesItems:", void_noop_bool as *const c_void, "v@:B");
    add_method(c, "removeItemAtIndex:", void_noop_i64 as *const c_void, "v@:q");
    add_method(c, "addItem:", void_noop_id as *const c_void, "v@:@");
    add_method(
        unsafe { object_getClass(c) },
        "resolveInstanceMethod:",
        resolve_instance_method as *const c_void,
        "B@::",
    );
    unsafe { objc_registerClassPair(c) };
}

fn install_menu_item() {
    let c = unsafe { objc_allocateClassPair(cls("NSObject"), cstr("NSMenuItem").as_ptr(), 0) };
    if c.is_null() {
        return;
    }
    add_method(c, "title", nil_return as *const c_void, "@@:");
    add_method(c, "setTitle:", void_noop_id as *const c_void, "v@:@");
    add_method(c, "setEnabled:", void_noop_bool as *const c_void, "v@:B");
    add_method(c, "isEnabled", bool_false as *const c_void, "B@:");
    add_method(c, "submenu", nil_return as *const c_void, "@@:");
    add_method(c, "setSubmenu:", void_noop_id as *const c_void, "v@:@");
    add_method(
        unsafe { object_getClass(c) },
        "resolveInstanceMethod:",
        resolve_instance_method as *const c_void,
        "B@::",
    );
    unsafe { objc_registerClassPair(c) };
}

fn install_application() {
    let c = unsafe { objc_allocateClassPair(cls("NSObject"), cstr("NSApplication").as_ptr(), 0) };
    if c.is_null() {
        return;
    }
    let meta = unsafe { object_getClass(c) };
    add_method(meta, "sharedApplication", shared_application as *const c_void, "@@:");
    add_method(c, "mainMenu", main_menu as *const c_void, "@@:");
    add_method(c, "windowsMenu", main_menu as *const c_void, "@@:");
    add_method(c, "appleMenu", main_menu as *const c_void, "@@:");
    add_method(c, "helpMenu", main_menu as *const c_void, "@@:");
    add_method(c, "servicesMenu", main_menu as *const c_void, "@@:");
    add_method(c, "setMainMenu:", void_noop_id as *const c_void, "v@:@");
    add_method(c, "windows", windows_array as *const c_void, "@@:");
    add_method(c, "delegate", nil_return as *const c_void, "@@:");
    add_method(c, "setDelegate:", void_noop_id as *const c_void, "v@:@");
    add_method(
        meta,
        "resolveInstanceMethod:",
        resolve_instance_method as *const c_void,
        "B@::",
    );
    unsafe { objc_registerClassPair(c) };
}

fn install_image() {
    if !cls("NSImage").is_null() {
        return;
    }
    let c = unsafe { objc_allocateClassPair(cls("NSObject"), cstr("NSImage").as_ptr(), 0) };
    if c.is_null() {
        return;
    }
    add_method(c, "initWithData:", image_init_with_data as *const c_void, "@@:@");
    add_method(
        unsafe { object_getClass(c) },
        "resolveInstanceMethod:",
        resolve_instance_method as *const c_void,
        "B@::",
    );
    unsafe { objc_registerClassPair(c) };
}

fn install_nsdata_legacy_selector() {
    let c = cls("NSData");
    if c.is_null() {
        return;
    }
    add_method(
        c,
        "initWithBase64Encoding:",
        data_init_legacy_b64 as *const c_void,
        "@@:@",
    );
}

static INSTALL: Once = Once::new();

/// Install AppKit stubs before JLI_Launch.  Idempotent.
pub fn install() {
    INSTALL.call_once(|| {
        if cls("NSObject").is_null() {
            return;
        }
        // Real macOS has AppKit; iOS has NSObject but no NSApplication.
        if !cls("NSApplication").is_null() {
            return;
        }
        install_menu();
        install_menu_item();
        install_application();
        install_image();
        install_nsdata_legacy_selector();
    });
}

/// C ABI called by the thin ObjC launch shim before JLI_Launch.
#[no_mangle]
pub extern "C" fn quartz_ios_host_appkit_install() {
    install();
}
