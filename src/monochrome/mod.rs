//! Immediate one-bit raster graphics with configurable display resolution and fitting.
//!
//! [`Monochrome::draw`] provides a [`Display`] at the window size in points unless
//! [`DisplayConfig::size`] fixes the resolution. Drawing changes the packed [`Bitmap`]
//! immediately. Reading its bytes never waits for GPU commands.
//!
//! - Keep a [`Monochrome`] to draw once per window callback. Use [`DisplayConfig`]
//!   for a fixed game surface with a choice of six [scaling policies](PixelFit).
//! - Keep a [`Display`] and a [`FramePresenter`] separately when the window can
//!   refresh between game ticks. Present the same bytes again without advancing the game.
//! - For an existing packed buffer, use just the presenter. It reads the color
//!   plane only. Masks control compositing between bitmaps.
//!
//! # Draw once, read the result immediately
//!
//! Shape methods take explicit [`LcdColor`] ink. Bitmap and [font](BitmapFont) draws
//! on a display use its current [`DrawMode`]. On an opaque background, drawing
//! a cursor twice with XOR restores the terrain without saving the pixels underneath.
//!
//! ```
//! use oxirea::monochrome::{Display, LcdColor};
//!
//! let mut display = Display::new(400, 240);
//! let screen = display.frame_mut();
//! screen.draw_line(0, 12, 399, 12, 1, LcdColor::White);
//! screen.draw_rect(8, 8, 9, 9, LcdColor::Xor);
//! assert_eq!(screen.pixel(8, 12), LcdColor::Black);
//! assert_eq!(screen.pixel(8, 13), LcdColor::White);
//! screen.draw_rect(8, 8, 9, 9, LcdColor::Xor);
//! assert_eq!(screen.pixel(8, 12), LcdColor::White);
//! assert_eq!(screen.pixel(8, 13), LcdColor::Black);
//! ```
//!
//! Import [masked art](Bitmap::from_planes) once. For larger layouts, draw a
//! [tile map](Bitmap::draw_tile_grid) or a [stretchable panel](Bitmap::draw_nine_slice).
//! Clips, draw offsets and stencils belong to the current drawing target.

mod assets;
mod blits;
mod layout;
mod presenter;
mod raster;
mod state;

pub use assets::*;
pub use blits::*;
pub use layout::TileGrid;
pub use presenter::*;
pub use raster::*;
use state::DrawingState;

/// An ordered drawing session. The display is always available, even when a bitmap
/// is selected for drawing. The game owns the bitmap again when it pops the context.
///
/// # Examples
///
/// Build a transparent stamp offscreen, then draw it twice. [`Self::target`] follows
/// the context stack. [`Self::frame_mut`] always writes to the screen.
///
/// ```
/// use oxirea::monochrome::{Bitmap, BitmapFlip, Display, LcdColor};
///
/// let mut display = Display::new(12, 5);
/// display.push_context(Some(Bitmap::new(5, 5, LcdColor::Clear)));
/// display.target().draw_rect(0, 0, 5, 5, LcdColor::White);
/// display.frame_mut().set_pixel(2, 2, LcdColor::White);
/// let stamp = display.pop_context().unwrap();
/// for x in [0, 7] {
///     display.draw_bitmap(&stamp, x, 0, BitmapFlip::None);
/// }
/// assert_eq!(display.frame().pixel(2, 2), LcdColor::White);
/// assert_eq!(display.frame().pixel(9, 2), LcdColor::Black);
/// ```
pub struct Display {
    screen: Bitmap,
    stack: Vec<(Option<Bitmap>, DrawMode, DrawingState)>,
    mode: DrawMode,
}

impl Display {
    /// Creates a black drawing surface at the game's logical resolution.
    /// The initial mode is [`DrawMode::Copy`]. The same size limits and panics
    /// apply as for [`Bitmap::new`].
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            screen: Bitmap::new(width, height, LcdColor::Black),
            stack: Vec::new(),
            mode: DrawMode::Copy,
        }
    }
}

impl Display {
    /// The live screen, independent of the selected drawing target.
    pub fn frame(&self) -> &Bitmap {
        &self.screen
    }

    /// Direct writes are visible to the next drawing operation without an upload or flush.
    pub fn frame_mut(&mut self) -> &mut Bitmap {
        &mut self.screen
    }

    /// Receives the next immediate shape, bitmap or text operation.
    pub fn target(&mut self) -> &mut Bitmap {
        self.stack
            .last_mut()
            .and_then(|(bitmap, _, _)| bitmap.as_mut())
            .unwrap_or(&mut self.screen)
    }

    /// Selects an owned offscreen bitmap, or the screen for `None`. The selected
    /// target inherits the current mode, offset, clip and stencil until popped.
    pub fn push_context(&mut self, mut bitmap: Option<Bitmap>) {
        let inherited = self.target().state.clone();
        let target = bitmap.as_mut().unwrap_or(&mut self.screen);
        let previous = std::mem::replace(&mut target.state, inherited);
        self.stack.push((bitmap, self.mode, previous));
    }

    /// Restores the previous target and mode without undoing pixel writes.
    /// Returns the offscreen bitmap with its original drawing settings, or `None`
    /// for a screen context or an empty stack. An empty stack is unchanged.
    pub fn pop_context(&mut self) -> Option<Bitmap> {
        let (mut bitmap, mode, previous) = self.stack.pop()?;
        bitmap.as_mut().unwrap_or(&mut self.screen).state = previous;
        self.mode = mode;
        bitmap
    }

    /// The active mode for bitmap and bitmap-font draws. Shape ink is explicit.
    pub fn draw_mode(&self) -> DrawMode {
        self.mode
    }

    /// Changes the active bitmap mode and returns the previous one for scoped overrides.
    pub fn set_draw_mode(&mut self, mode: DrawMode) -> DrawMode {
        std::mem::replace(&mut self.mode, mode)
    }

    /// Draws a bitmap onto the current target with the active mode.
    pub fn draw_bitmap(&mut self, src: &Bitmap, x: i32, y: i32, flip: BitmapFlip) {
        let mode = self.mode;
        self.target().draw_bitmap(src, x, y, flip, mode);
    }

    /// Draws bitmap glyphs onto the current target and returns the widest line's advance.
    pub fn draw_text(&mut self, font: &BitmapFont, text: &str, x: i32, y: i32) -> i32 {
        let mode = self.mode;
        font.draw(self.target(), text, x, y, mode)
    }
}
