//! An iced widget that draws a [`WebView`](crate::WebView)'s latest frame and turns
//! mouse, keyboard and IME input into [`InputEvent`]s.

use std::time::{Duration, Instant};

use cosmic::iced::advanced::layout::{self, Layout};
use cosmic::iced::advanced::widget::{Tree, Widget, tree};
use cosmic::iced::advanced::{Clipboard, Shell, input_method, renderer};
use iced_wgpu::primitive::Renderer as _;
use cosmic::iced::{
    Element, Event, Length, Point, Rectangle, Size, keyboard, mouse, window,
};

use crate::clipboard::{self, ClipboardData};
use crate::input::{self, InputEvent, MouseButton};
use crate::surface::Surface;

const DOUBLE_CLICK: Duration = Duration::from_millis(400);
/// Pixels per wheel "line", as in cefclient on Linux.
const LINE_PIXELS: f32 = 40.0;

pub struct WebViewWidget<'a, Message> {
    surface: Option<Surface>,
    cursor: mouse::Interaction,
    ime_caret: Option<Rectangle>,
    on_input: Box<dyn Fn(InputEvent) -> Message + 'a>,
}

/// Draws a view's [`Surface`] filling the available space (nothing if `None`).
/// `cursor` and `ime_caret` come from [`WebView::cursor`](crate::WebView::cursor) and
/// [`WebView::ime_caret`](crate::WebView::ime_caret).
pub fn web_view<'a, Message>(
    surface: Option<&Surface>,
    cursor: mouse::Interaction,
    ime_caret: Option<Rectangle>,
    on_input: impl Fn(InputEvent) -> Message + 'a,
) -> WebViewWidget<'a, Message> {
    WebViewWidget { surface: surface.cloned(), cursor, ime_caret, on_input: Box::new(on_input) }
}

#[derive(Default)]
struct State {
    focused: bool,
    hovered: bool,
    /// Last size reported with `InputEvent::Resized`.
    size: Option<(u32, u32)>,
    /// Mouse-button flags currently held.
    buttons: u32,
    modifiers: keyboard::Modifiers,
    last_click: Option<(Instant, Point, MouseButton, i32)>,
    ime_open: bool,
}

impl<'a, Message> WebViewWidget<'a, Message> {
    fn modifiers(&self, state: &State) -> u32 {
        input::modifier_flags(state.modifiers) | state.buttons
    }
}

fn local(bounds: Rectangle, p: Point) -> (i32, i32) {
    ((p.x - bounds.x).round() as i32, (p.y - bounds.y).round() as i32)
}

fn button(b: mouse::Button) -> Option<MouseButton> {
    Some(match b {
        mouse::Button::Left => MouseButton::Left,
        mouse::Button::Middle => MouseButton::Middle,
        mouse::Button::Right => MouseButton::Right,
        mouse::Button::Back => MouseButton::Back,
        mouse::Button::Forward => MouseButton::Forward,
        mouse::Button::Other(_) => return None,
    })
}

