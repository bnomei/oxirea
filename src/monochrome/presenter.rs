//! Presents one-bit frames through a retained texture fitted to the window.

use crate::graphics::DynamicTexture;
use crate::{
    vec2, Camera, Canvas, Color, Filter, Frame, Graphics, GraphicsError, Palette, Rect, Scene,
    Sprite,
};

/// Nearest-neighbor mapping from game pixels to the physical output area.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PixelFit {
    /// Match the output width proportionally; center vertically, trimming overflow.
    #[default]
    Width,
    /// Center at one physical pixel per game pixel; clip anything outside the area.
    Native,
    /// Largest whole multiple that fits; shrink proportionally below 1×.
    Integer,
    /// Fit the whole frame proportionally, allowing fractional magnification.
    Contain,
    /// Fill proportionally and crop the excess equally from opposing edges.
    Cover,
    /// Fill both axes independently, allowing aspect distortion.
    Stretch,
}

/// Startup configuration shared by the drawing surface and its presenter.
///
/// # Examples
///
/// Create the display once in [`run`](crate::run). A 400 × 240 game fits at 2× in
/// 800 × 480 physical pixels, but at 1× in 799 × 480. Below 1×, [`PixelFit::Integer`]
/// shrinks the whole picture proportionally. Black fills the unused space.
///
/// ```no_run
/// use oxirea::{monochrome::*, prelude::*};
///
/// fn main() -> Result<(), RunError> {
///     run(Config::new("Radar", 800, 480).fullscreen(), |graphics| {
///         let mut mono = DisplayConfig {
///             size: Some([400, 240]),
///             fit: PixelFit::Integer,
///             edge_to_edge: false,
///         }.create();
///         // Zero bits display as black, one bits as green. The bitmap stays one-bit.
///         mono.palette = Some(graphics.create_palette(&[Color::BLACK, Color::hex(0x80ff93)])?);
///         Ok(move |frame: &mut Frame<'_>| {
///             mono.draw(frame, |display| {
///                 let screen = display.frame_mut();
///                 screen.clear(LcdColor::Black);
///                 screen.draw_ellipse(100, 20, 200, 200, 1, LcdColor::White);
///                 screen.draw_line(200, 120, 260, 40, 1, LcdColor::White);
///             }).expect("present radar");
///             Flow::Wait
///         })
///     })
/// }
/// ```
///
/// Use [`Monochrome::default()`] instead to follow the window in points. At 2×
/// display scale, each point then covers a 2 × 2 block of physical pixels.
#[derive(Clone, Copy, Debug)]
pub struct DisplayConfig {
    /// `None` follows the output dimensions in window points. `Some` locks game resolution.
    pub size: Option<[u32; 2]>,
    /// Mapping applied only to a fixed-resolution surface.
    pub fit: PixelFit,
    /// Draw under system insets instead of using the safe area.
    pub edge_to_edge: bool,
}

impl Default for DisplayConfig {
    fn default() -> Self {
        Self {
            size: None,
            fit: PixelFit::default(),
            edge_to_edge: true,
        }
    }
}

impl DisplayConfig {
    /// Prepares a display. Allocation waits until the window has a frame to draw.
    pub fn create(self) -> Monochrome {
        Monochrome {
            config: self,
            palette: None,
            surfaces: None,
        }
    }
}

/// A retained one-bit display. By default one bitmap cell covers one window point.
/// Keep it across calls to [`Self::draw`]. See [`DisplayConfig`] for a complete
/// fixed-resolution game loop and [`FramePresenter`] for an existing framebuffer.
///
/// # Examples
///
/// Keep a one-pixel border on all four edges, including after a resize. Read the
/// dimensions inside the callback because the bitmap follows the window.
///
/// ```no_run
/// use oxirea::{monochrome::*, prelude::*};
///
/// fn main() -> Result<(), RunError> {
///     run(Config::new("Border", 640, 360), |_| {
///         let mut mono = Monochrome::default();
///         Ok(move |frame: &mut Frame<'_>| {
///             mono.draw(frame, |display| {
///                 let b = display.frame_mut();
///                 let (w, h) = (b.width() as i32, b.height() as i32);
///                 b.draw_rect(0, 0, w, h, LcdColor::White);
///             }).expect("present border");
///             Flow::Wait
///         })
///     })
/// }
/// ```
#[derive(Default)]
pub struct Monochrome {
    config: DisplayConfig,
    /// Optional two-slot color table for black and white, applied only at presentation.
    pub palette: Option<Palette>,
    surfaces: Option<(super::Display, FramePresenter)>,
}

