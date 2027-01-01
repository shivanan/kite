#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod act;
mod agenda;
mod app;
mod assistants;
#[cfg(all(debug_assertions, target_os = "macos"))]
mod backstage;
mod codes;
mod health;
mod hud;
mod later;
mod notify;
mod quick_look;
mod reader_keys;
#[cfg(debug_assertions)]
mod selftest;
mod source;
mod pangram;
mod symbols;
mod updates;
mod writing;

use app::App;
use kite_core::email_html::IMAGE_SCHEME;
use kite_core::{backup, demo, logins};
use std::path::PathBuf;
use tauri::{AppHandle, Emitter, Manager, RunEvent, Url, WebviewUrl, WebviewWindowBuilder, WindowEvent};

/// The window only ever shows Kite itself. Links go to the browser.
fn allow_navigation(handle: &AppHandle, url: &Url) -> bool {
    // One of Kite's own buttons inside an email page.
    if let Some(action) = url.as_str().strip_prefix(&handle.state::<App>().actions) {
        let _ = handle.emit("page-action", action);
        return false;
    }
    match url.scheme() {
        "tauri" | "about" => true,
        "http" if cfg!(debug_assertions) && url.port() == Some(1420) => true,
        "http" | "https" | "mailto" => {
            if let Err(e) = open_link(url) {
                eprintln!("could not open a link: {e}");
            }
            false
        }
        _ => false,
    }
}

fn open_link(url: &Url) -> std::io::Result<()> {
    #[cfg(debug_assertions)]
    if selftest::enabled() {
        selftest::record_link(url);
        return Ok(());
    }
    open::that_detached(url.as_str())
}

/// How many made-up messages to use instead of real accounts. Set KITE_DEMO=2000 to try it.
fn sample_size() -> Option<usize> {
    let set = std::env::var("KITE_DEMO").ok().and_then(|n| n.parse().ok());
    #[cfg(debug_assertions)]
    let set = set.or(selftest::enabled().then_some(2000));
    set
}

type Setup = Result<(App, Option<PathBuf>), Box<dyn std::error::Error>>;

fn set_up() -> Setup {
    if let Some(count) = sample_size() {
        let folder = std::env::temp_dir().join(format!("kite-sample-{}", std::process::id()));
        std::fs::create_dir_all(&folder)?;
        let store = app::open_store(&folder)?;
        demo::fill(&store, count)?;
        demo::calendars(&store, act::now(), 0)?;
        // The window test adds this later, because its first checks count emails.
        if std::env::var_os("KITE_SELFTEST").is_none() {
            demo::showcase(&store, act::now())?;
            demo::codes(&store, act::now())?;
            demo::meeting(&store, act::now())?;
        }
        return Ok((App::new(store, folder.clone(), true), Some(folder)));
    }
    let folder = logins::data_dir()?;
    // Two copies syncing the same mailbox would waste its quota. The lock ends with the process.
    let lock = std::fs::File::create(folder.join("kite.lock"))?;
    if lock.try_lock().is_err() {
        return Err("Kite is already running.".into());
    }
    std::mem::forget(lock);
    let (store, note) = backup::open(&folder)?;
    let app = App::new(store, folder, false);
    // Quitting sends these first, so this is a crash, a shutdown, or an email that couldn't go out.
    let unsent = (app.store.reopen_queued()? > 0).then(|| "Kite closed before an email you sent had gone out. It was not sent, and is back in Drafts.".to_string());
    let notes: Vec<String> = [note, unsent].into_iter().flatten().collect();
    *app.note.lock().unwrap() = (!notes.is_empty()).then(|| notes.join("\n\n"));
    act::tidy_outgoing(&app);
    Ok((app, None))
}

