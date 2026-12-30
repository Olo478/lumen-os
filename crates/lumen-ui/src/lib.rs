//! lumen-ui — крошечный фреймворк для отрисовки в Linux framebuffer.
//! Без X11/Wayland: только /dev/fb0, /dev/input/event* и собственный
//! программный рендерер.

pub mod fb;
pub mod font;
pub mod gfx;
pub mod input;

pub use fb::Framebuffer;
pub use font::Font;
pub use gfx::{Canvas, Rect};
pub use input::{Input, InputEvent};