impl Monochrome {
    /// Calls `draw` on the retained display, then presents the screen's color plane.
    /// Pixels persist until the logical size changes, when the screen starts black.
    /// Offscreen contexts and drawing state survive. Fractional points round up to
    /// whole cells. If the selected output area is empty, the callback is skipped
    /// and the canvas starts black without resizing the display.
    ///
    /// Draw overlays on the returned canvas to keep them outside the display palette.
    ///
    /// # Errors
    /// Unsupported dimensions or initial allocation failure prevent the callback.
    /// Presentation errors afterward do not undo bitmap changes.
    pub fn draw<'a>(
        &mut self,
        frame: &'a mut Frame<'_>,
        draw: impl FnOnce(&mut super::Display),
    ) -> Result<Canvas<'a>, GraphicsError> {
        let area = if self.config.edge_to_edge {
            frame.screen.bounds()
        } else {
            frame.screen.safe_area
        };
        if area.size().min_element() <= 0. {
            return Ok(frame.graphics.window(Color::BLACK));
        }
        let size = self
            .config
            .size
            .unwrap_or_else(|| area.size().ceil().to_array().map(|n| n as u32));
        if self.surfaces.as_ref().is_none_or(|(_, p)| p.size != size) {
            let fit = if self.config.size.is_some() {
                self.config.fit
            } else {
                PixelFit::Stretch
            };
            let next = FramePresenter::new(frame.graphics, size, fit)?;
            let mut screen = super::Bitmap::new(size[0], size[1], super::LcdColor::Black);
            if let Some((display, presenter)) = &mut self.surfaces {
                std::mem::swap(&mut display.screen.state, &mut screen.state);
                display.screen = screen;
                std::mem::replace(presenter, next).destroy(frame.graphics);
            } else {
                self.surfaces = Some((
                    super::Display {
                        screen,
                        stack: Vec::new(),
                        mode: super::DrawMode::Copy,
                    },
                    next,
                ));
            }
        }
        let (display, presenter) = self.surfaces.as_mut().unwrap();
        presenter.palette = self.palette;
        draw(display);
        presenter.present_in(frame, display.frame().data(), area)
    }

    /// Releases the retained texture when removing a display before shutdown.
    pub fn destroy(self, graphics: &mut Graphics) {
        if let Some((_, presenter)) = self.surfaces {
            presenter.destroy(graphics);
        }
    }
}

/// Sampling settings for the presented image only. The default is an exact copy.
/// In order: mosaic the source, flip across its full width/height, zoom from the
/// top left, then translate and crop to the logical frame. Inversion affects only valid
/// source samples: uncovered pixels and the outer letterbox are always black.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PresentationTransform {
    /// Exchange white and black source pixels.
    pub inverted: bool,
    /// Mirror left to right.
    pub flip_x: bool,
    /// Mirror top to bottom.
    pub flip_y: bool,
    /// Integer magnification on both axes; zero is treated as one.
    pub zoom: u16,
    /// Translation in display pixels, positive right and down (before fitting to the window).
    pub offset: (i32, i32),
    /// Width and height of source blocks sampled at their top-left pixel, anchored
    /// at source (0, 0). A component of zero or one leaves that axis unpixelated.
    pub mosaic: (u16, u16),
}

impl Default for PresentationTransform {
    fn default() -> Self {
        Self {
            inverted: false,
            flip_x: false,
            flip_y: false,
            zoom: 1,
            offset: (0, 0),
            mosaic: (1, 1),
        }
    }
}

fn source_coordinate(
    dest: usize,
    size: usize,
    offset: i32,
    zoom: u16,
    flip: bool,
    block: u16,
) -> Option<usize> {
    let relative = usize::try_from(dest as i64 - i64::from(offset)).ok()?;
    let index = relative / usize::from(zoom.max(1));
    if index >= size {
        return None;
    }
    let index = if flip { size - 1 - index } else { index };
    Some(index - index % usize::from(block.max(1)))
}

