//! Reminders as Mac notifications, with a Join button. macOS only shows them for an app that is properly installed.
#![cfg(target_os = "macos")]

use block2::{DynBlock, RcBlock};
use kite_core::reminders::Reminder;
use objc2::rc::Retained;
use objc2::runtime::{Bool, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{define_class, msg_send, AnyThread};
use objc2_foundation::{ns_string, NSArray, NSBundle, NSError, NSSet, NSString};
use objc2_user_notifications::*;
use serde::Serialize;
use std::ptr::NonNull;
use std::sync::{mpsc, OnceLock};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};

static HANDLE: OnceLock<AppHandle> = OnceLock::new();

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Allowed {
    Yes,
    No,
    /// macOS hasn't asked you yet.
    Unasked,
    /// Kite runs from its project folder, where macOS offers none.
    NotInstalled,
}

define_class!(
    // SAFETY: NSObject has no rules for subclasses, and this has no `Drop`.
    #[unsafe(super(NSObject))]
    #[name = "KiteNotified"]
    struct Notified;

    unsafe impl NSObjectProtocol for Notified {}

    unsafe impl UNUserNotificationCenterDelegate for Notified {
        /// Also shown while Kite is in front.
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn show(&self, _center: &UNUserNotificationCenter, _notification: &UNNotification, done: &DynBlock<dyn Fn(UNNotificationPresentationOptions)>) {
            done.call((UNNotificationPresentationOptions::Banner | UNNotificationPresentationOptions::List | UNNotificationPresentationOptions::Sound,));
        }

        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn clicked(&self, _center: &UNUserNotificationCenter, response: &UNNotificationResponse, done: &DynBlock<dyn Fn()>) {
            let action = response.actionIdentifier().to_string();
            open(&response.notification().request().identifier().to_string(), action == "join");
            done.call(());
        }
    }
);

/// What a notification leads to is in its name, so it still works after Kite was started again.
fn name(reminder: &Reminder) -> String {
    format!("{}\n{}\n{}", reminder.day, reminder.join.as_deref().unwrap_or_default(), reminder.title)
}

fn open(name: &str, join: bool) {
    let mut parts = name.split('\n');
    let (day, url) = (parts.next().unwrap_or_default(), parts.next().unwrap_or_default());
    if join {
        if url.starts_with("https://") {
            let _ = ::open::that_detached(url);
        }
        return;
    }
    let Some(handle) = HANDLE.get() else { return };
    if let Some(window) = handle.get_webview_window("main") {
        let _ = window.show();
        let _ = window.set_focus();
    }
    let _ = handle.emit("open-day", day);
}

/// Asking for the notification centre outside an app bundle ends the program.
fn center() -> Option<Retained<UNUserNotificationCenter>> {
    NSBundle::mainBundle().bundleIdentifier().is_some().then(UNUserNotificationCenter::currentNotificationCenter)
}

/// Call once, before the app is done starting, so that a click that started Kite isn't lost.
pub fn start(handle: AppHandle) {
    let _ = HANDLE.set(handle);
    let Some(center) = center() else { return };
    // SAFETY: plain creation of an object without state.
    let notified: Retained<Notified> = unsafe { msg_send![Notified::alloc(), init] };
    center.setDelegate(Some(ProtocolObject::from_ref(&*notified)));
    // The centre doesn't keep it alive, and it is needed until Kite ends.
    std::mem::forget(notified);
    let join = UNNotificationAction::actionWithIdentifier_title_options(ns_string!("join"), ns_string!("Join"), UNNotificationActionOptions::Foreground);
    let meeting = UNNotificationCategory::categoryWithIdentifier_actions_intentIdentifiers_options(
        ns_string!("meeting"), &NSArray::from_retained_slice(&[join]), &NSArray::new(), UNNotificationCategoryOptions::empty());
    center.setNotificationCategories(&NSSet::from_retained_slice(&[meeting]));
}

/// Tests must not put anything on your screen.
pub fn tested() -> bool {
    cfg!(debug_assertions) && std::env::var_os("KITE_SELFTEST").is_some()
}

/// macOS asks you the first time only.
pub fn ask() {
    if tested() {
        return;
    }
    let Some(center) = center() else { return };
    let done = RcBlock::new(|_: Bool, _: *mut NSError| {});
    center.requestAuthorizationWithOptions_completionHandler(UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound, &done);
}

/// Not for the main thread: macOS answers in its own time.
pub fn allowed() -> Allowed {
    let Some(center) = center() else { return Allowed::NotInstalled };
    let (tell, answer) = mpsc::channel();
    let done = RcBlock::new(move |settings: NonNull<UNNotificationSettings>| {
        // SAFETY: macOS hands over settings that live as long as this call.
        let _ = tell.send(unsafe { settings.as_ref() }.authorizationStatus());
    });
    center.getNotificationSettingsWithCompletionHandler(&done);
    match answer.recv_timeout(Duration::from_secs(2)) {
        Ok(UNAuthorizationStatus::Denied) => Allowed::No,
        Ok(UNAuthorizationStatus::NotDetermined) | Err(_) => Allowed::Unasked,
        Ok(_) => Allowed::Yes,
    }
}

pub fn show(reminder: &Reminder) {
    if tested() {
        return;
    }
    let Some(center) = center() else { return };
    let content = UNMutableNotificationContent::new();
    content.setTitle(&NSString::from_str(&reminder.title));
    content.setBody(&NSString::from_str(&reminder.about));
    content.setSound(Some(&UNNotificationSound::defaultSound()));
    if reminder.join.is_some() {
        content.setCategoryIdentifier(ns_string!("meeting"));
    }
    let request = UNNotificationRequest::requestWithIdentifier_content_trigger(&NSString::from_str(&name(reminder)), &content, None);
    center.addNotificationRequest_withCompletionHandler(&request, None);
}
