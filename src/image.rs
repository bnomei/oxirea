//! CPU-side RGBA images and their PNG encoding.

use crate::Color;
use glam::Vec2;
use std::fmt;

/// A CPU copy of tightly packed, straight-alpha RGBA pixels, top row first.
///
/// [`AtlasBuilder::add`](crate::AtlasBuilder::add) copies the pixels. Later edits
/// affect only this image. For a sprite that changes in place, upload [`Self::pixels`]
/// with [`Graphics::update_dynamic_texture`](crate::Graphics::update_dynamic_texture).
#[derive(Clone, Eq, PartialEq)]
pub struct Image {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

/// Invalid image construction or PNG data.
#[non_exhaustive]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ImageError {
    /// An image needs at least one pixel in each direction.
    Empty,
    /// The byte count does not match `width * height * 4`.
    PixelCount {
        /// Bytes the dimensions require.
        expected: usize,
        /// Bytes supplied.
        actual: usize,
    },
    /// The PNG data could not be read or written.
    Png {
        /// Reason reported by the PNG codec.
        detail: String,
    },
}

impl Image {
    /// Creates an image filled with one color.
    ///
    /// # Errors
    ///
    /// Returns [`ImageError::Empty`] when either dimension is zero.
    pub fn filled(width: u32, height: u32, color: Color) -> Result<Self, ImageError> {
        let count = byte_count(width, height)? / 4;
        let Color { r, g, b, a } = color;
        Self::from_rgba8(width, height, [r, g, b, a].repeat(count))
    }

    /// Computes every pixel from its center, in pixels from the top left.
    ///
    /// Needs no window, so a worker thread can paint art while the game already runs.
    ///
    /// # Errors
    ///
    /// Returns [`ImageError::Empty`] when either dimension is zero.
    ///
    /// # Examples
    ///
    /// ```
    /// use oxirea::prelude::*;
    ///
    /// // A ball lit from the upper left, with a soft rim.
    /// let ball = Image::painted(32, 32, |at| {
    ///     let from_middle = at - 16.0;
    ///     let shade = 0.5 + from_middle.dot(vec2(0.02, 0.03));
    ///     let color = Color::hex(0x9CC4FF).mix(Color::hex(0x1B3A7A), shade);
    ///     color.faded(16.0 - from_middle.length())
    /// })?;
    /// assert_eq!(ball.pixel(0, 0).map(|corner| corner.a), Some(0));
    /// # Ok::<(), oxirea::ImageError>(())
    /// ```
    pub fn painted(
        width: u32,
        height: u32,
        mut paint: impl FnMut(Vec2) -> Color,
    ) -> Result<Self, ImageError> {
        let mut pixels = vec![0; byte_count(width, height)?];
        for (y, row) in (0..height).zip(pixels.chunks_exact_mut(width as usize * 4)) {
            for (x, pixel) in (0..width).zip(row.chunks_exact_mut(4)) {
                let Color { r, g, b, a } = paint(Vec2::new(x as f32 + 0.5, y as f32 + 0.5));
                pixel.copy_from_slice(&[r, g, b, a]);
            }
        }
        Self::from_rgba8(width, height, pixels)
    }

    /// Takes ownership of tightly packed RGBA bytes, top row first.
    ///
    /// # Errors
    ///
    /// Returns an error for a zero dimension or a byte count that does not match.
    pub fn from_rgba8(width: u32, height: u32, pixels: Vec<u8>) -> Result<Self, ImageError> {
        let expected = byte_count(width, height)?;
        if pixels.len() != expected {
            return Err(ImageError::PixelCount {
                expected,
                actual: pixels.len(),
            });
        }
        Ok(Self {
            width,
            height,
            pixels,
        })
    }