fn main() {
    // An assistant started this copy, to talk to the one with the window.
    if std::env::args().nth(1).as_deref() == Some("mcp") {
        return assistants::go_between();
    }
    let (app, sample_folder) = match set_up() {
        Ok(ready) => ready,
        Err(e) => {
            health::complain(&format!("Kite could not start: {e}"));
            std::process::exit(1);
        }
    };

    let builder = tauri::Builder::default();
    macro_rules! commands {
        ($($extra:path),*) => {
            tauri::generate_handler![
                app::accounts, app::inbox_unread, app::connect, app::google_app, app::use_google_app, app::sign_in, app::cancel_sign_in, app::open_sign_in_again, codes::recent_codes, codes::copy_secret, app::threads, app::search, app::search_gmail,
                app::thread, app::event, app::details, source::view_source, app::quote, app::quotes_with, app::quote_hits, app::place_size, app::symbols, pangram::check_for_ai, pangram::pangram_account, pangram::set_pangram_key, app::quick_look, app::complete_thread, app::allow_images, app::save_attachment,
                act::act, act::mark_read, act::undo, act::label_choices, act::create_label, act::senders, act::people,
                act::drafts, act::draft, act::new_draft, act::answer_draft, act::files_around, act::save_draft, act::change_sender, act::attach,
                act::send_draft, act::send_now, act::discard_draft, act::clean_html, act::preview, act::unsubscribe_options, act::unsubscribe,
                act::print, act::set_zoom, act::zoom, act::compact, act::set_compact, act::set_look, act::set_reading, act::open_url, act::check_now, act::unschedule,
                later::snooze, later::cancel_timers, later::splits, later::add_split, later::remove_split, later::gmail_tabs, later::set_gmail_tabs,
                later::snippets, later::save_snippet, later::delete_snippet, later::quit,
                writing::write, writing::name_window, writing::written, writing::put_away,
                agenda::calendars, agenda::show_calendar, agenda::agenda, agenda::coming_up, agenda::day_plan, agenda::block_time, agenda::fit_block, agenda::busy_days, agenda::event_details, agenda::week_start, agenda::set_week_start, agenda::calendar_accounts, agenda::connect_calendar,
                agenda::event_form, agenda::event_copy, agenda::add_event, agenda::change_event, agenda::delete_event, agenda::invitation, agenda::answer_event, agenda::suggest_event, agenda::busy_times, app::thread_row, app::complete_since, app::older, app::set_all_mail, agenda::reminders, agenda::set_reminders, agenda::event_conflicts, agenda::resolve_conflict,
                health::overview, health::startup_note, health::back_up, health::retry_downloads, health::remove_account,
                updates::updates, updates::check_updates, updates::set_update_checks, updates::dismiss_update, updates::open_update, assistants::assistants, assistants::set_assistants, $($extra),*
            ]
        };
    }
    #[cfg(debug_assertions)]
    let builder = builder.invoke_handler(commands![
        selftest::selftest_start,
        selftest::selftest_focus,
        selftest::selftest_showcase, selftest::selftest_code, selftest::selftest_assistants, selftest::selftest_meeting, selftest::selftest_clipboard, selftest::selftest_hud,
        selftest::selftest_look,
        selftest::selftest_theme,
        selftest::selftest_status,
        selftest::selftest_older,
        selftest::selftest_tour,
        selftest::selftest_update,
        selftest::selftest_pictures,
        selftest::selftest_preview,
        selftest::selftest_pause,
        selftest::selftest_close,
        selftest::selftest_windows, selftest::selftest_menu,
        selftest::selftest_source,
        selftest::selftest_send_rest,
        selftest::selftest_ask,
        selftest::selftest_reachable,
        selftest::selftest_key,
        selftest::selftest_drag, selftest::selftest_note, selftest::selftest_click,
        selftest::selftest_render,
        selftest::selftest_remote_loads,
        selftest::selftest_image_loads,
        selftest::selftest_finish
    ]);
    #[cfg(not(debug_assertions))]
    let builder = builder.invoke_handler(commands![]);

    let app = builder
        .plugin(codes::shortcut())
        .manage(app)
        .menu(later::menu)
        .on_menu_event(|handle, event| later::on_menu(handle, event.id().as_ref()))
        .register_asynchronous_uri_scheme_protocol(IMAGE_SCHEME, |context, request, responder| {
            let handle = context.app_handle().clone();
            tauri::async_runtime::spawn(async move { responder.respond(app::image(handle, request.uri().path().into()).await) });
        })
        .register_uri_scheme_protocol(act::PRINT_SCHEME, |context, request| {
            let (status, page) = match act::printable(context.app_handle(), request.uri().path()) {
                Ok(page) => (200, page),
                Err(e) => (404, e),
            };
            let reply = tauri::http::Response::builder().status(status).header("Content-Type", "text/html; charset=utf-8");
            reply.body(page.into_bytes()).unwrap_or_default()
        })
        .register_uri_scheme_protocol(source::SCHEME, |context, request| {
            let page = source::page(context.app_handle(), request.uri().path());
            let reply = tauri::http::Response::builder().status(if page.is_some() { 200 } else { 404 }).header("Content-Type", "text/html; charset=utf-8");
            reply.body(page.unwrap_or_default().into_bytes()).unwrap_or_default()
        })
        .setup(|app| {
            let handle = app.handle().clone();
            // Before there is a window, so it never shows the other colours first.
            if let Ok(Some(look)) = app.state::<App>().store.setting("look") {
                act::wear(&handle, &look);
            }
            let window = WebviewWindowBuilder::new(app, "main", WebviewUrl::default())
                .title("Kite")
                .inner_size(1440.0, 900.0)
                .min_inner_size(820.0, 480.0)
                .on_navigation(move |url| allow_navigation(&handle, url));
            // Kite's toolbar is the title bar.
            #[cfg(target_os = "macos")]
            let window = window
                .title_bar_style(tauri::TitleBarStyle::Overlay)
                .hidden_title(true)
                .traffic_light_position(tauri::LogicalPosition::new(16.0, 22.0));
            window.build()?;
            #[cfg(target_os = "macos")]
            {
                reader_keys::forward(app.handle().clone());
                later::stay_awake();
                notify::start(app.handle().clone());
            }
            codes::watch(app.handle().clone());
            assistants::listen(app.handle().clone());
            if !app.state::<App>().sample {
                app::start_all(app.handle().clone());
                health::tend(app.handle().clone());
                updates::watch(app.handle().clone());
                agenda::remind(app.handle().clone());
            } else {
                app::pretend(app.handle().clone());
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::Destroyed = event {
                source::closed(window.app_handle(), window.label());
            }
            if writing::is_writing(window.label()) {
                match event {
                    WindowEvent::CloseRequested { api, .. } => {
                        api.prevent_close();
                        writing::ask_to_close(window.app_handle(), window.label());
                    }
                    WindowEvent::Focused(focused) => window.state::<App>().set_in_use(*focused),
                    _ => {}
                }
                return;
            }
            if window.label() != "main" {
                return;
            }
            // Snoozed and scheduled mail needs Kite running. Clicking it in the Dock brings the window back.
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
            if let WindowEvent::Focused(focused) = event {
                #[cfg(target_os = "macos")]
                reader_keys::IN_FRONT.store(*focused, std::sync::atomic::Ordering::Relaxed);
                window.state::<App>().set_in_use(*focused);
            }
        })
        .build(tauri::generate_context!())
        .expect("Kite could not start");
    #[cfg(all(debug_assertions, target_os = "macos"))]
    let app = {
        let mut app = app;
        if backstage::enabled() {
            app.set_activation_policy(tauri::ActivationPolicy::Prohibited);
            backstage::hide();
        }
        app
    };
    app.run(move |handle, event| match event {
            RunEvent::Exit => {
                app::tidy_preview();
                if let Some(folder) = &sample_folder {
                    let _ = std::fs::remove_dir_all(folder);
                }
            }
            #[cfg(target_os = "macos")]
            RunEvent::Reopen { .. } => later::show(handle),
            _ => {}
        });
}
