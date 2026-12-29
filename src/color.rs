//! Straight-alpha sRGB colors for drawing, image pixels and palette entries.

/// A straight-alpha sRGB color with eight bits per channel.
///
/// Supply RGB at full intensity regardless of alpha. The renderer premultiplies
/// colors for blending, so half-transparent red is `Color::rgba(255, 0, 0, 128)`.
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
        let [r, g, b, a] = [r, g, b, a].map(|unit| nearest(unit * 255.0));
        Self::rgba(r, g, b, a)
    }

    /// Multiplies alpha by `opacity` and leaves RGB unchanged. The result saturates
    /// at 255, so a factor above one can make a translucent color more opaque.
    #[inline]
    pub fn faded(self, opacity: f32) -> Self {
        Self {
            a: nearest(f32::from(self.a) * opacity),
            ..self
        }
    }

    /// Interpolates sRGB bytes and alpha independently, without compositing the colors.
    /// `amount` is clamped to `0.0..=1.0`, from `self` to `other`.
    #[inline]
    pub fn mix(self, other: Self, amount: f32) -> Self {
        // Convert the blend factor once to 16-bit fixed point for all four channels.
        let amount = (amount.clamp(0.0, 1.0) * 65536.0) as i32 as u64;
        // Pack two channels into separate 32-bit lanes.
        let pair = |low: u8, high: u8| u64::from(low) | u64::from(high) << 32;
        let blend = |from: u64, to: u64| {
            // Wrapping addition cancels the cross-lane borrow when a channel decreases.
            let change = to.wrapping_sub(from).wrapping_mul(amount);
            let sum = (from << 16).wrapping_add(change) + 0x8000_0000_8000;
            let [_, _, low, _, _, _, high, _] = sum.to_le_bytes();
            [low, high]
        };
        let [r, g] = blend(pair(self.r, self.g), pair(other.r, other.g));
        let [b, a] = blend(pair(self.b, self.a), pair(other.b, other.a));
        Self { r, g, b, a }
    }

    #[inline]
    pub(crate) const fn bytes(self) -> [u8; 4] {
        [self.r, self.g, self.b, self.a]
    }

    /// Premultiplied unit channels for the render pass clear color.
    pub(crate) fn premultiplied(self) -> [f32; 4] {
        let unit = |channel: u8| f32::from(channel) / 255.0;
        let a = unit(self.a);
        [unit(self.r) * a, unit(self.g) * a, unit(self.b) * a, a]
    }
}

/// Rounds to the nearest byte, saturating out-of-range values and mapping NaN to zero.
#[inline]
fn nearest(channel: f32) -> u8 {
    (channel + 0.5) as u8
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
        assert_eq!([from.mix(to, -9.0), from.mix(to, 9.0)], [from, to]);
        assert_eq!(from.mix(to, f32::NAN), from);
    }

    #[test]
    fn mix_rounds_to_the_nearest_step() {
        for (from, to) in [(0u8, 255u8), (255, 0), (3, 250), (90, 91), (7, 7)] {
            for step in 0..=1000 {
                let amount = step as f32 / 1000.0;
                let mixed = Color::rgb(from, 0, 0).mix(Color::rgb(to, 0, 0), amount).r;
                let exact = f64::from(from) + (f64::from(to) - f64::from(from)) * f64::from(amount);
                let off = (f64::from(mixed) - exact).abs();
                assert!(
                    off < 0.504,
                    "{from} to {to} at {amount}: {mixed}, not {exact}"
                );
            }
        }
    }
}
