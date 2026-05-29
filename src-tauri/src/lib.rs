mod claude;
mod codex;
mod render;
mod types;

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tauri::{
    image::Image,
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    Emitter, Manager, PhysicalPosition, WindowEvent,
};

#[cfg(target_os = "macos")]
use tauri::ActivationPolicy;

use crate::render::Renderer;
use crate::types::Snapshot;

struct ClaudeRate {
    /// Most recent /api/oauth/usage attempt (success or failure).
    last_attempt: Option<Instant>,
    /// Earliest moment at which the next attempt is allowed.
    next_allowed: Instant,
    /// Current backoff window. Zero in steady state.
    backoff: Duration,
}

struct AppState {
    snapshot: Mutex<Snapshot>,
    renderer: Renderer,
    /// Grace timer so the show-then-immediately-blur race on macOS doesn't
    /// hide the popover the instant we open it from the tray click.
    last_shown: Mutex<Option<Instant>>,
    /// Rate-control for the Claude API: idle cadence, activity nudges,
    /// and exponential backoff on errors all live here.
    claude_rate: Mutex<ClaudeRate>,
}

fn push_to_tray(app: &tauri::AppHandle) {
    let Some(state) = app.try_state::<Arc<AppState>>() else {
        return;
    };
    let snap = state.snapshot.lock().unwrap().clone();
    if let Some(png) = state.renderer.render(&snap) {
        if let Ok(image) = Image::from_bytes(&png) {
            if let Some(tray) = app.tray_by_id("main") {
                let _ = tray.set_icon(Some(image));
                let _ = tray.set_icon_as_template(false);
                let _ = tray.set_title(None::<&str>);
            }
        }
    }
    let _ = app.emit("snapshot", snap);
}

fn refresh_codex(app: &tauri::AppHandle) {
    let Some(state) = app.try_state::<Arc<AppState>>() else {
        return;
    };
    if let Some(u) = codex::fetch() {
        state.snapshot.lock().unwrap().codex = Some(u);
        push_to_tray(app);
    }
}

/// Idle cadence after a successful fetch.
const CLAUDE_STEADY_INTERVAL: Duration = Duration::from_secs(300);
/// Lower bound between any two attempts, no matter what.
const CLAUDE_MIN_INTERVAL: Duration = Duration::from_secs(30);
/// How long to wait after detecting Claude Code activity before fetching,
/// to let Anthropic's counters settle.
const CLAUDE_ACTIVITY_DELAY: Duration = Duration::from_secs(5);
const CLAUDE_FIRST_BACKOFF: Duration = Duration::from_secs(60);
const CLAUDE_MAX_BACKOFF: Duration = Duration::from_secs(30 * 60);

fn refresh_claude(app: &tauri::AppHandle) {
    let Some(state) = app.try_state::<Arc<AppState>>() else {
        return;
    };
    // Gate against the schedule.
    {
        let rate = state.claude_rate.lock().unwrap();
        let now = Instant::now();
        if now < rate.next_allowed {
            return;
        }
        if let Some(t) = rate.last_attempt {
            if now.duration_since(t) < CLAUDE_MIN_INTERVAL {
                return;
            }
        }
    }

    // Record attempt before the network call so a concurrent nudge can't
    // schedule a second call inside the min-interval.
    {
        let mut rate = state.claude_rate.lock().unwrap();
        rate.last_attempt = Some(Instant::now());
    }

    let fetched = claude::fetch();
    let mut rate = state.claude_rate.lock().unwrap();
    match fetched {
        Some(u) => {
            state.snapshot.lock().unwrap().claude = Some(u);
            rate.backoff = Duration::ZERO;
            rate.next_allowed = Instant::now() + CLAUDE_STEADY_INTERVAL;
            drop(rate);
            push_to_tray(app);
        }
        None => {
            let new_backoff = if rate.backoff.is_zero() {
                CLAUDE_FIRST_BACKOFF
            } else {
                (rate.backoff * 2).min(CLAUDE_MAX_BACKOFF)
            };
            rate.backoff = new_backoff;
            rate.next_allowed = Instant::now() + new_backoff;
            eprintln!(
                "session-watcher: Claude fetch failed, next attempt in {}s",
                new_backoff.as_secs()
            );
        }
    }
}

/// Move the gate forward so the poll loop will attempt sooner. Called from
/// the FSEvents watcher whenever Claude Code touches a JSONL — but never
/// shortcuts a backoff window or violates the MIN_INTERVAL floor.
fn nudge_claude_soon(state: &AppState) {
    let mut rate = state.claude_rate.lock().unwrap();
    if !rate.backoff.is_zero() {
        return;
    }
    let earliest = rate
        .last_attempt
        .map(|t| t + CLAUDE_MIN_INTERVAL)
        .unwrap_or_else(Instant::now);
    let target = (Instant::now() + CLAUDE_ACTIVITY_DELAY).max(earliest);
    if rate.next_allowed > target {
        rate.next_allowed = target;
    }
}

/// Codex now fetches from chatgpt.com/backend-api/wham/usage on each tick.
/// 30s keeps the menubar fresh without hammering the endpoint; rollout-tail
/// is still used as a fallback inside codex::fetch when the API is unreachable.
const CODEX_INTERVAL: Duration = Duration::from_secs(30);

