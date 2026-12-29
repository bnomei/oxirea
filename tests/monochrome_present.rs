#![cfg(feature = "testkit")]

//! Offscreen frames check how packed bits map to physical pixels after fitting,
//! transforms and palette changes. Edits to row padding alone must not trigger a repaint.

use oxirea::{
    monochrome::{
        Bitmap, Display, DisplayConfig, FramePresenter, LcdColor, PixelFit, PresentationTransform,
    },
    testkit::Stage,
    Color, Filter, Flow, Frame, GraphicsError, Rect, Scene, Sprite,
};

#[test]
fn physical_integer_fit_retains_visible_bits_and_composes_overlay() {
    let mut stage = Stage::new(410.0, 250.0).unwrap();
    stage.screen().scale = 2.0;
    // Physical area (3, 5) + (811, 485); 800x480 display starts at (8, 7).
    stage.screen().safe_area = Rect::new(1.5, 2.5, 405.5, 242.5);
    let mut presenter =
        FramePresenter::new(stage.graphics(), [400, 240], PixelFit::Integer).unwrap();
    let mut display = Display::new(400, 240);
    display.frame_mut().clear(LcdColor::White);
    assert_eq!(display.frame().row_bytes(), 52);
    assert_eq!(display.frame().data().as_ptr().align_offset(4), 0);
    let mut overlay = Scene::new();
    let red = Color::rgba(255, 0, 0, 255);
    overlay.panel(Rect::new(12., 15., 4., 4.), 0., red);
    let mut draw = |stage: &mut Stage, bits: &[u8]| {
        stage.frame(0.02, &mut |frame| {
            let camera = frame.screen.camera();
            presenter
                .present_in(frame, bits, frame.screen.safe_area)
                .unwrap()
                .draw(&overlay, camera);
            Flow::Continue
        });
    };
    draw(&mut stage, display.frame().data());
    let image = stage.picture().unwrap();
    for (x, y, expected) in [
        (7, 7, Color::BLACK),
        (8, 6, Color::BLACK),
        (8, 7, Color::WHITE),
        (807, 486, Color::WHITE),
        (808, 486, Color::BLACK),
        (807, 487, Color::BLACK),
        (26, 32, red),
    ] {
        assert_eq!(image.pixel(x, y), Some(expected), "{x},{y}");
    }
    display.frame_mut().data_mut()[50..52].copy_from_slice(&[0x5a, 0xa5]);
    draw(&mut stage, display.frame().data());
    assert!(!stage.painted());
    display.push_context(Some(Bitmap::new(10, 2, LcdColor::Clear)));
    display.target().set_pixel(9, 1, LcdColor::White);
    display.frame_mut().data_mut()[49] ^= 1; // x=399 on the screen, not on the pushed target.
    let stamp = display.pop_context().unwrap();
    assert_eq!(stamp.row_bytes(), 4);
    let i = stamp.row_bytes() + 1;
    assert_eq!(stamp.data()[i] & stamp.mask().unwrap()[i], 0x40);
    draw(&mut stage, display.frame().data());
    assert!(stage.painted());
    let mut expected = image;
    for (x, y) in [(806, 7), (807, 7), (806, 8), (807, 8)] {
        expected.set_pixel(x, y, Color::BLACK);
    }
    assert_eq!(stage.picture().unwrap(), expected);
    draw(&mut stage, display.frame().data());
    assert!(!stage.painted());
}

#[test]
fn integer_fit_preserves_edits_across_the_one_to_one_boundary() {
    let mut stage = Stage::new(33., 3.).unwrap();
    let mut presenter = FramePresenter::new(stage.graphics(), [33, 3], PixelFit::Integer).unwrap();
    let mut bitmap = Bitmap::new(33, 3, LcdColor::Black);
    // At 1/3 scale the first and last output pixels sample (1, 1) and (31, 1).
    for (width, edit, first, last) in [
        (33, Some(1), Color::WHITE, Color::BLACK),
        (11, None, Color::WHITE, Color::BLACK),
        (11, Some(31), Color::WHITE, Color::WHITE),
        (33, None, Color::WHITE, Color::WHITE),
        (33, Some(1), Color::BLACK, Color::WHITE),
        (11, None, Color::BLACK, Color::WHITE),
    ] {
        if let Some(x) = edit {
            bitmap.set_pixel(x, 1, LcdColor::Xor);
        }
        stage.frame(0., &mut |frame| {
            let area = Rect::new(0., 0., width as f32, 3.);
            presenter.present_in(frame, bitmap.data(), area).unwrap();
            Flow::Wait
        });
        let image = stage.picture().unwrap();
        let (left, right) = if width == 33 { (1, 31) } else { (0, 10) };
        assert_eq!(image.pixel(left, 1), Some(first));
        assert_eq!(image.pixel(right, 1), Some(last));
    }
}

