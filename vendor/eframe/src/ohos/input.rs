//! From ArkUI's input callbacks to egui's events.

use std::sync::atomic::{AtomicBool, Ordering};

use egui::{Event as E, Key, Modifiers, PointerButton, Pos2, TouchPhase, vec2};
use openharmony_ability::ime::KeyboardStatus;
use openharmony_ability::xcomponent::{
    Action, KeyCode, KeyEventData, MouseAction, MouseButton, MouseEventData, TouchEvent,
    TouchEventData,
};
use openharmony_ability::{AxisEventData, ImeEvent, InputEvent};

/// Whether the soft keyboard is up. While it is, its key presses are composed
/// by the IME and arrive as `insertText`; turning the raw key codes into text
/// here as well would insert the pinyin letters ahead of the commit.
static IME_ACTIVE: AtomicBool = AtomicBool::new(false);

/// Translates one device event into egui events, keeping the modifier and
/// pointer state the next ones rely on.
pub fn handle(
    events: &mut Vec<E>,
    modifiers: &mut Modifiers,
    pointer: &mut Option<Pos2>,
    input: &InputEvent,
    pixels_per_point: f32,
) {
    let ppp = pixels_per_point.max(0.1);
    match input {
        InputEvent::MouseEvent(m) => mouse(events, modifiers, pointer, m, ppp),
        InputEvent::TouchEvent(t) => touch(events, pointer, t, ppp),
        InputEvent::KeyEvent(k) => key(events, modifiers, k),
        InputEvent::AxisEvent(a) => axis(events, modifiers, pointer, a),
        InputEvent::ImeEvent(i) => ime(events, i),
        InputEvent::HoverEvent(false) => {
            *pointer = None;
            events.push(E::PointerGone);
        }
        InputEvent::HoverEvent(true) => {}
    }
}

fn modulate(modifiers: &mut Modifiers, bits: u64) {
    // ArkUI_ModifierKeyName: CTRL = 1 << 0, SHIFT = 1 << 1, ALT = 1 << 2.
    modifiers.ctrl = bits & 0b001 != 0;
    modifiers.shift = bits & 0b010 != 0;
    modifiers.alt = bits & 0b100 != 0;
    // egui's shortcut handling asks for the command key; on HarmonyOS that is
    // Control, as on Linux (so Ctrl+C reaches the copy path).
    modifiers.command = modifiers.ctrl;
}

fn mouse(
    events: &mut Vec<E>,
    modifiers: &mut Modifiers,
    pointer: &mut Option<Pos2>,
    m: &MouseEventData,
    ppp: f32,
) {
    // A mouse event carries the modifier state as a snapshot, but zero means
    // either "nothing held" or "the device did not say", and clearing on the
    // second would drop a Ctrl the keyboard reported. Key events remain the
    // authority for nothing being held: their key-up clears it.
    if m.modifiers != 0 {
        modulate(modifiers, m.modifiers);
    }
    // The device reports the surface's pixels; egui works in points.
    let pos = Pos2::new(m.x / ppp, m.y / ppp);
    *pointer = Some(pos);
    events.push(E::PointerMoved(pos));
    let button = match m.button {
        MouseButton::LeftButton => PointerButton::Primary,
        MouseButton::RightButton => PointerButton::Secondary,
        MouseButton::MiddleButton => PointerButton::Middle,
        _ => return,
    };
    match m.action {
        MouseAction::Press => events.push(E::PointerButton {
            pos,
            button,
            pressed: true,
            modifiers: *modifiers,
        }),
        MouseAction::Release => events.push(E::PointerButton {
            pos,
            button,
            pressed: false,
            modifiers: *modifiers,
        }),
        _ => {}
    }
}

