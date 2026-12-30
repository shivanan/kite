//! A short message in the middle of the screen, over whatever app you are in. It never takes the keyboard.

use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::*;
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};
use std::cell::RefCell;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use tauri::AppHandle;

const WIDTH: f64 = 300.0;
const HEIGHT: f64 = 60.0;

thread_local!(static PANEL: RefCell<Option<Retained<NSPanel>>> = const { RefCell::new(None) });
/// Counts the messages, so that an old one's time being up doesn't take away a newer one.
static SHOWN: AtomicUsize = AtomicUsize::new(0);

pub fn show(handle: &AppHandle, title: &str, about: &str) {
    let mine = SHOWN.fetch_add(1, Ordering::SeqCst) + 1;
    let (title, about) = (title.to_string(), about.to_string());
    let _ = handle.run_on_main_thread(move || {
        let Some(main) = MainThreadMarker::new() else { return };
        let panel = panel(main, &title, &about);
        panel.orderFrontRegardless();
        PANEL.with(|p| if let Some(old) = p.replace(Some(panel)) { old.orderOut(None) });
    });
    let handle = handle.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(1800));
        let _ = handle.run_on_main_thread(move || {
            if SHOWN.load(Ordering::SeqCst) == mine {
                PANEL.with(|p| if let Some(panel) = p.take() { panel.orderOut(None) });
            }
        });
    });
}

fn panel(main: MainThreadMarker, title: &str, about: &str) -> Retained<NSPanel> {
    let screen = NSScreen::mainScreen(main).map(|s| s.visibleFrame()).unwrap_or_default();
    let place = NSRect::new(NSPoint::new(screen.origin.x + (screen.size.width - WIDTH) / 2.0, screen.origin.y + screen.size.height * 0.18), NSSize::new(WIDTH, HEIGHT));
    // With a title bar that doesn't show, macOS rounds the corners.
    let style = NSWindowStyleMask::Titled | NSWindowStyleMask::FullSizeContentView | NSWindowStyleMask::NonactivatingPanel;
    let panel = NSPanel::initWithContentRect_styleMask_backing_defer(NSPanel::alloc(main), place, style, NSBackingStoreType::Buffered, false);
    // SAFETY: Rust keeps it alive, so closing must not free it as well.
    unsafe { panel.setReleasedWhenClosed(false) };
    panel.setTitlebarAppearsTransparent(true);
    panel.setTitleVisibility(NSWindowTitleVisibility::Hidden);
    panel.setHidesOnDeactivate(false);
    panel.setIgnoresMouseEvents(true);
    panel.setLevel(NSStatusWindowLevel);
    panel.setCollectionBehavior(NSWindowCollectionBehavior::CanJoinAllSpaces | NSWindowCollectionBehavior::FullScreenAuxiliary | NSWindowCollectionBehavior::Transient);
    let back = NSVisualEffectView::initWithFrame(NSVisualEffectView::alloc(main), NSRect::new(NSPoint::new(0.0, 0.0), place.size));
    back.setMaterial(NSVisualEffectMaterial::HUDWindow);
    back.setState(NSVisualEffectState::Active);
    let line = |words: &str, y: f64, font: &NSFont, colour: &NSColor| {
        let label = NSTextField::labelWithString(&NSString::from_str(words), main);
        label.setFrame(NSRect::new(NSPoint::new(12.0, y), NSSize::new(WIDTH - 24.0, 18.0)));
        label.setAlignment(NSTextAlignment::Center);
        label.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
        label.setFont(Some(font));
        label.setTextColor(Some(colour));
        back.addSubview(&label);
    };
    line(title, 30.0, &NSFont::boldSystemFontOfSize(13.0), &NSColor::labelColor());
    line(about, 11.0, &NSFont::systemFontOfSize(11.0), &NSColor::secondaryLabelColor());
    panel.setContentView(Some(&back));
    panel
}

/// Draws the message to a file, because the test never shows it.
#[cfg(debug_assertions)]
pub fn picture(handle: &AppHandle, path: std::path::PathBuf) {
    let _ = handle.run_on_main_thread(move || PANEL.with(|p| {
        let view = p.borrow().as_ref().and_then(|panel| panel.contentView());
        let Some(view) = view else { return };
        let Some(bitmap) = view.bitmapImageRepForCachingDisplayInRect(view.bounds()) else { return };
        view.cacheDisplayInRect_toBitmapImageRep(view.bounds(), &bitmap);
        // SAFETY: PNG needs no properties.
        let png = unsafe { bitmap.representationUsingType_properties(NSBitmapImageFileType::PNG, &objc2_foundation::NSDictionary::new()) };
        let _ = png.map(|png| std::fs::write(path, png.to_vec()));
    }));
}