impl<'a, Message> Widget<Message, cosmic::Theme, cosmic::Renderer> for WebViewWidget<'a, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(&mut self, _tree: &mut Tree, _renderer: &cosmic::Renderer, limits: &layout::Limits) -> layout::Node {
        layout::Node::new(limits.max())
    }

    fn draw(
        &self,
        _tree: &Tree,
        renderer: &mut cosmic::Renderer,
        _theme: &cosmic::Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        _viewport: &Rectangle,
    ) {
        if let Some(surface) = &self.surface {
            renderer.draw_primitive(layout.bounds(), surface.primitive());
        }
    }

    fn mouse_interaction(
        &self,
        _tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &cosmic::Renderer,
    ) -> mouse::Interaction {
        if cursor.is_over(layout.bounds()) { self.cursor } else { mouse::Interaction::None }
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _renderer: &cosmic::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        _viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<State>();
        let bounds = layout.bounds();
        let publish = |shell: &mut Shell<'_, Message>, e| shell.publish((self.on_input)(e));

        match event {
            Event::Window(window::Event::RedrawRequested(_)) => {
                let size = (bounds.width.round() as u32, bounds.height.round() as u32);
                if state.size != Some(size) && size.0 > 0 && size.1 > 0 {
                    state.size = Some(size);
                    publish(shell, InputEvent::Resized { width: size.0, height: size.1 });
                }
                if state.focused {
                    let caret = self.ime_caret.unwrap_or(Rectangle::new(Point::ORIGIN, Size::new(1.0, 16.0)));
                    shell.request_input_method(&input_method::InputMethod::<String>::Enabled {
                        cursor: Rectangle { x: caret.x + bounds.x, y: caret.y + bounds.y, ..caret },
                        purpose: input_method::Purpose::Normal,
                        preedit: None,
                    });
                }
            }
            Event::Window(window::Event::Unfocused) => {
                state.modifiers = keyboard::Modifiers::empty();
            }

            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                let over = cursor.position_over(bounds);
                if let Some(p) = over.or_else(|| (state.buttons != 0).then(|| cursor.position()).flatten()) {
                    let (x, y) = local(bounds, p);
                    state.hovered = over.is_some();
                    let modifiers = self.modifiers(state);
                    publish(shell, InputEvent::MouseMove { x, y, modifiers });
                } else if state.hovered {
                    state.hovered = false;
                    let modifiers = self.modifiers(state);
                    publish(shell, InputEvent::MouseLeave { modifiers });
                }
            }
            Event::Mouse(mouse::Event::CursorLeft) if state.hovered && state.buttons == 0 => {
                state.hovered = false;
                let modifiers = self.modifiers(state);
                publish(shell, InputEvent::MouseLeave { modifiers });
            }
            Event::Mouse(mouse::Event::ButtonPressed(b)) => {
                let Some(p) = cursor.position_over(bounds) else {
                    if state.focused {
                        state.focused = false;
                        publish(shell, InputEvent::Focus(false));
                    }
                    return;
                };
                let Some(b) = button(*b) else { return };
                if !state.focused {
                    state.focused = true;
                    publish(shell, InputEvent::Focus(true));
                }
                let now = Instant::now();
                let click_count = match state.last_click {
                    Some((t, at, lb, n))
                        if lb == b && now - t < DOUBLE_CLICK && at.distance(p) < 5.0 =>
                    {
                        (n % 3) + 1
                    }
                    _ => 1,
                };
                state.last_click = Some((now, p, b, click_count));
                state.buttons |= b.flag();
                let (x, y) = local(bounds, p);
                let modifiers = self.modifiers(state);
                publish(shell, InputEvent::MouseButton { button: b, pressed: true, x, y, click_count, modifiers });
                shell.capture_event();
            }
            Event::Mouse(mouse::Event::ButtonReleased(b)) => {
                let Some(b) = button(*b) else { return };
                let held = state.buttons & b.flag() != 0;
                if !held && cursor.position_over(bounds).is_none() {
                    return;
                }
                let modifiers = self.modifiers(state);
                state.buttons &= !b.flag();
                let Some(p) = cursor.position() else { return };
                let (x, y) = local(bounds, p);
                let click_count = state.last_click.map_or(1, |c| c.3);
                publish(shell, InputEvent::MouseButton { button: b, pressed: false, x, y, click_count, modifiers });
                shell.capture_event();
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) => {
                let Some(p) = cursor.position_over(bounds) else { return };
                let (dx, dy) = match *delta {
                    mouse::ScrollDelta::Lines { x, y } => (x * LINE_PIXELS, y * LINE_PIXELS),
                    mouse::ScrollDelta::Pixels { x, y } => (x, y),
                };
                let (x, y) = local(bounds, p);
                let modifiers = self.modifiers(state);
                publish(shell, InputEvent::Wheel { dx: dx.round() as i32, dy: dy.round() as i32, x, y, modifiers });
                shell.capture_event();
            }

            Event::Keyboard(keyboard::Event::ModifiersChanged(m)) => state.modifiers = *m,
            Event::Keyboard(key) if state.focused => {
                if let Some(k) = input::key_input(key, state.buttons) {
                    if clipboard::is_paste(&k) {
                        let data = ClipboardData::read(clipboard);
                        publish(shell, InputEvent::Paste { key: k, data });
                    } else {
                        publish(shell, InputEvent::Key(k));
                    }
                    shell.capture_event();
                }
            }

            Event::InputMethod(ime) if state.focused => match ime {
                input_method::Event::Opened => state.ime_open = true,
                input_method::Event::Closed => state.ime_open = false,
                input_method::Event::Preedit(text, cursor) => {
                    publish(shell, InputEvent::ImePreedit { text: text.clone(), cursor: cursor.clone() });
                    shell.capture_event();
                }
                input_method::Event::Commit(text) => {
                    publish(shell, InputEvent::ImeCommit(text.clone()));
                    shell.capture_event();
                }
            },
            _ => {}
        }
    }
}

impl<'a, Message: 'a> From<WebViewWidget<'a, Message>> for Element<'a, Message, cosmic::Theme, cosmic::Renderer> {
    fn from(w: WebViewWidget<'a, Message>) -> Self {
        Element::new(w)
    }
}
