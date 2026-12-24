use std::io;
use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use crossterm::event::{
    self, DisableMouseCapture, EnableMouseCapture, Event, KeyCode, KeyEvent, KeyEventKind,
    KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;

use crate::error::Result;
use crate::game::demo::build_demo_expedition;
use crate::ui::app::{AppState, ModalOverlay, RightTab, SwitchTarget, ViewStatus};
use crate::ui::map_canvas::{EffectiveZoom, ZoomLevel};
use crate::ui::widgets::draw_ui;
use crate::watcher::{SaveWatcher, WatchEvent};

/// Terminal guard ensuring raw mode, alternate screen, and mouse capture are
/// always cleanly restored on exit or panic.
struct TerminalGuard;

impl TerminalGuard {
    fn enter() -> Result<Self> {
        enable_raw_mode()?;
        let mut stdout = io::stdout();
        execute!(stdout, EnterAlternateScreen, EnableMouseCapture)?;
        Ok(Self)
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        let _ = execute!(io::stdout(), LeaveAlternateScreen, DisableMouseCapture);
    }
}

pub fn run_tui(
    initial_profile: Option<PathBuf>,
    explicit_profile: Option<PathBuf>,
    demo_mode: bool,
    poll_interval: Duration,
    ascii: bool,
) -> Result<()> {
    let _guard = TerminalGuard::enter()?;
    let backend = CrosstermBackend::new(io::stdout());
    let mut terminal = Terminal::new(backend)?;
    terminal.clear()?;

    let mut watcher: Option<SaveWatcher> = None;
    let mut watch_rx: Option<Receiver<WatchEvent>> = None;

    let initial_status = if demo_mode {
        ViewStatus::Active(Box::new(build_demo_expedition()))
    } else if let Some(dir) = initial_profile {
        let (w, rx) = SaveWatcher::spawn(dir.clone(), poll_interval);
        watcher = Some(w);
        watch_rx = Some(rx);
        ViewStatus::Loading(dir)
    } else {
        ViewStatus::Error(
            "未自动发现《暗黑地牢》Steam 存档目录。请按 D 预览内置演示地图，或启动时传入 profile_0 路径。"
                .into(),
        )
    };

    let mut app = AppState::new(initial_status, explicit_profile, ascii);

    let tick_rate = Duration::from_millis(220);
    let mut last_tick = Instant::now();

    while !app.should_quit {
        // Drain background watcher updates
        if let Some(rx) = &watch_rx {
            while let Ok(ev) = rx.try_recv() {
                app.apply_watch_event(ev);
            }
        }

        // Handle requested profile / demo switch
        if let Some(target) = app.pending_switch.take() {
            if let Some(old) = watcher.take() {
                old.stop();
            }
            watch_rx = None;
            match target {
                SwitchTarget::Demo => {
                    app.enter_demo();
                }
                SwitchTarget::Profile(dir) => {
                    app.status = ViewStatus::Loading(dir.clone());
                    let (w, rx) = SaveWatcher::spawn(dir, poll_interval);
                    watcher = Some(w);
                    watch_rx = Some(rx);
                }
            }
        }

        terminal.draw(|f| draw_ui(f, &mut app))?;

        let timeout = tick_rate.saturating_sub(last_tick.elapsed());
        if event::poll(timeout)? {
            match event::read()? {
                Event::Key(key) if key.kind == KeyEventKind::Press => {
                    handle_key(&mut app, key);
                }
                Event::Mouse(mouse) => {
                    handle_mouse(&mut app, mouse);
                }
                _ => {}
            }
        }

        if last_tick.elapsed() >= tick_rate {
            app.tick = app.tick.wrapping_add(1);
            last_tick = Instant::now();
        }
    }

    if let Some(w) = watcher {
        w.stop();
    }
    Ok(())
}

fn handle_key(app: &mut AppState, key: KeyEvent) {
    // Ctrl+C always exits cleanly
    if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
        app.should_quit = true;
        return;
    }

    // Modal overlay intercepts keys first
    if let Some(overlay) = app.overlay.clone() {
        match overlay {
            ModalOverlay::Help => match key.code {
                KeyCode::Esc | KeyCode::Char('?') | KeyCode::Char('q') | KeyCode::Enter => {
                    app.overlay = None;
                }
                _ => {}
            },
            ModalOverlay::ProfilePicker { profiles, selected } => {
                let total = profiles.len() + 1; // +1 for Demo mode
                match key.code {
                    KeyCode::Esc | KeyCode::Char('q') => {
                        app.overlay = None;
                    }
                    KeyCode::Up | KeyCode::Char('k') => {
                        let next = (selected + total - 1) % total;
                        app.overlay = Some(ModalOverlay::ProfilePicker {
                            profiles,
                            selected: next,
                        });
                    }
                    KeyCode::Down | KeyCode::Char('j') => {
                        let next = (selected + 1) % total;
                        app.overlay = Some(ModalOverlay::ProfilePicker {
                            profiles,
                            selected: next,
                        });
                    }
                    KeyCode::Enter => {
                        app.overlay = None;
                        if selected < profiles.len() {
                            app.pending_switch =
                                Some(SwitchTarget::Profile(profiles[selected].dir.clone()));
                        } else {
                            app.pending_switch = Some(SwitchTarget::Demo);
                        }
                    }
                    _ => {}
                }
            }
        }
        return;
    }

    // Shift + Arrow/HJKL pans map smoothly
    if key.modifiers.contains(KeyModifiers::SHIFT) {
        match key.code {
            KeyCode::Left | KeyCode::Char('H') => {
                app.pan_x += 4;
                return;
            }
            KeyCode::Right | KeyCode::Char('L') => {
                app.pan_x -= 4;
                return;
            }
            KeyCode::Up | KeyCode::Char('K') => {
                app.pan_y += 2;
                return;
            }
            KeyCode::Down | KeyCode::Char('J') => {
                app.pan_y -= 2;
                return;
            }
            _ => {}
        }
    }

    match key.code {
        KeyCode::Char('q') | KeyCode::Esc => app.should_quit = true,
        KeyCode::Char('?') => app.overlay = Some(ModalOverlay::Help),
        KeyCode::Char('P') => app.open_profile_picker(),
        KeyCode::Char('D') => app.pending_switch = Some(SwitchTarget::Demo),

        // Spatial map cursor navigation
        KeyCode::Left | KeyCode::Char('h') => app.move_cursor_spatial(-1, 0),
        KeyCode::Right | KeyCode::Char('l') => app.move_cursor_spatial(1, 0),
        KeyCode::Up | KeyCode::Char('k') => app.move_cursor_spatial(0, -1),
        KeyCode::Down | KeyCode::Char('j') => app.move_cursor_spatial(0, 1),

        // Notable / quick tactical jumps
        KeyCode::Tab | KeyCode::Char('n') => app.cycle_notable(true),
        KeyCode::BackTab | KeyCode::Char('p') => app.cycle_notable(false),
        KeyCode::Char('g') => app.jump_to_quest(),
        KeyCode::Char('s') => app.jump_to_secret(),
        KeyCode::Char('c') => app.center_on_player(),
        KeyCode::Char(']') => {
            app.tab = RightTab::Objectives;
            app.step_objective(1);
        }
        KeyCode::Char('[') => {
            app.tab = RightTab::Objectives;
            app.step_objective(-1);
        }

        // Right panel tabs
        KeyCode::Char('1') => {
            app.tab = RightTab::Inspector;
            app.side_scroll = 0;
        }
        KeyCode::Char('2') => {
            app.tab = RightTab::Objectives;
            app.side_scroll = 0;
        }
        KeyCode::Char('3') => {
            app.tab = RightTab::Party;
            app.side_scroll = 0;
        }
        KeyCode::Char('4') => {
            app.tab = RightTab::Curios;
            app.side_scroll = 0;
        }
        KeyCode::Char('t') => {
            app.tab = app.tab.next();
            app.side_scroll = 0;
        }

        // Side panel scrolling
        KeyCode::PageDown | KeyCode::Char('d') => {
            app.side_scroll = app.side_scroll.saturating_add(5);
        }
        KeyCode::PageUp | KeyCode::Char('u') => {
            app.side_scroll = app.side_scroll.saturating_sub(5);
        }

        // Map zoom controls
        KeyCode::Char('+') | KeyCode::Char('=') => {
            let eff = app
                .map_transform
                .map(|t| t.effective_zoom)
                .unwrap_or(EffectiveZoom::Balanced);
            app.zoom = app.zoom.zoom_in(eff);
        }
        KeyCode::Char('-') => {
            let eff = app
                .map_transform
                .map(|t| t.effective_zoom)
                .unwrap_or(EffectiveZoom::Balanced);
            app.zoom = app.zoom.zoom_out(eff);
        }
        KeyCode::Char('0') => {
            app.zoom = ZoomLevel::Auto;
            app.pan_x = 0;
            app.pan_y = 0;
        }
        _ => {}
    }
}

