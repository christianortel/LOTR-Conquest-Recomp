//! The window: gives the pages keyboard, mouse and clipboard, and puts their
//! picture on the screen. The program draws it itself (`soft.rs`), so it needs no
//! graphics driver and looks the same on every PC.

use crate::app::App;
use crate::{NAME, Wake, art, lock, music, pages, soft, theme};
use egui::ViewportId;
use egui_winit::accesskit_winit;
use softbuffer::Surface;
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::platform::windows::{Color, EventLoopBuilderExtWindows, WindowAttributesExtWindows};
use winit::window::{Icon, Theme, Window, WindowId};

pub enum Event { Wake, Reader(accesskit_winit::Event) }
impl From<accesskit_winit::Event> for Event {
    fn from(e: accesskit_winit::Event) -> Self { Event::Reader(e) }
}

/// For a test: the window stays invisible and closes after this time. Gets the
/// last picture, its width and how long the slowest one took.
pub struct Trial { pub time: Duration, pub done: Box<dyn FnOnce(Vec<u32>, usize, Duration)> }

/// So long after a page or a question has changed a press of the mouse does nothing.
const DOUBLE_CLICK: Duration = Duration::from_millis(350);
fn without_presses(events: &mut Vec<egui::Event>) { events.retain(|e| !matches!(e, egui::Event::PointerButton { pressed: true, .. })); }
/// Changes when other buttons come to lie under the pointer.
fn what_is_there(app: &App) -> String {
    format!("{:?} {:?} {} {} {} {} {}", app.page, app.dialog, app.form.see_rules, app.started.is_some(), app.hosted.is_some(), app.visited.is_some(), app.newer().is_some())
}

/// Shows the launcher until it is closed. `make` gets the way to wake the window.
pub fn run(make: impl FnOnce(Wake) -> App, trial: Option<Trial>) -> Result<(), String> {
    let mut builder = EventLoop::<Event>::with_user_event();
    builder.with_any_thread(trial.is_some());
    let events = builder.build().map_err(|e| e.to_string())?;
    let proxy = events.create_proxy();
    let waker = proxy.clone();
    let app = make(Arc::new(move || { let _ = waker.send_event(Event::Wake); }));
    let clipboard = lock::mode().clipboard(&app.out.home().join("user"));
    // Tests are silent.
    let music = (trial.is_none() && clipboard.is_none()).then(music::Player::new);
    let mut shell = Shell { app, music, clipboard, proxy, shown: None, trial, start: Instant::now(), next: None, slowest: Duration::ZERO, page: (String::new(), Instant::now()), error: None };
    events.run_app(&mut shell).map_err(|e| e.to_string())?;
    // The router and the game still get their goodbye; nobody has to watch that.
    if let Some(s) = &shell.shown { s.window.set_visible(false); }
    shell.error.map_or(Ok(()), Err)
}

struct Shell {
    app: App,
    music: Option<music::Player>,
    /// In a locked run the clipboard is this file.
    clipboard: Option<PathBuf>,
    proxy: EventLoopProxy<Event>,
    shown: Option<Shown>,
    trial: Option<Trial>,
    start: Instant,
    /// When egui wants to be painted again.
    next: Option<Instant>,
    slowest: Duration,
    /// What the page looked like last, and since when. The second press of a double click
    /// would hit whatever has just come under the pointer.
    page: (String, Instant),
    error: Option<String>,
}
struct Shown {
    window: Rc<Window>,
    surface: Surface<Rc<Window>, Rc<Window>>,
    state: egui_winit::State,
    ctx: egui::Context,
    painter: soft::Painter,
}

