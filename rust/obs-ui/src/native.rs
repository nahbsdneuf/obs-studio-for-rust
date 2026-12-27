//! Native window for the UI: winit opens the window and delivers input,
//! softbuffer hands our software framebuffer to the operating system.
//!
//! Everything inside the window is drawn by `ui.rs` on the CPU, so there is
//! no web page, no server and no browser, and no GPU dependency.

use crate::fb::{Key, Mods};
use crate::ui::Ui;
use softbuffer::{Context, Surface};
use std::num::NonZeroU32;
use std::rc::Rc;
use std::time::{Duration, Instant};
use winit::dpi::LogicalSize;
use winit::event::{ElementState, Event, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Window, WindowBuilder};

/// Open the window and run the UI loop until the window is closed.
pub fn run(mut ui: Ui, title: &str) -> Result<(), String> {
    let event_loop =
        EventLoop::new().map_err(|e| format!("cannot start the window system: {e}"))?;
    let window = WindowBuilder::new()
        .with_title(title)
        .with_inner_size(LogicalSize::new(1280.0, 720.0))
        .with_min_inner_size(LogicalSize::new(900.0, 560.0))
        .build(&event_loop)
        .map_err(|e| format!("cannot open the window: {e}"))?;
    let window = Rc::new(window);
    let context = Context::new(window.clone())
        .map_err(|e| format!("cannot connect the window to the display: {e}"))?;
    let mut surface = Surface::new(&context, window.clone())
        .map_err(|e| format!("cannot create the drawing surface: {e}"))?;

    let size = window.inner_size();
    ui.resize(size.width.max(1), size.height.max(1));
    let mut dirty = true;
    let mut next_tick = Instant::now();

    event_loop
        .run(move |event, elwt| {
            elwt.set_control_flow(ControlFlow::WaitUntil(next_tick));
            match event {
                Event::WindowEvent { event, .. } => match event {
                    WindowEvent::CloseRequested => elwt.exit(),
                    WindowEvent::Resized(new_size) => {
                        if new_size.width > 0 && new_size.height > 0 {
                            ui.resize(new_size.width, new_size.height);
                            dirty = true;
                        }
                    }
                    WindowEvent::CursorMoved { position, .. } => {
                        ui.mouse_moved(position.x, position.y);
                        dirty = true;
                    }
                    WindowEvent::MouseInput {
                        state,
                        button: MouseButton::Left,
                        ..
                    } => {
                        if state == ElementState::Pressed {
                            ui.mouse_down();
                        } else {
                            ui.mouse_up();
                        }
                        dirty = true;
                    }
                    WindowEvent::MouseWheel { delta, .. } => {
                        let dy = match delta {
                            MouseScrollDelta::LineDelta(_, y) => y,
                            MouseScrollDelta::PixelDelta(pos) => pos.y as f32 / 40.0,
                        };
                        ui.wheel(dy);
                        dirty = true;
                    }
                    WindowEvent::ModifiersChanged(modifiers) => {
                        let state = modifiers.state();
                        ui.set_mods(Mods {
                            ctrl: state.control_key(),
                            alt: state.alt_key(),
                            shift: state.shift_key(),
                            meta: state.super_key(),
                        });
                    }
                    WindowEvent::KeyboardInput { event, .. } => {
                        if event.state == ElementState::Pressed {
                            if let Some((name, special)) = map_key(event.physical_key) {
                                if !event.repeat {
                                    ui.key_down(&name, special);
                                    dirty = true;
                                }
                            }
                            if let Some(text) = event.text {
                                for ch in text.chars() {
                                    if !ch.is_control() {
                                        ui.text(ch);
                                        dirty = true;
                                    }
                                }
                            }
                        }
                    }
                    _ => {}
                },
                Event::AboutToWait => {
                    let now = Instant::now();
                    if dirty || now >= next_tick {
                        draw(&mut ui, &window, &mut surface);
                        dirty = false;
                        next_tick =
                            Instant::now() + Duration::from_millis(ui.frame_interval_ms());
                    }
                }
                _ => {}
            }
        })
        .map_err(|e| format!("window loop stopped with an error: {e}"))
}