#[test]
fn sparse_edits_keep_unchanged_rows_and_the_last_partial_byte() {
    let mut stage = Stage::new(13., 7.).unwrap();
    let mut presenter = FramePresenter::new(stage.graphics(), [13, 7], PixelFit::Native).unwrap();
    let mut bitmap = Bitmap::new(13, 7, LcdColor::Black);
    for y in 0..7 {
        bitmap.set_pixel(y, y, LcdColor::White);
    }
    for rows in [&[][..], &[2, 5], &[6], &[1, 3, 5]] {
        for &y in rows {
            bitmap.set_pixel(12, y, LcdColor::Xor);
        }
        stage.frame(0.01, &mut |frame| {
            presenter.present(frame, bitmap.data()).unwrap();
            Flow::Wait
        });
        let image = stage.picture().unwrap();
        for y in 0..7 {
            for x in 0..13 {
                let white = bitmap.pixel(x, y) == LcdColor::White;
                assert_eq!(
                    image.pixel(x as u32, y as u32),
                    Some(if white { Color::WHITE } else { Color::BLACK })
                );
            }
        }
    }
}

#[test]
fn default_tracks_both_window_dimensions_in_points_before_drawing() {
    let mut stage = Stage::new(11., 7.).unwrap();
    let mut mono = oxirea::monochrome::Monochrome::default();
    for (w, h, scale) in [(11, 7, 1), (7, 13, 2), (16, 5, 2)] {
        stage.screen().size = oxirea::vec2(w as f32, h as f32);
        stage.screen().scale = scale as f32;
        stage.frame(0.1, &mut |f| {
            mono.draw(f, |d| {
                let b = d.frame_mut();
                assert_eq!((b.width(), b.height()), (w, h));
                assert_eq!(b.pixel(1, 1), LcdColor::Black);
                b.set_pixel(1, 1, LcdColor::White);
                b.set_pixel(w as i32 - 1, h as i32 - 1, LcdColor::White);
            })
            .unwrap();
            Flow::Wait
        });
        let image = stage.picture().unwrap();
        for y in 0..h * scale {
            for x in 0..w * scale {
                let white =
                    (x / scale, y / scale) == (1, 1) || (x / scale, y / scale) == (w - 1, h - 1);
                assert_eq!(
                    image.pixel(x, y),
                    Some(if white { Color::WHITE } else { Color::BLACK })
                );
            }
        }
    }
}

#[test]
fn empty_safe_area_skips_drawing_and_recovers_at_the_next_size() {
    let mut stage = Stage::new(8., 4.).unwrap();
    let config = DisplayConfig {
        edge_to_edge: false,
        ..Default::default()
    };
    config.create().destroy(stage.graphics());
    let mut mono = config.create();
    stage.screen().safe_area = Rect::default();
    stage.frame(0., &mut |frame| {
        mono.draw(frame, |_| panic!("no safe area")).unwrap();
        Flow::Wait
    });
    assert_eq!(stage.picture().unwrap().pixel(0, 0), Some(Color::BLACK));
    stage.screen().safe_area = Rect::new(2., 1., 3., 2.);
    stage.frame(0., &mut |frame| {
        mono.draw(frame, |d| {
            assert_eq!((d.frame().width(), d.frame().height()), (3, 2));
            d.frame_mut().clear(LcdColor::White);
        })
        .unwrap();
        Flow::Wait
    });
    let image = stage.picture().unwrap();
    assert_eq!(image.pixel(4, 2), Some(Color::WHITE));
    assert_eq!(image.pixel(5, 2), Some(Color::BLACK));
    mono.destroy(stage.graphics());
}

#[test]
fn fixed_width_fit_preserves_proportions_regardless_of_height_or_insets() {
    for (height, rows) in [(8., 2..6), (2., 0..2)] {
        let mut stage = Stage::new(8., height).unwrap();
        stage.screen().safe_area = Rect::new(2., 0., 4., height);
        let mut mono = DisplayConfig {
            size: Some([4, 2]),
            ..Default::default()
        }
        .create();
        stage.frame(0.1, &mut |f| {
            mono.draw(f, |display| {
                display.frame_mut().clear(LcdColor::White);
                display.frame_mut().set_pixel(0, 0, LcdColor::Black);
            })
            .unwrap();
            Flow::Wait
        });
        let image = stage.picture().unwrap();
        for y in 0..height as u32 {
            for x in 0..8 {
                let white = rows.contains(&y) && (x >= 2 || y >= height as u32 / 2);
                assert_eq!(
                    image.pixel(x, y),
                    Some(if white { Color::WHITE } else { Color::BLACK })
                );
            }
        }
    }
}