    /// Decodes a PNG of any color type to eight-bit RGBA. Embedded color profiles
    /// do not change the decoded channel values.
    ///
    /// # Errors
    ///
    /// Returns [`ImageError::Png`] for damaged or unsupported data.
    pub fn from_png(bytes: &[u8]) -> Result<Self, ImageError> {
        let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
        decoder.set_transformations(png::Transformations::normalize_to_color8());
        // No color-profile conversion is applied, so skip decompressing the ICC profile.
        decoder.set_ignore_iccp_chunk(true);
        let mut reader = decoder.read_info().map_err(png_error)?;
        let samples = reader.output_color_type().0.samples();
        let size = reader.output_buffer_size();
        let size = size.and_then(|size| (size / samples).checked_mul(4));
        let size = size.ok_or(png::DecodingError::LimitsExceeded);
        let mut pixels = vec![0; size.map_err(png_error)?];
        // Decode into the buffer's tail to leave room for in-place RGBA expansion.
        let start = pixels.len() / 4 * (4 - samples);
        let info = reader.next_frame(&mut pixels[start..]).map_err(png_error)?;
        match samples {
            // Palette expansion leaves grayscale as the only single-sample format.
            1 => widen(&mut pixels, |[g]| [g, g, g, 255]),
            2 => widen(&mut pixels, |[g, a]| [g, g, g, a]),
            3 => widen(&mut pixels, |[r, g, b]| [r, g, b, 255]),
            _ => {}
        }
        Self::from_rgba8(info.width, info.height, pixels)
    }

    /// Encodes the image as an RGBA PNG.
    ///
    /// # Errors
    ///
    /// Returns [`ImageError::Png`] when the encoder rejects the image.
    pub fn to_png(&self) -> Result<Vec<u8>, ImageError> {
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, self.width, self.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().map_err(png_error)?;
        writer.write_image_data(&self.pixels).map_err(png_error)?;
        writer.finish().map_err(png_error)?;
        Ok(bytes)
    }

    /// Width in pixels.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Height in pixels.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// Tightly packed RGBA bytes, top row first.
    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    /// The color at a pixel, or `None` outside the image.
    pub fn pixel(&self, x: u32, y: u32) -> Option<Color> {
        let offset = self.offset(x, y)?;
        let [r, g, b, a] = *self.pixels.get(offset..offset + 4)?.first_chunk()?;
        Some(Color::rgba(r, g, b, a))
    }

    /// Replaces one pixel. Returns `false` outside the image.
    pub fn set_pixel(&mut self, x: u32, y: u32, color: Color) -> bool {
        let Some(offset) = self.offset(x, y) else {
            return false;
        };
        let Color { r, g, b, a } = color;
        self.pixels[offset..offset + 4].copy_from_slice(&[r, g, b, a]);
        true
    }

    fn offset(&self, x: u32, y: u32) -> Option<usize> {
        (x < self.width && y < self.height)
            .then(|| (y as usize * self.width as usize + x as usize) * 4)
    }
}

impl fmt::Debug for Image {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Image")
            .field("width", &self.width)
            .field("height", &self.height)
            .finish_non_exhaustive()
    }
}

fn byte_count(width: u32, height: u32) -> Result<usize, ImageError> {
    if width == 0 || height == 0 {
        return Err(ImageError::Empty);
    }
    Ok(width as usize * height as usize * 4)
}

/// Expands `N`-sample pixels from the buffer's tail to RGBA in place.
fn widen<const N: usize>(pixels: &mut [u8], rgba: impl Fn([u8; N]) -> [u8; 4]) {
    let start = pixels.len() / 4 * (4 - N);
    // Copy each source block before writing RGBA bytes that may overlap it.
    let mut block = [[0; N]; 64];
    for done in (0..pixels.len() / 4).step_by(block.len()) {
        let from = &pixels[start + done * N..];
        let count = block.len().min(from.len() / N);
        let block = &mut block[..count];
        block.as_flattened_mut().copy_from_slice(&from[..count * N]);
        for (to, from) in pixels[done * 4..].chunks_exact_mut(4).zip(block) {
            to.copy_from_slice(&rgba(*from));
        }
    }
}

fn png_error(error: impl fmt::Display) -> ImageError {
    ImageError::Png {
        detail: error.to_string(),
    }
}