fn handle_mouse(app: &mut AppState, mouse: MouseEvent) {
    if app.overlay.is_some() {
        return;
    }
    match mouse.kind {
        MouseEventKind::Down(MouseButton::Left) => {
            app.handle_map_click(mouse.column, mouse.row);
        }
        MouseEventKind::ScrollUp => {
            let in_map = app.map_transform.is_some_and(|tf| {
                mouse.column >= tf.inner.x
                    && mouse.column < tf.inner.x + tf.inner.width
                    && mouse.row >= tf.inner.y
                    && mouse.row < tf.inner.y + tf.inner.height
            });
            if in_map {
                let eff = app
                    .map_transform
                    .map(|t| t.effective_zoom)
                    .unwrap_or(EffectiveZoom::Balanced);
                app.zoom = app.zoom.zoom_in(eff);
            } else {
                app.side_scroll = app.side_scroll.saturating_sub(3);
            }
        }
        MouseEventKind::ScrollDown => {
            let in_map = app.map_transform.is_some_and(|tf| {
                mouse.column >= tf.inner.x
                    && mouse.column < tf.inner.x + tf.inner.width
                    && mouse.row >= tf.inner.y
                    && mouse.row < tf.inner.y + tf.inner.height
            });
            if in_map {
                let eff = app
                    .map_transform
                    .map(|t| t.effective_zoom)
                    .unwrap_or(EffectiveZoom::Balanced);
                app.zoom = app.zoom.zoom_out(eff);
            } else {
                app.side_scroll = app.side_scroll.saturating_add(3);
            }
        }
        _ => {}
    }
}
