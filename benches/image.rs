//! CPU costs of image generation, PNG decoding, atlas packing and font parsing.

use divan::counter::BytesCount;
use divan::{black_box, Bencher};
use oxirea::prelude::*;

fn main() {
    divan::main();
}

const EDGE: u32 = 256;

/// Measure throughput in uncompressed RGBA bytes, independent of PNG compression.
fn pixels() -> BytesCount {
    BytesCount::new(EDGE * EDGE * 4)
}

#[divan::bench]
fn painted_button(bencher: Bencher) {
    let (light, dark) = (Color::hex(0x5B8DEF), Color::hex(0x1B3A7A));
    bencher.counter(pixels()).bench_local(|| {
        Image::painted(EDGE, EDGE, |at| {
            let from_middle = at - EDGE as f32 / 2.0;
            let edge = 120.0 - from_middle.length();
            let shade = 0.5 + from_middle.dot(vec2(0.6, 0.8)) / 240.0;
            black_box(light).mix(dark, shade).faded(edge)
        })
    });
}

#[divan::bench]
fn mixed_colors(bencher: Bencher) {
    let (from, to) = (Color::hex(0x5B8DEF), Color::rgba(27, 58, 122, 90));
    bencher.counter(pixels()).bench_local(|| {
        Image::painted(EDGE, EDGE, |at| from.mix(black_box(to), at.x / EDGE as f32))
    });
}

/// Decode RGB input that requires expansion to RGBA.
#[divan::bench]
fn opaque_png(bencher: Bencher) {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, EDGE, EDGE);
    encoder.set_color(png::ColorType::Rgb);
    let texels = (0..EDGE * EDGE).flat_map(|i| [i % EDGE, i / EDGE, i % 7].map(|v| v as u8));
    let texels: Vec<u8> = texels.collect();
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&texels).unwrap();
    writer.finish().unwrap();
    bencher
        .counter(pixels())
        .bench_local(|| Image::from_png(black_box(&bytes)).unwrap());
}

#[divan::bench]
fn transparent_png(bencher: Bencher) {
    let image = Image::painted(EDGE, EDGE, |at| {
        Color::rgba(at.x as u8, at.y as u8, 7, (at.x + at.y) as u8)
    });
    let bytes = image.unwrap().to_png().unwrap();
    bencher
        .counter(pixels())
        .bench_local(|| Image::from_png(black_box(&bytes)).unwrap());
}

#[divan::bench]
fn parsed_font(bencher: Bencher) {
    let bytes = include_bytes!("../assets/Cantarell-Regular.ttf");
    bencher.bench_local(|| Font::from_bytes(black_box(bytes)).unwrap());
}

#[divan::bench]
fn packed_into_an_atlas(bencher: Bencher) {
    let image = Image::filled(EDGE, EDGE, Color::rgba(200, 100, 50, 128)).unwrap();
    bencher
        .counter(pixels())
        .with_inputs(|| AtlasBuilder::new(Filter::Nearest))
        .bench_local_values(|mut atlas| {
            atlas.add(black_box(&image)).unwrap();
            atlas
        });
}

#[divan::bench]
fn a_thousand_small_images(bencher: Bencher) {
    let images: Vec<_> = (0..1000u32)
        .map(|i| Image::filled(8 + i % 40, 8 + i * 7 % 40, Color::WHITE).unwrap())
        .collect();
    bencher.bench_local(|| {
        let mut atlas = AtlasBuilder::new(Filter::Nearest);
        for image in &images {
            atlas.add(image).unwrap();
        }
        atlas
    });
}

/// Pack opaque, translucent, and transparent pixels into the same atlas.
#[divan::bench]
fn packed_ball(bencher: Bencher) {
    let image = Image::painted(EDGE, EDGE, |at| {
        let from_middle = at - EDGE as f32 / 2.0;
        Color::hex(0x5B8DEF).faded(120.0 - from_middle.length())
    });
    let image = image.unwrap();
    bencher
        .counter(pixels())
        .with_inputs(|| AtlasBuilder::new(Filter::Nearest))
        .bench_local_values(|mut atlas| {
            atlas.add(black_box(&image)).unwrap();
            atlas
        });
}
