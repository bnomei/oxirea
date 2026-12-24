//! Eight-bit sRGB colors, stored exactly as they reach the GPU.

/// A straight-alpha sRGB color with eight bits per channel.
///
/// Channels are the bytes written to a vertex, so equal colors draw equal pixels on
/// every backend.
#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash)]
#[repr(C)]
pub struct Color {
    /// Red channel.
    pub r: u8,
    /// Green channel.
    pub g: u8,
    /// Blue channel.
    pub b: u8,
    /// Alpha channel. Zero is transparent.
    pub a: u8,
}

impl Color {
    /// Opaque black.
    pub const BLACK: Self = Self::rgb(0, 0, 0);
    /// Opaque white. Leaves a texture unchanged when used as a tint.
    pub const WHITE: Self = Self::rgb(255, 255, 255);
    /// Fully transparent black.
    pub const TRANSPARENT: Self = Self::rgba(0, 0, 0, 0);

    /// Creates an opaque color.
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self::rgba(r, g, b, 255)
    }

    /// Creates a color with straight alpha.
    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    /// Creates an opaque color from `0xRRGGBB`. Higher bits are ignored.
    pub const fn hex(value: u32) -> Self {
        let [_, r, g, b] = value.to_be_bytes();
        Self::rgb(r, g, b)
    }

    /// Creates a color from unit channels, clamping each to `0.0..=1.0`.
    #[inline]
    pub fn from_unit(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self::rgba(byte(r), byte(g), byte(b), byte(a))
    }

    /// Returns this color with its alpha multiplied by `opacity`, clamped to `0.0..=1.0`.
    #[inline]
    pub fn faded(self, opacity: f32) -> Self {
        Self {
            a: byte(f32::from(self.a) / 255.0 * opacity),
            ..self
        }
    }

    /// Blends each channel towards `other`. An `amount` of zero returns `self`.
    #[inline]
    pub fn mix(self, other: Self, amount: f32) -> Self {
        let amount = amount.clamp(0.0, 1.0);
        let channel = |from: u8, to: u8| {
            let (from, to) = (f32::from(from), f32::from(to));
            // Adding a half and cutting off rounds without a library call on any processor.
            (from + (to - from) * amount + 0.5) as u8
        };
        Self {
            r: channel(self.r, other.r),
            g: channel(self.g, other.g),
            b: channel(self.b, other.b),
            a: channel(self.a, other.a),
        }
    }

    #[inline]
    pub(crate) const fn bytes(self) -> [u8; 4] {
        [self.r, self.g, self.b, self.a]
    }

    /// Unit channels with color multiplied by alpha, as a render pass clears to.
    pub(crate) fn premultiplied(self) -> [f32; 4] {
        let unit = |channel: u8| f32::from(channel) / 255.0;
        let a = unit(self.a);
        [unit(self.r) * a, unit(self.g) * a, unit(self.b) * a, a]
    }
}

#[inline]
fn byte(unit: f32) -> u8 {
    (unit.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_keeps_channel_order_and_ignores_high_bits() {
        assert_eq!(Color::hex(0xFF12_34AB), Color::rgb(0x12, 0x34, 0xAB));
    }

    #[test]
    fn faded_multiplies_existing_alpha() {
        assert_eq!(Color::rgba(9, 8, 7, 200).faded(0.5).a, 100);
        assert_eq!(Color::WHITE.faded(7.0), Color::WHITE);
        assert_eq!(Color::WHITE.faded(f32::NAN).a, 0);
    }

    #[test]
    fn unit_channels_round_and_stay_in_range() {
        let color = Color::from_unit(1.0, 0.5, -3.0, 9.0);
        assert_eq!(color, Color::rgba(255, 128, 0, 255));
        assert_eq!(Color::from_unit(0.001, 0.003, 0.997, 0.999).g, 1);
    }

    #[test]
    fn mix_reaches_both_ends() {
        let (from, to) = (Color::rgba(10, 200, 30, 40), Color::rgba(210, 0, 31, 240));
        assert_eq!(from.mix(to, 0.0), from);
        assert_eq!(from.mix(to, 1.0), to);
        assert_eq!(from.mix(to, 0.25), Color::rgba(60, 150, 30, 90));
    }
}
