//! Immediate one-bit raster graphics with configurable display resolution and fitting.
//!
//! [`Monochrome::draw`] provides a [`Display`] at the window size in points unless
//! [`DisplayConfig::size`] fixes the resolution. Drawing changes the packed [`Bitmap`]
//! immediately. Reading its bytes never waits for GPU commands.
//!
//! Use [`FramePresenter`] directly if the game already produces a packed frame.
//! Presentation reads the color plane only. Masks control compositing between bitmaps.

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
pub struct Display {
    screen: Bitmap,
    stack: Vec<(Option<Bitmap>, DrawMode, DrawingState)>,
    mode: DrawMode,
}

impl Display {
    /// Creates a black drawing surface at the game's logical resolution.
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

    /// Selects an owned offscreen bitmap, or the screen for `None`. Inherit the current
    /// mode, offset, clip and stencil. Popping restores both targets' drawing settings.
    pub fn push_context(&mut self, mut bitmap: Option<Bitmap>) {
        let inherited = self.target().state.clone();
        let target = bitmap.as_mut().unwrap_or(&mut self.screen);
        let previous = std::mem::replace(&mut target.state, inherited);
        self.stack.push((bitmap, self.mode, previous));
    }

    /// Restores the previous target and mode. Returns the selected bitmap, if any.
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