fn touch(events: &mut Vec<E>, pointer: &mut Option<Pos2>, t: &TouchEventData, ppp: f32) {
    let pos = Pos2::new(t.x / ppp, t.y / ppp);
    *pointer = Some(pos);
    match t.event_type {
        TouchEvent::Down => {
            events.push(E::PointerMoved(pos));
            events.push(E::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::default(),
            });
        }
        TouchEvent::Move => events.push(E::PointerMoved(pos)),
        TouchEvent::Up => {
            events.push(E::PointerMoved(pos));
            events.push(E::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::default(),
            });
        }
        TouchEvent::Cancel => {
            *pointer = None;
            events.push(E::PointerGone);
        }
        TouchEvent::Unknown => {}
    }
    // Every point of a multi-touch gesture, for pinch and two-finger scroll.
    if t.touch_points.len() > 1 {
        let phase = match t.event_type {
            TouchEvent::Down => TouchPhase::Start,
            TouchEvent::Move => TouchPhase::Move,
            TouchEvent::Up => TouchPhase::End,
            TouchEvent::Cancel => TouchPhase::Cancel,
            TouchEvent::Unknown => return,
        };
        for p in &t.touch_points {
            events.push(E::Touch {
                device_id: egui::TouchDeviceId(0),
                id: egui::TouchId(p.id as u64),
                phase,
                pos: Pos2::new(p.x / ppp, p.y / ppp),
                force: Some(p.force),
            });
        }
    }
}

fn axis(
    events: &mut Vec<E>,
    modifiers: &mut Modifiers,
    pointer: &mut Option<Pos2>,
    a: &AxisEventData,
) {
    modulate(
        modifiers,
        (a.modifiers.control as u64)
            | ((a.modifiers.shift as u64) << 1)
            | ((a.modifiers.alt as u64) << 2),
    );
    let pos = Pos2::new(a.x, a.y);
    *pointer = Some(pos);
    // The device reports the finger's travel; egui wants the content's, so the
    // sign is the opposite (wheel and trackpad alike).
    events.push(E::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: vec2(-(a.scroll_horizontal as f32), -(a.scroll_vertical as f32)),
        phase: TouchPhase::Move,
        modifiers: *modifiers,
    });
}

fn key(events: &mut Vec<E>, modifiers: &mut Modifiers, k: &KeyEventData) {
    let pressed = matches!(k.action, Action::Down);
    let Some(egui_key) = key_of(k.code) else {
        return;
    };
    // egui takes the modifier state only from `ModifiersChanged`; a key event
    // carries it but does not update it. Without this, Ctrl+click never sees
    // the command key and every `i.modifiers.command` test fails.
    let was = *modifiers;
    match egui_key {
        Key::ControlLeft | Key::ControlRight => {
            modifiers.ctrl = pressed;
            modifiers.command = pressed;
        }
        Key::ShiftLeft | Key::ShiftRight => modifiers.shift = pressed,
        Key::AltLeft | Key::AltRight => modifiers.alt = pressed,
        Key::SuperLeft | Key::SuperRight => modifiers.command = pressed,
        _ => {}
    }
    if *modifiers != was {
        events.push(E::ModifiersChanged(*modifiers));
    }
    events.push(E::Key {
        key: egui_key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: *modifiers,
    });
    if pressed {
        // The clipboard belongs to the integration: egui only reports the
        // shortcut, so the text is read here and handed over as a paste.
        if modifiers.command && egui_key == Key::V {
            let text = openharmony_ability::read_content().plain_text;
            if !text.is_empty() {
                events.push(E::Paste(text));
            }
        }
        // Copy and cut are reported as commands, the way the desktop back ends
        // do it: the editor answers with `OutputCommand::CopyText`, which the
        // integration writes to the system clipboard.
        if modifiers.command && egui_key == Key::C {
            events.push(E::Copy);
        }
        if modifiers.command && egui_key == Key::X {
            events.push(E::Cut);
        }
        // With the soft keyboard up the IME owns the characters: it sends the
        // composed result through insertText, so the key codes must not turn
        // into text as well.
        if !IME_ACTIVE.load(Ordering::Relaxed) {
            if let Some(text) = text_of(k.code, *modifiers) {
                events.push(E::Text(text.to_string()));
            }
        }
    }
}