#[test]
fn smaller_custom_area_fits_both_corners_without_cropping() {
    let mut stage = Stage::new(260., 155.).unwrap();
    let mut presenter = FramePresenter::new(stage.graphics(), [400, 240], PixelFit::Width).unwrap();
    let mut bits = vec![0; 52 * 240];
    for y in [0, 1] {
        bits[y * 52] = 0xc0;
    }
    for y in [238, 239] {
        bits[y * 52 + 49] = 3;
    }
    stage.frame(0.1, &mut |frame| {
        let area = Rect::new(20., 7., 200., 125.);
        assert!(matches!(
            presenter.present_in(frame, &bits[1..], area),
            Err(GraphicsError::PixelLength { .. })
        ));
        presenter.present_in(frame, &bits, area).unwrap();
        Flow::Wait
    });
    let image = stage.picture().unwrap();
    assert_eq!(image.pixel(20, 9), Some(Color::WHITE));
    assert_eq!(image.pixel(219, 128), Some(Color::WHITE));
    assert_eq!(image.pixel(21, 9), Some(Color::BLACK));
    assert_eq!(image.pixel(219, 129), Some(Color::BLACK));
    for area in [Rect::new(260., 0., 4., 4.), Rect::new(0.5, 0., 0.5, 4.)] {
        stage.frame(0., &mut |frame| {
            presenter.present_in(frame, &bits, area).unwrap();
            Flow::Wait
        });
        assert_eq!(
            stage.picture().unwrap(),
            oxirea::Image::filled(260, 155, Color::BLACK).unwrap()
        );
    }
}

#[test]
fn arbitrary_width_and_fit_apply_to_the_selected_area() {
    use oxirea::monochrome::PixelFit::*;
    // The white frame has a single black center stripe. Check its silhouette
    // and stripe separately, so cover cannot silently behave like stretch.
    for (fit, x0, x1, y0, y1, stripe_start, stripe_end) in [
        (Native, 4, 9, 4, 7, 6, 7),
        (Integer, 2, 12, 3, 9, 6, 8),
        (Contain, 0, 14, 1, 9, 6, 8),
        (Cover, 0, 14, 0, 12, 5, 9),
        (Stretch, 0, 14, 0, 12, 6, 8),
    ] {
        let mut stage = Stage::new(14., 12.).unwrap();
        stage.screen().safe_area = Rect::new(3., 2., 5., 7.);
        let mut display = Display::new(5, 3);
        let mut p = FramePresenter::new(stage.graphics(), [5, 3], fit).unwrap();
        display.frame_mut().clear(LcdColor::White);
        display.frame_mut().fill_rect(2, 0, 1, 3, LcdColor::Black);
        let mut draw = |s: &mut Stage, d: &Display| {
            s.frame(0.1, &mut |f| {
                p.present(f, d.frame().data()).unwrap();
                Flow::Wait
            })
        };
        draw(&mut stage, &display);
        let image = stage.picture().unwrap();
        for y in 0..12 {
            for x in 0..14 {
                let white = (x0..x1).contains(&x)
                    && (y0..y1).contains(&y)
                    && !(stripe_start..stripe_end).contains(&x);
                assert_eq!(
                    image.pixel(x, y),
                    Some(if white { Color::WHITE } else { Color::BLACK }),
                    "{fit:?} at {x},{y}"
                );
            }
        }
        display.frame_mut().data_mut()[0] ^= 7;
        display.frame_mut().data_mut()[1] ^= 255;
        draw(&mut stage, &display);
        assert!(!stage.painted());
    }
}

