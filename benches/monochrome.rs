//! Time and allocations per polygon on an existing one-bit bitmap.

use divan::{black_box, AllocProfiler, Bencher};
use oxirea::monochrome::{Bitmap, LcdColor};

#[global_allocator]
static ALLOC: AllocProfiler = AllocProfiler::system();

fn main() {
    divan::main();
}

fn fill(bencher: Bencher, points: &[(i32, i32)]) {
    let mut bitmap = Bitmap::new(400, 240, LcdColor::Black);
    bitmap.fill_polygon(points, LcdColor::Xor);
    bencher.bench_local(|| {
        bitmap.fill_polygon(black_box(points), LcdColor::Xor);
        black_box(bitmap.data());
    });
}

#[divan::bench]
fn octagon(bencher: Bencher) {
    let points = [
        (1, 7),
        (6, 1),
        (14, 2),
        (20, 8),
        (18, 14),
        (11, 18),
        (5, 16),
        (2, 12),
    ];
    fill(bencher, &points);
}

/// Every edge crosses every scanline, including the closing edge.
#[divan::bench(args = [8, 10, 64])]
fn zigzag(bencher: Bencher, edges: i32) {
    let points: Vec<_> = (0..edges).map(|i| (5 * i, 17 * (i % 2))).collect();
    fill(bencher, &points);
}