fn ime(events: &mut Vec<E>, i: &ImeEvent) {
    log::info!("[apex-ohos] IME event: {i:?}");
    match i {
        // The editor distinguishes composed text from a plain keystroke:
        // Commit replaces the marked text, Text would insert on top of it.
        ImeEvent::TextInputEvent(data) => {
            events.push(E::Ime(egui::ImeEvent::Commit(data.text.clone())))
        }
        ImeEvent::PreviewEvent { text, active } => events.push(E::Ime(egui::ImeEvent::Preedit {
            text: text.clone(),
            active_range_chars: active.map(|(start, end)| start..end),
        })),
        ImeEvent::BackspaceEvent(n) => {
            for _ in 0..(*n).max(1) {
                events.push(E::Key {
                    key: Key::Backspace,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::default(),
                });
            }
        }
        ImeEvent::DeleteRightEvent(n) => {
            for _ in 0..(*n).max(1) {
                events.push(E::Key {
                    key: Key::Delete,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::default(),
                });
            }
        }
        ImeEvent::EnterEvent(_) => {
            events.push(E::Key {
                key: Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::default(),
            });
        }
        ImeEvent::ImeStatusEvent(status) => match status {
            KeyboardStatus::Show => {
                log::info!("[apex-ohos] the soft keyboard is up: key codes stay text-free");
                IME_ACTIVE.store(true, Ordering::Relaxed);
            }
            KeyboardStatus::Hide => {
                log::info!("[apex-ohos] the soft keyboard is gone: key codes become text again");
                IME_ACTIVE.store(false, Ordering::Relaxed);
            }
            KeyboardStatus::None => {}
        },
    }
}

fn key_of(code: KeyCode) -> Option<Key> {
    Some(match code {
        KeyCode::A => Key::A,
        KeyCode::B => Key::B,
        KeyCode::C => Key::C,
        KeyCode::D => Key::D,
        KeyCode::E => Key::E,
        KeyCode::F => Key::F,
        KeyCode::G => Key::G,
        KeyCode::H => Key::H,
        KeyCode::I => Key::I,
        KeyCode::J => Key::J,
        KeyCode::K => Key::K,
        KeyCode::L => Key::L,
        KeyCode::M => Key::M,
        KeyCode::N => Key::N,
        KeyCode::O => Key::O,
        KeyCode::P => Key::P,
        KeyCode::Q => Key::Q,
        KeyCode::R => Key::R,
        KeyCode::S => Key::S,
        KeyCode::T => Key::T,
        KeyCode::U => Key::U,
        KeyCode::V => Key::V,
        KeyCode::W => Key::W,
        KeyCode::X => Key::X,
        KeyCode::Y => Key::Y,
        KeyCode::Z => Key::Z,
        KeyCode::Key0 => Key::Num0,
        KeyCode::Key1 => Key::Num1,
        KeyCode::Key2 => Key::Num2,
        KeyCode::Key3 => Key::Num3,
        KeyCode::Key4 => Key::Num4,
        KeyCode::Key5 => Key::Num5,
        KeyCode::Key6 => Key::Num6,
        KeyCode::Key7 => Key::Num7,
        KeyCode::Key8 => Key::Num8,
        KeyCode::Key9 => Key::Num9,
        KeyCode::Numpad0 => Key::Num0,
        KeyCode::Numpad1 => Key::Num1,
        KeyCode::Numpad2 => Key::Num2,
        KeyCode::Numpad3 => Key::Num3,
        KeyCode::Numpad4 => Key::Num4,
        KeyCode::Numpad5 => Key::Num5,
        KeyCode::Numpad6 => Key::Num6,
        KeyCode::Numpad7 => Key::Num7,
        KeyCode::Numpad8 => Key::Num8,
        KeyCode::Numpad9 => Key::Num9,
        KeyCode::NumpadAdd => Key::Plus,
        KeyCode::NumpadSubtract => Key::Minus,
        KeyCode::NumpadDivide => Key::Slash,
        KeyCode::NumpadDot => Key::Period,
        KeyCode::NumpadEnter => Key::Enter,
        KeyCode::Space => Key::Space,
        KeyCode::Enter => Key::Enter,
        KeyCode::Tab => Key::Tab,
        KeyCode::Escape => Key::Escape,
        KeyCode::Del => Key::Backspace,
        KeyCode::ForwardDel => Key::Delete,
        KeyCode::Insert => Key::Insert,
        KeyCode::MoveHome => Key::Home,
        KeyCode::MoveEnd => Key::End,
        KeyCode::PageUp => Key::PageUp,
        KeyCode::PageDown => Key::PageDown,
        KeyCode::DpadUp => Key::ArrowUp,
        KeyCode::DpadDown => Key::ArrowDown,
        KeyCode::DpadLeft => Key::ArrowLeft,
        KeyCode::DpadRight => Key::ArrowRight,
        KeyCode::CtrlLeft => Key::ControlLeft,
        KeyCode::CtrlRight => Key::ControlRight,
        KeyCode::ShiftLeft => Key::ShiftLeft,
        KeyCode::ShiftRight => Key::ShiftRight,
        KeyCode::AltLeft => Key::AltLeft,
        KeyCode::AltRight => Key::AltRight,
        KeyCode::MetaLeft => Key::SuperLeft,
        KeyCode::MetaRight => Key::SuperRight,
        KeyCode::F1 => Key::F1,
        KeyCode::F2 => Key::F2,
        KeyCode::F3 => Key::F3,
        KeyCode::F4 => Key::F4,
        KeyCode::F5 => Key::F5,
        KeyCode::F6 => Key::F6,
        KeyCode::F7 => Key::F7,
        KeyCode::F8 => Key::F8,
        KeyCode::F9 => Key::F9,
        KeyCode::F10 => Key::F10,
        KeyCode::F11 => Key::F11,
        KeyCode::F12 => Key::F12,
        KeyCode::Minus => Key::Minus,
        KeyCode::Equals => Key::Equals,
        KeyCode::LeftBracket => Key::OpenBracket,
        KeyCode::RightBracket => Key::CloseBracket,
        KeyCode::Backslash => Key::Backslash,
        KeyCode::Semicolon => Key::Semicolon,
        KeyCode::Apostrophe => Key::Quote,
        KeyCode::Comma => Key::Comma,
        KeyCode::Period => Key::Period,
        KeyCode::Slash => Key::Slash,
        KeyCode::Grave => Key::Backtick,
        _ => return None,
    })
}

