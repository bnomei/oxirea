//! What errors and debug output tell a person who reads a log.

use oxirea::prelude::*;
use oxirea::{testkit::Stage, AtlasError, FontError, GraphicsError, ImageError};
use std::error::Error;

#[test]
fn errors_say_what_was_wrong_with_which_value() {
    let huge = Image::filled(9000, 2, Color::BLACK).unwrap();
    let atlas = AtlasBuilder::new(Filter::Nearest).add(&huge).unwrap_err();
    let short = Image::from_rgba8(2, 2, vec![0; 15]).unwrap_err();
    let mut stage = Stage::blind(4.0, 4.0);
    let empty = stage.graphics().create_target(0, 7, Filter::Linear);
    let mut texture = stage
        .graphics()
        .create_dynamic_texture(3, 1, Filter::Nearest)
        .unwrap();
    let short_upload = stage
        .graphics()
        .update_dynamic_texture(&mut texture, &[0; 8])
        .unwrap_err();
    let wrong_context = Stage::blind(4., 4.)
        .graphics()
        .update_dynamic_texture(&mut texture, &[0; 12])
        .unwrap_err();
    let duplicate = stage
        .graphics()
        .create_palette(&[Color::BLACK; 2])
        .unwrap_err();
    let indexed = AtlasBuilder::new(Filter::Nearest)
        .add_indexed(1, 1, &[1], None, &[Color::WHITE])
        .unwrap_err();
    let cases: [(&dyn Error, &[&str]); 13] = [
        (&short_upload, &["12", "8"]),
        (&wrong_context, &["graphics context"]),
        (&duplicate, &["unique"]),
        (&indexed, &["indexed"]),
        (&atlas, &["9000x2", "8192"]),
        (&AtlasError::Full, &["256 pages"]),
        (&short, &["16 bytes", "15"]),
        (&ImageError::Empty, &["no pixels"]),
        (&Image::from_png(b"GIF89a").unwrap_err(), &["PNG"]),
        (&font_error(), &["font"]),
        (&empty.unwrap_err(), &["0x7", "1 to"]),
        (&GraphicsError::TargetGone, &["target"]),
        (&GraphicsError::Effect("lamp:3: no".into()), &["lamp:3"]),
    ];
    for (error, parts) in cases {
        let text = error.to_string();
        assert!(parts.iter().all(|part| text.contains(part)), "{text}");
        assert!(error.source().is_none(), "{text}");
    }
}

fn font_error() -> FontError {
    Font::from_bytes(b"not a font").unwrap_err()
}

#[test]
fn a_failed_run_leads_back_to_its_cause() {
    let lost = GraphicsError::Driver("device lost".into());
    let system = RunError::System("no display".into());
    assert!(system.to_string().contains("no display") && system.source().is_none());
    for (error, cause) in [
        (
            RunError::Start(Box::new(font_error())),
            font_error().to_string(),
        ),
        (RunError::Graphics(lost.clone()), lost.to_string()),
    ] {
        assert!(error.to_string().contains(&cause), "{error}");
        assert_eq!(error.source().unwrap().to_string(), cause);
    }
}

#[test]
fn debug_output_names_things_without_dumping_pixels() {
    let mut stage = Stage::blind(12.0, 34.0);
    let mut atlas = AtlasBuilder::new(Filter::Linear);
    let image = Image::filled(200, 100, Color::WHITE).unwrap();
    atlas.add(&image).unwrap();
    let font = Font::from_bytes(include_bytes!("../assets/Cantarell-Regular.ttf")).unwrap();
    let mut frame = String::new();
    stage.frame(0.0, &mut |now| {
        frame = format!("{now:?}");
        Flow::Wait
    });
    for (text, part) in [
        (format!("{image:?}"), "200"),
        (format!("{atlas:?}"), "Linear"),
        (format!("{font:?}"), "Cantarell"),
        (frame, "Waker"),
    ] {
        assert!(text.contains(part) && text.len() < 900, "{text}");
    }
}