impl Shell {
    fn open(&mut self, events: &ActiveEventLoop) -> Result<Shown, String> {
        let monitor = events.primary_monitor().or_else(|| events.available_monitors().next());
        let (scale, screen, corner) = monitor.map_or((1.0, PhysicalSize::new(1280, 800), PhysicalPosition::new(0, 0)), |m| (m.scale_factor(), m.size(), m.position()));
        // Room for the title and the task bar.
        let room: LogicalSize<f64> = screen.to_logical(scale);
        let size = LogicalSize::new((room.width - 40.0).clamp(480.0, 1180.0), (room.height - 110.0).clamp(360.0, 760.0));
        let whole: PhysicalSize<u32> = size.to_physical(scale);
        // As large as the player wants all texts in Windows, but the pages need 480 x 360.
        let zoom = (crate::win::text_size() as f64).min(size.width / 480.0).min(size.height / 360.0).max(1.0);
        let middle = PhysicalPosition::new(corner.x + (screen.width.saturating_sub(whole.width) / 2) as i32, corner.y + (screen.height.saturating_sub(whole.height) as f64 * 0.38) as i32);
        let icon = |side: u32| Icon::from_rgba(art::icon(side), side, side).ok();
        let window = events.create_window(Window::default_attributes()
            .with_title(NAME).with_class_name(crate::win::CLASS).with_visible(false).with_inner_size(size).with_position(middle).with_min_inner_size(LogicalSize::new(480.0 * zoom, 360.0 * zoom))
            .with_theme(Some(Theme::Dark)).with_title_background_color(Some(Color::from_rgb(theme::GROUND.r(), theme::GROUND.g(), theme::GROUND.b())))
            .with_window_icon(icon((16.0 * scale) as u32)).with_taskbar_icon(icon((32.0 * scale) as u32))).map_err(|e| e.to_string())?;
        let window = Rc::new(window);
        let ctx = egui::Context::default();
        theme::set(&ctx);
        ctx.set_zoom_factor(zoom as f32);
        let wake = self.proxy.clone();
        ctx.set_request_repaint_callback(move |info| if info.delay.is_zero() { let _ = wake.send_event(Event::Wake); });
        let mut state = egui_winit::State::new(ctx.clone(), ViewportId::ROOT, &window, Some(window.scale_factor() as f32), window.theme(), Some(4096));
        state.init_accesskit(events, &window, self.proxy.clone());
        // Else Ctrl+V would read the real one (`pasted_by_key`).
        if self.clipboard.is_some() { state.set_clipboard_shortcuts(false); }
        let surface = Surface::new(&softbuffer::Context::new(window.clone()).map_err(|e| e.to_string())?, window.clone()).map_err(|e| e.to_string())?;
        Ok(Shown { window, surface, state, ctx, painter: soft::Painter::default() })
    }

    fn paint(&mut self, events: &ActiveEventLoop) {
        let Some(s) = &mut self.shown else { return };
        self.app.logic();
        let size = s.window.inner_size();
        // Nothing to see while it is minimised, but the game may have news.
        if let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) {
            let begun = Instant::now();
            let mut input = s.state.take_egui_input(&s.window);
            if self.page.1.elapsed() < DOUBLE_CLICK { without_presses(&mut input.events); }
            let app = &mut self.app;
            let mut out = s.ctx.run_ui(input, |ui| pages::show(app, ui));
            let page = what_is_there(&self.app);
            if page != self.page.0 { self.page = (page, Instant::now()); }
            let scale = out.pixels_per_point;
            if let Some(file) = &self.clipboard {
                out.platform_output.commands.retain(|c| match c { egui::OutputCommand::CopyText(t) => { let _ = std::fs::write(file, t); false } egui::OutputCommand::CopyImage(_) => false, _ => true });
            }
            s.state.handle_platform_output(&s.window, out.platform_output);
            s.painter.learn(&mut out.textures_delta);
            let shapes = s.ctx.tessellate(out.shapes, scale);
            if s.surface.resize(w, h).is_ok() && let Ok(mut b) = s.surface.buffer_mut() {
                s.painter.paint(&mut b, w.get() as usize, scale, &shapes, theme::GROUND);
                if let Some(t) = self.trial.take_if(|t| self.start.elapsed() > t.time) {
                    (t.done)(b.to_vec(), w.get() as usize, self.slowest);
                    events.exit();
                }
                let _ = b.present();
            }
            s.painter.forget(&mut out.textures_delta);
            let delay = out.viewport_output.get(&ViewportId::ROOT).map_or(Duration::MAX, |v| v.repaint_delay);
            self.next = begun.checked_add(delay.max(Duration::from_millis(15))).filter(|_| delay < Duration::from_secs(3600));
            self.slowest = self.slowest.max(begun.elapsed());
        }
        self.wishes(events);
    }

    fn wishes(&mut self, events: &ActiveEventLoop) {
        let Some(s) = &mut self.shown else { return };
        let w = std::mem::take(&mut self.app.wishes);
        let file = self.clipboard.clone();
        let there_now = |s: &mut Shown| match &file { Some(f) => std::fs::read_to_string(f).ok(), None => s.state.clipboard_text() };
        if w.paste { let text = there_now(s); self.app.pasted(text); s.window.request_redraw(); }
        if let Some(invite) = w.copied {
            // It lies there inside a message for the friends.
            let there = there_now(s).is_some_and(|t| t.contains(invite.as_str()));
            self.app.copied(invite, there);
            s.window.request_redraw();
        }
        if w.to_front { s.window.request_user_attention(Some(winit::window::UserAttentionType::Informational)); }
        if w.quit { events.exit(); }
    }
}