fn start_pollers(app: tauri::AppHandle) {
    {
        let app = app.clone();
        std::thread::spawn(move || loop {
            refresh_codex(&app);
            std::thread::sleep(CODEX_INTERVAL);
        });
    }
    {
        let app = app.clone();
        std::thread::spawn(move || loop {
            refresh_claude(&app);
            std::thread::sleep(Duration::from_secs(5));
        });
    }
    start_claude_activity_watcher(app);
}

/// Watch `~/.claude/projects/` for any JSONL modification. Each event
/// means Claude Code just made an API call, so we nudge our gate forward.
fn start_claude_activity_watcher(app: tauri::AppHandle) {
    use notify::{event::EventKind, recommended_watcher, RecursiveMode, Watcher};

    std::thread::spawn(move || {
        let Some(root) = dirs::home_dir().map(|h| h.join(".claude").join("projects")) else {
            return;
        };
        if !root.exists() {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let mut watcher = match recommended_watcher(tx) {
            Ok(w) => w,
            Err(e) => {
                eprintln!("session-watcher: notify init failed: {e}");
                return;
            }
        };
        if let Err(e) = watcher.watch(&root, RecursiveMode::Recursive) {
            eprintln!("session-watcher: notify watch failed: {e}");
            return;
        }
        for event in rx {
            let Ok(evt) = event else { continue };
            if !matches!(
                evt.kind,
                EventKind::Modify(_) | EventKind::Create(_)
            ) {
                continue;
            }
            let touches_jsonl = evt.paths.iter().any(|p| {
                p.extension().and_then(|s| s.to_str()) == Some("jsonl")
            });
            if !touches_jsonl {
                continue;
            }
            if let Some(state) = app.try_state::<Arc<AppState>>() {
                nudge_claude_soon(&state);
            }
        }
    });
}

fn toggle_popover(app: &tauri::AppHandle, anchor: Option<PhysicalPosition<f64>>) {
    let Some(win) = app.get_webview_window("popover") else {
        return;
    };
    if win.is_visible().unwrap_or(false) {
        let _ = win.hide();
        return;
    }
    if let Some(pos) = anchor {
        if let Ok(size) = win.outer_size() {
            let x = pos.x as i32 - (size.width as i32) / 2;
            let y = pos.y as i32 + 4;
            let _ = win.set_position(PhysicalPosition::new(x, y));
        }
    }
    if let Some(state) = app.try_state::<Arc<AppState>>() {
        *state.last_shown.lock().unwrap() = Some(Instant::now());
    }
    let _ = win.show();
    let _ = win.set_focus();
}

#[tauri::command]
fn get_snapshot(state: tauri::State<Arc<AppState>>) -> Snapshot {
    state.snapshot.lock().unwrap().clone()
}

#[tauri::command]
fn refresh_all(app: tauri::AppHandle) -> Snapshot {
    refresh_codex(&app);
    refresh_claude(&app);
    if let Some(state) = app.try_state::<Arc<AppState>>() {
        return state.snapshot.lock().unwrap().clone();
    }
    Snapshot::default()
}

pub fn run() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![get_snapshot, refresh_all])
        .on_window_event(|window, event| {
            if window.label() != "popover" {
                return;
            }
            if let WindowEvent::Focused(false) = event {
                let state = window.app_handle().try_state::<Arc<AppState>>();
                let too_soon = state
                    .as_deref()
                    .and_then(|s| *s.last_shown.lock().unwrap())
                    .map_or(false, |t| t.elapsed() < Duration::from_millis(500));
                if !too_soon {
                    let _ = window.hide();
                }
            }
        })
        .setup(|app| {
            #[cfg(target_os = "macos")]
            app.set_activation_policy(ActivationPolicy::Accessory);

            let renderer = Renderer::new().map_err(|e| -> Box<dyn std::error::Error> {
                e.into()
            })?;
            let state = Arc::new(AppState {
                snapshot: Mutex::new(Snapshot::default()),
                renderer,
                last_shown: Mutex::new(None),
                claude_rate: Mutex::new(ClaudeRate {
                    last_attempt: None,
                    next_allowed: Instant::now(),
                    backoff: Duration::ZERO,
                }),
            });
            app.manage(state);

            let quit_item = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
            let refresh_item =
                MenuItem::with_id(app, "refresh", "Refresh now", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&refresh_item, &quit_item])?;

            let placeholder = Image::new_owned(vec![0, 0, 0, 0], 1, 1);
            let _tray = TrayIconBuilder::with_id("main")
                .icon(placeholder)
                .icon_as_template(false)
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "quit" => app.exit(0),
                    "refresh" => {
                        let app = app.clone();
                        std::thread::spawn(move || {
                            refresh_codex(&app);
                            refresh_claude(&app);
                        });
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        position,
                        ..
                    } = event
                    {
                        let app = tray.app_handle().clone();
                        std::thread::spawn({
                            let app = app.clone();
                            move || {
                                refresh_codex(&app);
                                refresh_claude(&app);
                            }
                        });
                        toggle_popover(&app, Some(position));
                    }
                })
                .build(app)?;

            push_to_tray(&app.handle().clone());
            start_pollers(app.handle().clone());
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
