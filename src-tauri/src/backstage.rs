//! Debug builds only: runs the window test unseen, so you can keep using the Mac.
//!
//! macOS gives the keyboard to one window of one app. Here Kite never asks for it: its windows are invisible and
//! behind everything, and AppKit's answers to "who has the focus?" are replaced, so that Kite and WebKit
//! believe one of them does. The test sends its keys straight to that window.

use block2::{Block, RcBlock};
use objc2::ffi::NSInteger;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool, Imp, Sel};
use objc2::{class, msg_send, sel, MainThreadMarker};
use objc2_app_kit::{NSApplication, NSBitmapImageFileType, NSBitmapImageRep, NSEvent, NSEventType, NSImage, NSWindow};
use objc2_foundation::NSDictionary;
use std::ffi::CStr;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};
use std::sync::OnceLock;

/// The window that believes it has the keyboard.
static FRONT: AtomicPtr<AnyObject> = AtomicPtr::new(null_mut());
static ORDER_OUT: OnceLock<Imp> = OnceLock::new();
static CLOSE: OnceLock<Imp> = OnceLock::new();
static MENU: OnceLock<Imp> = OnceLock::new();
static TO_WINDOW: OnceLock<Imp> = OnceLock::new();
static TO_APP: OnceLock<Imp> = OnceLock::new();
/// How far the current key press got: the menus come before the window.
static OFFERED: AtomicBool = AtomicBool::new(false);
static ARRIVED: AtomicBool = AtomicBool::new(false);

pub fn enabled() -> bool {
    crate::selftest::enabled() && std::env::var_os("KITE_IN_FRONT").is_none()
}

/// Call once, before the first window.
pub fn hide() {
    // SAFETY: each function has the signature of the method it replaces, and all of them run on the main thread.
    unsafe {
        let (window, app) = (c"NSWindow", c"NSApplication");
        type Get<T> = extern "C-unwind" fn(&AnyObject, Sel) -> T;
        type Take = extern "C-unwind" fn(&AnyObject, Sel, *mut AnyObject);
        let truth = |f: Get<Bool>| std::mem::transmute::<Get<Bool>, Imp>(f);
        let action = |f: Get<()>| std::mem::transmute::<Get<()>, Imp>(f);
        let object = |f: Get<*mut AnyObject>| std::mem::transmute::<Get<*mut AnyObject>, Imp>(f);
        let take = |f: Take| std::mem::transmute::<Take, Imp>(f);

        replace(window, sel!(isKeyWindow), truth(is_front));
        replace(window, sel!(isMainWindow), truth(is_front));
        replace(window, sel!(makeKeyWindow), action(focus));
        replace(window, sel!(makeKeyAndOrderFront:), take(show_and_focus));
        replace(window, sel!(orderFront:), take(show));
        replace(window, sel!(orderFrontRegardless), action(show_regardless));
        replace(window, sel!(setLevel:), std::mem::transmute::<extern "C-unwind" fn(&AnyObject, Sel, NSInteger), Imp>(ignore_level));
        // WebKit stops drawing windows that can't be seen.
        replace(window, sel!(occlusionState), std::mem::transmute::<Get<usize>, Imp>(in_sight));
        let _ = ORDER_OUT.set(replace(window, sel!(orderOut:), take(order_out)));
        let _ = CLOSE.set(replace(window, sel!(close), action(close)));

        // The input method service only serves the app in front. Without it, WebKit reads the keyboard layout.
        type Input = extern "C-unwind" fn(&AnyObject, Sel, *mut AnyObject, &Block<dyn Fn(Bool)>);
        replace(c"NSTextInputContext", sel!(handleEventByInputMethod:completionHandler:), std::mem::transmute::<Input, Imp>(no_input_method));

        let _ = MENU.set(replace(c"NSMenu", sel!(performKeyEquivalent:), std::mem::transmute::<extern "C-unwind" fn(&AnyObject, Sel, *mut AnyObject) -> Bool, Imp>(offer)));
        let _ = TO_WINDOW.set(replace(window, sel!(sendEvent:), take(to_window)));
        let _ = TO_APP.set(replace(app, sel!(sendEvent:), take(to_app)));

        // What you do with the real mouse and keyboard meanwhile is none of the test's business.
        let event = AnyClass::get(c"NSEvent").expect("AppKit is loaded").metaclass();
        for method in [sel!(pressedMouseButtons), sel!(modifierFlags)] {
            event.instance_method(method).expect("AppKit has this method").set_implementation(std::mem::transmute::<Get<usize>, Imp>(none));
        }

        replace(app, sel!(isActive), truth(yes));
        replace(app, sel!(keyWindow), object(front));
        replace(app, sel!(mainWindow), object(front));
        replace(app, sel!(activateIgnoringOtherApps:), std::mem::transmute::<extern "C-unwind" fn(&AnyObject, Sel, Bool), Imp>(ignore));
        replace(app, sel!(activate), action(nothing));
    }
}