/// Presents a fixed-size packed frame as one nearest-filtered sprite.
///
/// Keep the presenter across frames in the same graphics context. With the same
/// transform and encoding, unchanged visible bits need no upload. Edits upload
/// the first changed row through the last, or the whole frame when resampling.
/// Changing the transform or encoding requires a full update. Editing a bound
/// palette leaves the texture intact. Metal can decode packed rows directly at
/// native and integer scales. Shrinking below 1× or resampling the source uses
/// an expanded texture, allocated on first use and retained until destruction.
///
/// # Examples
///
/// The game draws into its own [`Display`](super::Display) on simulation ticks.
/// On every refresh, present that frame in the safe area and draw controls in
/// window points. Keep the presenter and display between refreshes.
///
/// ```
/// use oxirea::{monochrome::*, prelude::*};
///
/// fn refresh(frame: &mut Frame<'_>, presenter: &mut FramePresenter,
///            display: &Display, controls: &Scene) -> Result<(), GraphicsError> {
///     let screen = frame.screen;
///     let mut canvas = presenter.present_in(frame, display.frame().data(), screen.safe_area)?;
///     canvas.draw(controls, screen.camera());
///     Ok(())
/// }
///
/// let mut display = Display::new(400, 240);
/// // Each row has 50 visible bytes and 2 padding bytes. Set (399, 1) to white.
/// let stride = display.frame().row_bytes();
/// assert_eq!(stride, 52);
/// display.frame_mut().data_mut()[stride + 49] |= 1;
/// assert_eq!(display.frame().pixel(399, 1), LcdColor::White);
/// # #[cfg(feature = "testkit")]
/// # {
/// # let mut stage = oxirea::testkit::Stage::new(800., 480.).unwrap();
/// # let mut presenter = FramePresenter::new(stage.graphics(), [400, 240], PixelFit::Integer).unwrap();
/// # stage.frame(0., &mut |frame| {
/// #     refresh(frame, &mut presenter, &display, &Scene::new()).unwrap();
/// #     Flow::Wait
/// # });
/// # assert_eq!(stage.picture().unwrap().pixel(799, 3), Some(Color::WHITE));
/// # }
/// ```
///
/// Allocate with `FramePresenter::new(graphics, [400, 240], PixelFit::Integer)`
/// during startup. If you already own the packed rows, pass them directly in
/// place of `display.frame().data()`. No second bitmap is required.
pub struct FramePresenter {
    size: [u32; 2],
    fit: PixelFit,
    /// Editable sampling settings, applied on the next successful presentation.
    pub transform: PresentationTransform,
    previous_transform: PresentationTransform,
    /// Optional two-slot color table for zero and one bits, respectively. Borders stay black.
    pub palette: Option<Palette>,
    bound: Option<crate::Region>,
    texture: DynamicTexture,
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    decoder: Option<crate::Effect>,
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    expanded: Option<DynamicTexture>,
    scene: Scene,
    /// Scratch map from display columns to source columns. `None` marks a border.
    columns: Vec<Option<usize>>,
    /// Packed rows from the last successful upload, without whole padding bytes.
    previous: Vec<u8>,
}

impl FramePresenter {
    /// Allocates the display texture at `size = [width, height]` in game pixels.
    ///
    /// # Errors
    /// Returns an error for zero or unsupported dimensions or a failed allocation.
    pub fn new(
        graphics: &mut Graphics,
        size: [u32; 2],
        fit: PixelFit,
    ) -> Result<Self, GraphicsError> {
        let [width, height] = size;
        let texels = width;
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        let (texels, decoder) = if matches!(fit, PixelFit::Native | PixelFit::Integer) {
            // The expanded fallback must obey the same device limit as before.
            graphics.check_size(width, height)?;
            match graphics.load_effect("Packed LCD", crate::gpu::metal::PACKED_LCD) {
                Ok(effect) => (width.div_ceil(32), Some(effect)),
                Err(_) => (texels, None),
            }
        } else {
            (texels, None)
        };
        let texture = graphics.create_dynamic_texture(texels, height, Filter::Nearest)?;
        Ok(Self {
            size,
            fit,
            transform: PresentationTransform::default(),
            previous_transform: PresentationTransform::default(),
            palette: None,
            bound: None,
            texture,
            #[cfg(any(target_os = "macos", target_os = "ios"))]
            decoder,
            #[cfg(any(target_os = "macos", target_os = "ios"))]
            expanded: None,
            scene: Scene::new(),
            columns: Vec::new(),
            previous: Vec::with_capacity(width.div_ceil(8) as usize * height as usize),
        })
    }