#[test]
fn transforms_compose_without_modifying_the_surface_or_letterbox() {
    let mut stage = Stage::new(402., 242.).unwrap();
    let mut presenter =
        FramePresenter::new(stage.graphics(), [400, 240], PixelFit::Integer).unwrap();
    let mut display = Display::new(400, 240);
    display.frame_mut().set_pixel(396, 237, LcdColor::White);
    display.frame_mut().data_mut()[50] = 0xa5;
    let raw = display.frame().data().to_vec();
    let mut draw = |stage: &mut Stage, transform| {
        presenter.transform = transform;
        stage.frame(0.02, &mut |frame| {
            presenter.present(frame, display.frame().data()).unwrap();
            Flow::Continue
        });
    };
    draw(&mut stage, PresentationTransform::default());
    let original = stage.picture().unwrap();
    assert_eq!(original.pixel(397, 238), Some(Color::WHITE));
    let effects = PresentationTransform {
        inverted: true,
        flip_x: true,
        flip_y: true,
        zoom: 2,
        offset: (3, -1),
        mosaic: (4, 3),
    };
    draw(&mut stage, effects);
    assert!(stage.painted());
    let transformed = stage.picture().unwrap();
    // The last 4×3 source block becomes the first 8×6 display block. Inversion
    // makes it black on white; translation crops its top row and exposes a left gap.
    for y in 0..242 {
        for x in 0..402 {
            let white = (4..401).contains(&x) && (1..241).contains(&y) && (x >= 12 || y >= 6);
            let expected = if white { Color::WHITE } else { Color::BLACK };
            assert_eq!(transformed.pixel(x, y), Some(expected), "{x},{y}");
        }
    }
    draw(&mut stage, effects);
    assert!(!stage.painted());
    draw(&mut stage, PresentationTransform { zoom: 1, ..effects });
    let shifted = stage.picture().unwrap();
    assert_eq!(shifted.pixel(20, 239), Some(Color::WHITE));
    assert_eq!(shifted.pixel(20, 240), Some(Color::BLACK));
    draw(&mut stage, PresentationTransform::default());
    assert!(stage.painted());
    assert_eq!(stage.picture().unwrap(), original);
    assert_eq!(display.frame().data(), raw);
}

#[test]
fn updating_straight_rgba_repaints_a_retained_sprite() {
    let mut stage = Stage::new(2., 1.).unwrap();
    let mut texture = stage
        .graphics()
        .create_dynamic_texture(2, 1, Filter::Nearest)
        .unwrap();
    let mut scene = Scene::new();
    scene.sprite((1., 0.5), Sprite::new(texture.region()));
    let mut draw = |frame: &mut Frame<'_>| {
        frame
            .graphics
            .window(Color::BLACK)
            .draw(&scene, frame.screen.camera());
        Flow::Continue
    };
    stage.frame(0.1, &mut draw);
    stage.frame(0.1, &mut draw);
    assert!(!stage.painted());
    stage
        .graphics()
        .update_dynamic_texture(&mut texture, &[200, 100, 50, 128, 0, 255, 255, 0])
        .unwrap();
    stage.frame(0.1, &mut draw);
    assert!(stage.painted());
    let image = stage.picture().unwrap();
    assert_eq!(image.pixel(0, 0), Some(Color::rgba(100, 50, 25, 255)));
    assert_eq!(image.pixel(1, 0), Some(Color::BLACK));
    assert!(stage
        .graphics()
        .update_dynamic_texture(&mut texture, &[0; 4])
        .is_err());
    stage.frame(0.1, &mut draw);
    assert!(!stage.painted());
    stage.graphics().destroy_dynamic_texture(texture);
    stage.frame(0.1, &mut draw);
    assert_eq!(stage.picture().unwrap().pixel(0, 0), Some(Color::BLACK));
}

#[test]
fn display_palette_maps_only_the_bits_and_keeps_xor_and_borders() {
    let mut stage = Stage::new(4., 1.).unwrap();
    let mut mono = DisplayConfig {
        size: Some([2, 1]),
        fit: PixelFit::Native,
        ..Default::default()
    }
    .create();
    let [a, b] = [Color::hex(0x332211), Color::hex(0xffccaa)];
    mono.palette = Some(stage.graphics().create_palette(&[a]).unwrap());
    stage.frame(0., &mut |frame| {
        assert!(matches!(
            mono.draw(frame, |_| {}),
            Err(GraphicsError::Palette(_))
        ));
        Flow::Wait
    });
    let p = stage.graphics().create_palette(&[a, b]).unwrap();
    mono.palette = Some(p);
    for i in 0..4 {
        if i == 1 {
            stage.graphics().rotate_palette(p, 0..2, 1).unwrap();
        }
        if i == 3 {
            mono.palette = None;
        }
        stage.frame(0., &mut |frame| {
            mono.draw(frame, |display| {
                if i == 0 || i == 2 {
                    display.frame_mut().set_pixel(1, 0, LcdColor::Xor);
                }
                assert_eq!(display.frame().data()[0], if i < 2 { 0x40 } else { 0 });
            })
            .unwrap();
            Flow::Wait
        });
        let image = stage.picture().unwrap();
        let [left, right] = [[a, b], [b, a], [b, b], [Color::BLACK; 2]][i];
        assert_eq!(
            [0, 1, 2, 3].map(|x| image.pixel(x, 0).unwrap()),
            [Color::BLACK, left, right, Color::BLACK]
        );
    }
}
