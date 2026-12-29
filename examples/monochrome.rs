//! One-bit instrument panel. Tap to invert; scroll to aim. All artwork uses logical pixels.
use oxirea::{monochrome::*, prelude::*};

fn main() -> Result<(), RunError> {
    run(Config::new("One-bit observatory", 840, 520), |_| {
        let mut mono = Monochrome::default();
        let mut heading = 36.0_f32;
        let mut night = true;
        let mut font = BitmapFont::new(8);
        for (letter, rows) in [
            ('O', [14, 17, 17, 17, 17, 17, 14]),
            ('R', [30, 17, 17, 30, 20, 18, 17]),
            ('B', [30, 17, 17, 30, 17, 17, 30]),
            ('I', [14, 4, 4, 4, 4, 4, 14]),
            ('T', [31, 4, 4, 4, 4, 4, 4]),
            ('A', [14, 17, 17, 31, 17, 17, 17]),
            ('L', [16, 16, 16, 16, 16, 16, 31]),
            ('S', [15, 16, 16, 14, 1, 1, 30]),
            ('C', [14, 17, 16, 16, 16, 17, 14]),
            ('N', [17, 25, 25, 21, 19, 19, 17]),
            ('V', [17, 17, 17, 17, 17, 10, 4]),
            ('E', [31, 16, 16, 30, 16, 16, 31]),
            ('P', [30, 17, 17, 30, 16, 16, 16]),
            (' ', [0; 7]),
        ] {
            // Align each five-bit row to the most significant bit. Reuse it as the
            // opacity mask so the background shows through between strokes.
            let rows = rows.map(|r| r << 3);
            let glyph = Bitmap::from_planes(5, 7, 1, &rows, Some(&rows), LcdColor::White).unwrap();
            font.insert(letter, glyph, 6);
        }
        Ok(move |f: &mut Frame<'_>| {
            heading += f.input.scroll().y;
            if f.input.pointers().any(|p| p.phase == PointerPhase::Down) {
                night = !night;
            }
            let (paper, ink) = if night {
                (LcdColor::Black, LcdColor::White)
            } else {
                (LcdColor::White, LcdColor::Black)
            };
            if let Err(e) = mono.draw(f, |lcd| {
                let b = lcd.target();
                let (w, h) = (b.width() as i32, b.height() as i32);
                b.set_draw_offset(0, 0);
                b.clear(paper);
                b.draw_rect(0, 0, w, h, ink);
                b.set_draw_offset((w - 400) / 2, (h - 240) / 2);
                b.draw_line(10, 25, 389, 25, 1, ink);
                b.draw_line(10, 214, 389, 214, 1, ink);
                for i in 0..80 {
                    b.set_pixel(9 + (i * 151 % 379), 35 + (i * i * 29 % 151), ink);
                }
                b.fill_ellipse(126, 43, 148, 148, ink);
                b.fill_ellipse(127, 44, 146, 146, paper);
                for i in 0..60 {
                    let a = (i as f32 * 6.).to_radians();
                    let (s, c) = a.sin_cos();
                    let r = if i % 5 == 0 { 65. } else { 70. };
                    b.draw_line(
                        200 + (r * s).round() as i32,
                        117 - (r * c).round() as i32,
                        200 + (73. * s).round() as i32,
                        117 - (73. * c).round() as i32,
                        1,
                        ink,
                    );
                }
                let a = heading.to_radians();
                let (s, c) = a.sin_cos();
                let at = |x: f32, y: f32| {
                    (
                        200 + (x * c - y * s).round() as i32,
                        117 + (x * s + y * c).round() as i32,
                    )
                };
                b.fill_polygon(&[at(0., -55.), at(9., 0.), at(0., 45.), at(-9., 0.)], ink);
                b.fill_polygon(&[at(0., 4.), at(5., 0.), at(0., 37.)], paper);
                b.fill_ellipse(197, 114, 7, 7, paper);
                for x in (12..390).step_by(6) {
                    b.draw_line(
                        x,
                        207,
                        x,
                        if (x - 12) % 30 == 0 { 201 } else { 205 },
                        1,
                        ink,
                    );
                }
                lcd.set_draw_mode(if night {
                    DrawMode::FillWhite
                } else {
                    DrawMode::FillBlack
                });
                lcd.draw_text(&font, "ORBITAL SCAN", 12, 10);
                lcd.draw_text(&font, "TAP TO INVERT", 12, 223);
            }) {
                eprintln!("display: {e}");
                return Flow::Exit;
            }
            Flow::Wait
        })
    })
}