    /// Clears to black and fits to the window bounds.
    /// Supply `height` rows of `width.div_ceil(32) * 4` bytes, MSB-first with one for
    /// white. Unused bits and padding bytes never affect the image.
    /// Draw overlays onto the returned canvas; starting another window discards this display.
    ///
    /// # Errors
    /// Returns an error for a wrong buffer size, invalid palette, failed allocation or upload.
    /// After an upload failure the next upload refreshes the entire frame.
    pub fn present<'a>(
        &mut self,
        frame: &'a mut Frame<'_>,
        bits: &[u8],
    ) -> Result<Canvas<'a>, GraphicsError> {
        self.present_in(frame, bits, frame.screen.bounds())
    }

    /// Clears the whole window to black, then fits the frame inside `area` in window points.
    /// The area is clipped to the window and rounded inward to whole physical pixels.
    /// If none fit, the canvas stays black. The packed rows required by [`Self::present`]
    /// are still validated and uploaded as needed.
    ///
    /// # Errors
    /// Returns the same errors as [`Self::present`].
    pub fn present_in<'a>(
        &mut self,
        frame: &'a mut Frame<'_>,
        bits: &[u8],
        area: Rect,
    ) -> Result<Canvas<'a>, GraphicsError> {
        let [width, height] = self.size.map(|n| n as usize);
        let stride = width.div_ceil(32) * 4;
        let visible = width.div_ceil(8);
        if bits.len() != stride * height {
            return Err(GraphicsError::PixelLength {
                expected: stride * height,
                actual: bits.len(),
            });
        }
        if let Some(palette) = self.palette {
            frame.graphics.check_display_palette(palette)?;
        }
        let t = self.transform;
        let upright = PresentationTransform {
            inverted: t.inverted,
            ..Default::default()
        };
        let scale = frame.screen.scale;
        let size = vec2(width as f32, height as f32);
        let viewport = area.intersection(&frame.screen.bounds()).map(|area| {
            let start = (area.origin() * scale).ceil();
            let available = (vec2(area.right(), area.bottom()) * scale).floor() - start;
            (start, available)
        });
        let texture = &mut self.texture;
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        let (texture, decoder) = {
            // Preserve hardware nearest-sampling at fractional texel boundaries.
            let shrink = self.fit == PixelFit::Integer
                && viewport.is_some_and(|(_, available)| available.cmplt(size).any());
            if self.decoder.is_some() && (t != upright || shrink) {
                let expanded = match &mut self.expanded {
                    Some(texture) => texture,
                    None => self.expanded.insert(frame.graphics.create_dynamic_texture(
                        self.size[0],
                        self.size[1],
                        Filter::Nearest,
                    )?),
                };
                (expanded, None)
            } else {
                (texture, self.decoder)
            }
        };
        let mut region = texture.region();
        region.original = self.palette.map(|id| (id, Filter::Nearest));
        if self.bound != Some(region) {
            self.scene.clear();
            let sprite = Sprite::new(region);
            #[cfg(any(target_os = "macos", target_os = "ios"))]
            let sprite = match decoder {
                Some(effect) => sprite
                    .with_size(size)
                    .with_effect(effect, [size.x, size.y, 0., 0.]),
                None => sprite,
            };
            self.scene.sprite(size * 0.5, sprite);
            // Dirty rows describe only the last texture and its pixel encoding.
            if self.bound.is_some_and(|old| {
                old.texture != region.texture || old.original.is_some() != region.original.is_some()
            }) {
                self.previous.clear();
            }
            self.bound = Some(region);
        }
        let mut changed = 0..height;
        if t == self.previous_transform && !self.previous.is_empty() {
            let last_mask = 0xffu8 << ((8 - width % 8) % 8);
            let differ = |(new, old): (&[u8], &[u8])| {
                new[..visible - 1] != old[..visible - 1]
                    || (new[visible - 1] ^ old[visible - 1]) & last_mask != 0
            };
            let mut rows = bits
                .chunks_exact(stride)
                .map(|row| &row[..visible])
                .zip(self.previous.chunks_exact(visible));
            let first = rows.position(differ);
            // rposition is relative to the rows left after consuming the first change.
            let more = rows.rposition(differ).map_or(0, |last| last + 1);
            changed = first.map_or(0..0, |first| first..first + 1 + more);
        }
        if !changed.is_empty() {
            let mut colors = if self.palette.is_some() {
                [[0, 255, 255, 0], [1, 255, 255, 0]]
            } else {
                [Color::BLACK.bytes(), Color::WHITE.bytes()]
            };
            if t.inverted {
                colors.swap(0, 1);
            }
            if t != upright {
                changed = 0..height;
            }
            // Leave the cache empty on failure so the next upload restores every row.
            let mut previous = std::mem::take(&mut self.previous);
            let columns = &mut self.columns;
            frame
                .graphics
                .write_dynamic_texture(texture, changed.clone(), |rgba| {
                    #[cfg(any(target_os = "macos", target_os = "ios"))]
                    if decoder.is_some() {
                        let rows = &bits[changed.start * stride..changed.end * stride];
                        if t.inverted {
                            for (out, byte) in rgba.iter_mut().zip(rows) {
                                *out = !byte;
                            }
                        } else {
                            rgba.copy_from_slice(rows);
                        }
                        return;
                    }
                    if t != upright {
                        columns.clear();
                        columns.extend((0..width).map(|x| {
                            source_coordinate(x, width, t.offset.0, t.zoom, t.flip_x, t.mosaic.0)
                        }));
                        let mut above = None;
                        for y in 0..height {
                            let source = source_coordinate(
                                y, height, t.offset.1, t.zoom, t.flip_y, t.mosaic.1,
                            );
                            let (done, out) = rgba.split_at_mut(y * width * 4);
                            let out = &mut out[..width * 4];
                            if above.replace(source) == Some(source) {
                                out.copy_from_slice(&done[(y - 1) * width * 4..]);
                                continue;
                            }
                            let row = source.map(|y| &bits[y * stride..][..visible]);
                            for (&x, pixel) in columns.iter().zip(out.chunks_exact_mut(4)) {
                                let color = row.zip(x).map_or(Color::BLACK.bytes(), |(row, x)| {
                                    let white = row[x / 8] & (0x80 >> (x % 8)) != 0;
                                    colors[usize::from(white)]
                                });
                                pixel.copy_from_slice(&color);
                            }
                        }
                        return;
                    }
                    // Each nibble expands to four RGBA or indexed texels.
                    let mut fours = [[0; 16]; 16];
                    for (bits, four) in fours.iter_mut().enumerate() {
                        for (i, pixel) in four.chunks_exact_mut(4).enumerate() {
                            pixel.copy_from_slice(&colors[(bits >> (3 - i)) & 1]);
                        }
                    }
                    let rows = bits[changed.start * stride..].chunks_exact(stride);
                    for (row, out) in rows.zip(rgba.chunks_exact_mut(width * 4)) {
                        let pixels =
                            |byte: u8| [byte >> 4, byte & 15].map(|bits| fours[usize::from(bits)]);
                        let mut eights = out.chunks_exact_mut(32);
                        for (&byte, eight) in row.iter().zip(&mut eights) {
                            eight.copy_from_slice(pixels(byte).as_flattened());
                        }
                        let rest = eights.into_remainder();
                        let last = pixels(row[visible - 1]);
                        rest.copy_from_slice(&last.as_flattened()[..rest.len()]);
                    }
                })?;
            self.previous_transform = t;
            previous.resize(visible * height, 0);
            for y in changed {
                previous[y * visible..][..visible].copy_from_slice(&bits[y * stride..][..visible]);
            }
            self.previous = previous;
        }
        let mut canvas = frame.graphics.window(Color::BLACK);
        if let Some((start, available)) = viewport {
            if available.min_element() > 0.0 {
                let ratios = available / size;
                let fit = ratios.min_element();
                let factor = match self.fit {
                    PixelFit::Width => crate::Vec2::splat(ratios.x),
                    PixelFit::Native => crate::Vec2::ONE,
                    PixelFit::Integer => {
                        crate::Vec2::splat(if fit >= 1. { fit.floor() } else { fit })
                    }
                    PixelFit::Contain => crate::Vec2::splat(fit),
                    PixelFit::Cover => crate::Vec2::splat(ratios.max_element()),
                    PixelFit::Stretch => ratios,
                };
                let mut extent = size * factor;
                if self.fit == PixelFit::Width {
                    extent.x = available.x;
                }
                let offset = ((available - extent) * 0.5).floor();
                let low = offset.max(crate::Vec2::ZERO);
                let high = (offset + extent).min(available);
                let world = Rect::from_origin_size((low - offset) / factor, (high - low) / factor);
                let viewport = Rect::from_origin_size((start + low) / scale, (high - low) / scale);
                canvas.draw(&self.scene, Camera::new(world, viewport));
            }
        }
        Ok(canvas)
    }

    /// Releases all display textures when removing a presenter before shutdown.
    pub fn destroy(self, graphics: &mut Graphics) {
        graphics.destroy_dynamic_texture(self.texture);
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        if let Some(texture) = self.expanded {
            graphics.destroy_dynamic_texture(texture);
        }
    }
}