/// The character a key types, for keyboards that report no text of their own.
fn text_of(code: KeyCode, modifiers: Modifiers) -> Option<char> {
    let (plain, shifted) = match code {
        KeyCode::A => ('a', 'A'),
        KeyCode::B => ('b', 'B'),
        KeyCode::C => ('c', 'C'),
        KeyCode::D => ('d', 'D'),
        KeyCode::E => ('e', 'E'),
        KeyCode::F => ('f', 'F'),
        KeyCode::G => ('g', 'G'),
        KeyCode::H => ('h', 'H'),
        KeyCode::I => ('i', 'I'),
        KeyCode::J => ('j', 'J'),
        KeyCode::K => ('k', 'K'),
        KeyCode::L => ('l', 'L'),
        KeyCode::M => ('m', 'M'),
        KeyCode::N => ('n', 'N'),
        KeyCode::O => ('o', 'O'),
        KeyCode::P => ('p', 'P'),
        KeyCode::Q => ('q', 'Q'),
        KeyCode::R => ('r', 'R'),
        KeyCode::S => ('s', 'S'),
        KeyCode::T => ('t', 'T'),
        KeyCode::U => ('u', 'U'),
        KeyCode::V => ('v', 'V'),
        KeyCode::W => ('w', 'W'),
        KeyCode::X => ('x', 'X'),
        KeyCode::Y => ('y', 'Y'),
        KeyCode::Z => ('z', 'Z'),
        KeyCode::Key0 => ('0', ')'),
        KeyCode::Key1 => ('1', '!'),
        KeyCode::Key2 => ('2', '@'),
        KeyCode::Key3 => ('3', '#'),
        KeyCode::Key4 => ('4', '$'),
        KeyCode::Key5 => ('5', '%'),
        KeyCode::Key6 => ('6', '^'),
        KeyCode::Key7 => ('7', '&'),
        KeyCode::Key8 => ('8', '*'),
        KeyCode::Key9 => ('9', '('),
        KeyCode::Space => (' ', ' '),
        KeyCode::Minus => ('-', '_'),
        KeyCode::Equals => ('=', '+'),
        KeyCode::LeftBracket => ('[', '{'),
        KeyCode::RightBracket => (']', '}'),
        KeyCode::Backslash => ('\\', '|'),
        KeyCode::Semicolon => (';', ':'),
        KeyCode::Apostrophe => ('\'', '"'),
        KeyCode::Comma => (',', '<'),
        KeyCode::Period => ('.', '>'),
        KeyCode::Slash => ('/', '?'),
        KeyCode::Grave => ('\u{60}', '~'),
        _ => return None,
    };
    // A shortcut (Ctrl or Alt held) types nothing.
    if modifiers.ctrl || modifiers.alt || modifiers.command {
        return None;
    }
    Some(if modifiers.shift { shifted } else { plain })
}