unsafe fn replace(class: &CStr, method: Sel, with: Imp) -> Imp {
    let class = AnyClass::get(class).expect("AppKit is loaded");
    class.instance_method(method).expect("AppKit has this method").set_implementation(with)
}

fn vanish(window: &AnyObject) {
    unsafe {
        let _: () = msg_send![window, setAlphaValue: 0.0f64];
        let _: () = msg_send![window, setIgnoresMouseEvents: true];
        let _: () = msg_send![window, orderBack: null_mut::<AnyObject>()];
    }
}

/// Tells the old and the new window, as AppKit would.
fn give(window: *mut AnyObject) {
    // Such as the little windows macOS puts beside a text cursor.
    if unsafe { window.as_ref().is_some_and(|w| !msg_send![w, canBecomeKeyWindow]) } {
        return;
    }
    let old = FRONT.swap(window, Ordering::SeqCst);
    if old == window {
        return;
    }
    if std::env::var_os("KITE_TRACE").is_some() {
        eprintln!("focus: {:?} -> {:?}", unsafe { old.as_ref() }.map(|w| w.class()), unsafe { window.as_ref() }.map(|w| w.class()));
    }
    unsafe {
        if let Some(old) = old.as_ref() {
            let _: () = msg_send![old, resignKeyWindow];
            let _: () = msg_send![old, resignMainWindow];
        }
        if let Some(new) = window.as_ref() {
            let _: () = msg_send![new, becomeKeyWindow];
            let _: () = msg_send![new, becomeMainWindow];
        }
    }
}

/// The next window gets the focus when the one that has it goes.
fn pass_on(from: &AnyObject) {
    if !std::ptr::eq(from, FRONT.load(Ordering::SeqCst)) {
        return;
    }
    let app = NSApplication::sharedApplication(MainThreadMarker::new().expect("windows live on the main thread"));
    let windows = app.windows();
    let next: Option<Retained<NSWindow>> = windows.iter().find(|w| !std::ptr::eq(Retained::as_ptr(w) as *const AnyObject, from) && w.isVisible() && w.canBecomeKeyWindow());
    give(next.map_or(null_mut(), |w| Retained::as_ptr(&w) as *mut AnyObject));
}

extern "C-unwind" fn is_front(this: &AnyObject, _: Sel) -> Bool {
    Bool::new(std::ptr::eq(this, FRONT.load(Ordering::SeqCst)))
}
extern "C-unwind" fn front(_: &AnyObject, _: Sel) -> *mut AnyObject {
    FRONT.load(Ordering::SeqCst)
}
extern "C-unwind" fn focus(this: &AnyObject, _: Sel) {
    give(this as *const _ as *mut _);
}
extern "C-unwind" fn show_and_focus(this: &AnyObject, _: Sel, _: *mut AnyObject) {
    vanish(this);
    give(this as *const _ as *mut _);
}
extern "C-unwind" fn show(this: &AnyObject, _: Sel, _: *mut AnyObject) {
    vanish(this);
}
extern "C-unwind" fn show_regardless(this: &AnyObject, _: Sel) {
    vanish(this);
}
extern "C-unwind" fn order_out(this: &AnyObject, method: Sel, sender: *mut AnyObject) {
    let original: extern "C-unwind" fn(&AnyObject, Sel, *mut AnyObject) = unsafe { std::mem::transmute(*ORDER_OUT.get().unwrap()) };
    original(this, method, sender);
    pass_on(this);
}
extern "C-unwind" fn close(this: &AnyObject, method: Sel) {
    pass_on(this);
    let original: extern "C-unwind" fn(&AnyObject, Sel) = unsafe { std::mem::transmute(*CLOSE.get().unwrap()) };
    original(this, method);
}
extern "C-unwind" fn in_sight(_: &AnyObject, _: Sel) -> usize {
    1 << 1
}
extern "C-unwind" fn none(_: &AnyObject, _: Sel) -> usize {
    0
}
extern "C-unwind" fn yes(_: &AnyObject, _: Sel) -> Bool {
    Bool::YES
}
extern "C-unwind" fn ignore(_: &AnyObject, _: Sel, _: Bool) {}
extern "C-unwind" fn ignore_level(_: &AnyObject, _: Sel, _: NSInteger) {}
extern "C-unwind" fn nothing(_: &AnyObject, _: Sel) {}
extern "C-unwind" fn no_input_method(_: &AnyObject, _: Sel, _: *mut AnyObject, handled: &Block<dyn Fn(Bool)>) {
    handled.call((Bool::NO,));
}