/// Ctrl+V in a locked run: the text of the file.
fn pasted_by_key(events: &mut Vec<egui::Event>, file: &std::path::Path) {
    if let Some(egui::Event::Key { key: egui::Key::V, pressed: true, modifiers, .. }) = events.last() && modifiers.command_only() && let Ok(text) = std::fs::read_to_string(file) { events.push(egui::Event::Paste(text)); }
}

impl ApplicationHandler<Event> for Shell {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        if self.shown.is_some() { return; }
        match self.open(events) {
            Ok(s) => self.shown = Some(s),
            Err(e) => { self.error = Some(e); events.exit(); return; }
        }
        // The letters of the game are there within moments; without them the first
        // page would change under the eyes. Everything else may come later.
        self.app.art.wait_for_letters(Duration::from_millis(250));
        // Painted before it is seen, so that it does not flash white.
        self.paint(events);
        if self.trial.is_none() && let Some(s) = &self.shown { s.window.set_visible(true); crate::update::arrived(&self.app.out.home()); }
    }

    fn new_events(&mut self, events: &ActiveEventLoop, cause: StartCause) {
        if matches!(cause, StartCause::ResumeTimeReached { .. }) { self.next = None; self.repaint(events); }
    }

    fn user_event(&mut self, events: &ActiveEventLoop, event: Event) {
        if let (Event::Reader(e), Some(s)) = (event, &mut self.shown) {
            match e.window_event {
                accesskit_winit::WindowEvent::InitialTreeRequested => s.ctx.enable_accesskit(),
                accesskit_winit::WindowEvent::ActionRequested(r) => s.state.on_accesskit_action_request(r),
                accesskit_winit::WindowEvent::AccessibilityDeactivated => s.ctx.disable_accesskit(),
            }
        }
        self.repaint(events);
    }

    fn window_event(&mut self, events: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(s) = &mut self.shown else { return };
        match event {
            WindowEvent::RedrawRequested => return self.paint(events),
            WindowEvent::CloseRequested => {
                if self.app.may_close() { self.app.quit(); events.exit(); } else { s.window.set_minimized(false); s.window.request_redraw(); }
                return;
            }
            _ => {}
        }
        if s.state.on_window_event(&s.window, &event).repaint { s.window.request_redraw(); }
        if matches!(event, WindowEvent::KeyboardInput { .. }) && let Some(file) = &self.clipboard { pasted_by_key(&mut s.state.egui_input_mut().events, file); }
    }

    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        if let Some(m) = &mut self.music {
            let hidden = self.shown.as_ref().is_none_or(|s| s.window.is_minimized() == Some(true));
            m.wish(self.app.music().filter(|_| !hidden), self.app.loudness());
        }
        // Once a second something may have changed while others are connected.
        let mut next = self.next;
        if self.app.watching() || self.trial.is_some() {
            let tick = Instant::now() + if self.trial.is_some() { Duration::from_millis(30) } else { Duration::from_secs(1) };
            next = Some(next.map_or(tick, |n| n.min(tick)));
        }
        events.set_control_flow(next.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }
}
impl Shell {
    fn repaint(&mut self, events: &ActiveEventLoop) {
        // Goes on even if Windows never asks for a new picture.
        self.app.logic();
        let Some(s) = &self.shown else { return };
        // Windows asks nobody to draw a window that cannot be seen.
        if self.trial.is_some() || s.window.is_minimized() == Some(true) { self.paint(events); } else { s.window.request_redraw(); }
    }
}