/// Copy the framebuffer to the window surface and present it.
fn draw(ui: &mut Ui, window: &Rc<Window>, surface: &mut Surface<Rc<Window>, Rc<Window>>) {
    ui.draw();
    let width = match NonZeroU32::new(ui.fb.w) {
        Some(w) => w,
        None => return,
    };
    let height = match NonZeroU32::new(ui.fb.h) {
        Some(h) => h,
        None => return,
    };
    if surface.resize(width, height).is_err() {
        return;
    }
    if let Ok(mut buffer) = surface.buffer_mut() {
        let len = buffer.len().min(ui.fb.px.len());
        buffer[..len].copy_from_slice(&ui.fb.px[..len]);
        let _ = buffer.present();
    }
    let _ = window;
}

/// Map a physical key to a hotkey name (`A`, `F2`, `Ctrl` is not a name) and
/// an editing key for text fields. Returns `None` for modifier keys and keys
/// the UI does not use.
fn map_key(key: PhysicalKey) -> Option<(String, Option<Key>)> {
    let PhysicalKey::Code(code) = key else {
        return None;
    };
    use KeyCode::*;
    let (name, special): (&str, Option<Key>) = match code {
        Backspace => ("Backspace", Some(Key::Backspace)),
        Enter | NumpadEnter => ("Enter", Some(Key::Enter)),
        Escape => ("Escape", Some(Key::Escape)),
        Tab => ("Tab", Some(Key::Tab)),
        Delete => ("Delete", Some(Key::Delete)),
        ArrowUp => ("Up", Some(Key::Up)),
        ArrowDown => ("Down", Some(Key::Down)),
        ArrowLeft => ("Left", Some(Key::Left)),
        ArrowRight => ("Right", Some(Key::Right)),
        Home => ("Home", Some(Key::Home)),
        End => ("End", Some(Key::End)),
        Space => ("Space", None),
        Minus | NumpadSubtract => ("-", None),
        Equal | NumpadAdd => ("=", None),
        BracketLeft => ("[", None),
        BracketRight => ("]", None),
        Backslash => ("\\", None),
        Semicolon => (";", None),
        Quote => ("'", None),
        Comma | NumpadComma => (",", None),
        Period | NumpadDecimal => (".", None),
        Slash | NumpadDivide => ("/", None),
        Backquote => ("`", None),
        Digit0 | Numpad0 => ("0", None),
        Digit1 | Numpad1 => ("1", None),
        Digit2 | Numpad2 => ("2", None),
        Digit3 | Numpad3 => ("3", None),
        Digit4 | Numpad4 => ("4", None),
        Digit5 | Numpad5 => ("5", None),
        Digit6 | Numpad6 => ("6", None),
        Digit7 | Numpad7 => ("7", None),
        Digit8 | Numpad8 => ("8", None),
        Digit9 | Numpad9 => ("9", None),
        KeyA => ("A", None),
        KeyB => ("B", None),
        KeyC => ("C", None),
        KeyD => ("D", None),
        KeyE => ("E", None),
        KeyF => ("F", None),
        KeyG => ("G", None),
        KeyH => ("H", None),
        KeyI => ("I", None),
        KeyJ => ("J", None),
        KeyK => ("K", None),
        KeyL => ("L", None),
        KeyM => ("M", None),
        KeyN => ("N", None),
        KeyO => ("O", None),
        KeyP => ("P", None),
        KeyQ => ("Q", None),
        KeyR => ("R", None),
        KeyS => ("S", None),
        KeyT => ("T", None),
        KeyU => ("U", None),
        KeyV => ("V", None),
        KeyW => ("W", None),
        KeyX => ("X", None),
        KeyY => ("Y", None),
        KeyZ => ("Z", None),
        F1 => ("F1", None),
        F2 => ("F2", None),
        F3 => ("F3", None),
        F4 => ("F4", None),
        F5 => ("F5", None),
        F6 => ("F6", None),
        F7 => ("F7", None),
        F8 => ("F8", None),
        F9 => ("F9", None),
        F10 => ("F10", None),
        F11 => ("F11", None),
        F12 => ("F12", None),
        _ => return None,
    };
    Some((name.to_string(), special))
}