// AppKit offers Escape to the menus and then drops it if the app isn't really in front, so this passes it on.

extern "C-unwind" fn offer(this: &AnyObject, method: Sel, event: *mut AnyObject) -> Bool {
    OFFERED.store(true, Ordering::SeqCst);
    let original: extern "C-unwind" fn(&AnyObject, Sel, *mut AnyObject) -> Bool = unsafe { std::mem::transmute(*MENU.get().unwrap()) };
    original(this, method, event)
}
extern "C-unwind" fn to_window(this: &AnyObject, method: Sel, event: *mut AnyObject) {
    ARRIVED.store(true, Ordering::SeqCst);
    let original: extern "C-unwind" fn(&AnyObject, Sel, *mut AnyObject) = unsafe { std::mem::transmute(*TO_WINDOW.get().unwrap()) };
    original(this, method, event);
}
extern "C-unwind" fn to_app(this: &AnyObject, method: Sel, event: *mut AnyObject) {
    let original: extern "C-unwind" fn(&AnyObject, Sel, *mut AnyObject) = unsafe { std::mem::transmute(*TO_APP.get().unwrap()) };
    let escape = unsafe {
        let press = &*(event as *const NSEvent);
        press.r#type() == NSEventType::KeyDown && press.keyCode() == 53
    };
    OFFERED.store(false, Ordering::SeqCst);
    ARRIVED.store(false, Ordering::SeqCst);
    original(this, method, event);
    if escape && OFFERED.load(Ordering::SeqCst) && !ARRIVED.load(Ordering::SeqCst) {
        if let Some(front) = unsafe { FRONT.load(Ordering::SeqCst).as_ref() } {
            let _: () = unsafe { msg_send![front, sendEvent: event] };
        }
    }
}

/// Draws a window's page to a file. The screen has nothing to take a picture of.
pub fn picture(window: &tauri::WebviewWindow, path: std::path::PathBuf) {
    let (send, done) = std::sync::mpsc::channel();
    let asked = window.with_webview(move |view| {
        let save = RcBlock::new(move |image: *mut NSImage, _: *mut AnyObject| {
            let png = unsafe { image.as_ref() }.and_then(|image| image.TIFFRepresentation()).and_then(|tiff| NSBitmapImageRep::imageRepWithData(&tiff));
            let png = png.and_then(|bitmap| unsafe { bitmap.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new()) });
            let _ = send.send(png.is_some_and(|png| std::fs::write(&path, png.to_vec()).is_ok()));
        });
        // SAFETY: a documented method of WKWebView, called on the main thread.
        unsafe {
            let view = &*(view.inner() as *const AnyObject);
            let how = if crate::selftest::on_tour() {
                // Twice as sharp, for the website. Usually the size on screen.
                let how: *mut AnyObject = msg_send![class!(WKSnapshotConfiguration), new];
                let width: *mut AnyObject = msg_send![class!(NSNumber), numberWithDouble: 2880.0_f64];
                let _: () = msg_send![how, setSnapshotWidth: width];
                how
            } else {
                null_mut::<AnyObject>()
            };
            let _: () = msg_send![view, takeSnapshotWithConfiguration: how, completionHandler: &*save];
        }
    });
    if asked.is_err() || done.recv_timeout(std::time::Duration::from_secs(5)) != Ok(true) {
        eprintln!("could not take a picture");
    }
}
