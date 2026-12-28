//! Shows a file in the system's Quick Look panel.
#![cfg(target_os = "macos")]

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject};
use objc2::{class, define_class, msg_send, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_foundation::{NSString, NSURL};
use std::cell::RefCell;
use std::path::Path;

#[link(name = "QuickLookUI", kind = "framework")]
extern "C" {}

define_class!(
    // SAFETY: NSObject has no rules for subclasses, and this has no `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "KitePreviewSource"]
    #[ivars = RefCell<Option<Retained<NSURL>>>]
    struct Source;

    impl Source {
        #[unsafe(method(numberOfPreviewItemsInPreviewPanel:))]
        fn count(&self, _panel: *mut AnyObject) -> isize {
            self.ivars().borrow().is_some() as isize
        }

        #[unsafe(method_id(previewPanel:previewItemAtIndex:))]
        fn item(&self, _panel: *mut AnyObject, _index: isize) -> Option<Retained<NSURL>> {
            self.ivars().borrow().clone()
        }
    }
);

thread_local! {
    // The panel doesn't keep its source alive, so this does.
    static SOURCE: RefCell<Option<Retained<Source>>> = const { RefCell::new(None) };
}

pub fn show(main: MainThreadMarker, path: &Path) {
    let source = SOURCE.with_borrow_mut(|source| {
        source.get_or_insert_with(|| {
            let new = Source::alloc(main).set_ivars(RefCell::new(None));
            // SAFETY: `init` is NSObject's and always works.
            unsafe { msg_send![super(new), init] }
        }).clone()
    });
    *source.ivars().borrow_mut() = Some(NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy())));
    // SAFETY: documented methods of QLPreviewPanel, on the main thread.
    unsafe {
        let panel: *mut AnyObject = msg_send![class!(QLPreviewPanel), sharedPreviewPanel];
        if panel.is_null() {
            return;
        }
        let _: () = msg_send![panel, setDataSource: &*source];
        let _: () = msg_send![panel, reloadData];
        let _: () = msg_send![panel, makeKeyAndOrderFront: std::ptr::null::<AnyObject>()];
    }
}

/// Whether the panel is open.
#[cfg(debug_assertions)]
pub fn is_open(_main: MainThreadMarker) -> bool {
    // SAFETY: as above.
    unsafe {
        let exists: bool = msg_send![class!(QLPreviewPanel), sharedPreviewPanelExists];
        exists && {
            let panel: *mut AnyObject = msg_send![class!(QLPreviewPanel), sharedPreviewPanel];
            msg_send![panel, isVisible]
        }
    }
}

#[cfg(debug_assertions)]
pub fn close(_main: MainThreadMarker) {
    // SAFETY: as above.
    unsafe {
        let panel: *mut AnyObject = msg_send![class!(QLPreviewPanel), sharedPreviewPanel];
        let _: () = msg_send![panel, orderOut: std::ptr::null::<AnyObject>()];
    }
}