impl fmt::Display for ImageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("image has no pixels"),
            Self::PixelCount { expected, actual } => {
                write!(f, "image needs {expected} bytes but got {actual}")
            }
            Self::Png { detail } => write!(f, "PNG failed: {detail}"),
        }
    }
}

impl std::error::Error for ImageError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn painted_visits_pixel_centers_row_by_row() {
        let image = Image::painted(3, 2, |at| {
            Color::rgb((at.x * 2.0) as u8, (at.y * 2.0) as u8, 0)
        });
        let image = image.unwrap();
        assert_eq!(image.pixel(2, 0), Some(Color::rgb(5, 1, 0)));
        assert_eq!(image.pixel(0, 1), Some(Color::rgb(1, 3, 0)));
        assert_eq!(
            Image::painted(0, 2, |_| Color::WHITE),
            Err(ImageError::Empty)
        );
    }

    #[test]
    fn png_round_trip_keeps_straight_alpha() {
        let mut image = Image::filled(3, 2, Color::rgba(200, 100, 50, 0)).unwrap();
        assert!(image.set_pixel(2, 1, Color::rgba(1, 2, 3, 4)));
        assert!(!image.set_pixel(3, 0, Color::WHITE));
        let decoded = Image::from_png(&image.to_png().unwrap()).unwrap();
        assert_eq!(decoded, image);
        assert_eq!(decoded.pixel(2, 1), Some(Color::rgba(1, 2, 3, 4)));
        assert_eq!(decoded.pixel(0, 2), None);
    }

    #[test]
    fn png_expands_every_color_type() {
        let encode_row = |width, color, depth, palette: Option<&[u8]>, data: &[u8]| {
            let mut bytes = Vec::new();
            let mut encoder = png::Encoder::new(&mut bytes, width, 1);
            encoder.set_color(color);
            encoder.set_depth(depth);
            if let Some(palette) = palette {
                encoder.set_palette(palette.to_vec());
            }
            let mut writer = encoder.write_header().unwrap();
            writer.write_image_data(data).unwrap();
            writer.finish().unwrap();
            Image::from_png(&bytes).unwrap().pixels().to_vec()
        };
        let encode =
            |color, depth, palette, data: &[u8]| encode_row(2, color, depth, palette, data);
        use png::{BitDepth, ColorType};
        assert_eq!(
            encode(ColorType::Rgb, BitDepth::Eight, None, &[1, 2, 3, 4, 5, 6]),
            [1, 2, 3, 255, 4, 5, 6, 255]
        );
        assert_eq!(
            encode(ColorType::Grayscale, BitDepth::One, None, &[0b0100_0000]),
            [0, 0, 0, 255, 255, 255, 255, 255]
        );
        assert_eq!(
            encode(
                ColorType::GrayscaleAlpha,
                BitDepth::Eight,
                None,
                &[7, 8, 9, 10]
            ),
            [7, 7, 7, 8, 9, 9, 9, 10]
        );
        assert_eq!(
            encode(
                ColorType::Indexed,
                BitDepth::Eight,
                Some(&[10, 20, 30, 40, 50, 60]),
                &[1, 0]
            ),
            [40, 50, 60, 255, 10, 20, 30, 255]
        );
        let shades: Vec<u8> = (0..200).collect();
        let wide = encode_row(200, ColorType::Grayscale, BitDepth::Eight, None, &shades);
        assert!(wide.chunks_exact(4).eq((0..200).map(|g| [g, g, g, 255])));
    }

    #[test]
    fn construction_rejects_mismatched_bytes() {
        assert_eq!(
            Image::from_rgba8(2, 2, vec![0; 15]),
            Err(ImageError::PixelCount {
                expected: 16,
                actual: 15
            })
        );
        assert_eq!(Image::filled(0, 4, Color::BLACK), Err(ImageError::Empty));
        assert!(matches!(
            Image::from_png(b"not a png"),
            Err(ImageError::Png { .. })
        ));
    }
}
