//! Measuring and wrapping text. Widths come from the font itself, so no test repeats its tables.

use oxirea::prelude::*;

fn font() -> Font {
    Font::from_bytes(include_bytes!("../assets/Cantarell-Regular.ttf")).unwrap()
}

#[test]
fn lines_break_between_words_and_keep_the_breaks_of_the_text() {
    let font = font();
    let room = |text: &str| font.measure(text, 16.0).width + 1.0;
    let wrap = |text, width| font.wrap(text, 16.0, width).collect::<Vec<_>>();
    assert_eq!(wrap("one two three", room("one two")), ["one two", "three"]);
    assert_eq!(wrap("one   two ", room("one")), ["one", "two"]);
    assert_eq!(wrap("one\n\ntwo", room("one two")), ["one", "", "two"]);
    let long = "an extraordinary day";
    assert_eq!(wrap(long, room("an")), ["an", "extraordinary", "day"]);
    assert_eq!(wrap("extraordinary day", 1.0), ["extraordinary", "day"]);
    assert_eq!(wrap("", 100.0), [""; 0]);
    assert_eq!(wrap("one\u{7} two", room("one two")), ["one\u{7} two"]);
}

#[test]
fn text_fits_the_width_it_was_measured_at() {
    let font = font();
    let text = "The well is dry. Come back after the rain.";
    for size in (16..400).map(|size| size as f32 / 7.0) {
        let width = font.measure(text, size).width;
        assert_eq!(font.wrap(text, size, width).count(), 1, "at size {size}");
    }
}

#[test]
fn measures_follow_the_ink() {
    let font = font();
    let measure = |text| font.measure(text, 100.0);
    let (low, tall) = (measure("e"), measure("é"));
    assert!(tall.above > low.above + 10.0 && (tall.width - low.width).abs() < 1.0);
    let hanging = measure("a g");
    assert_eq!(hanging.below, measure("g").below);
    assert_eq!(hanging.height(), hanging.above + hanging.below);
    let space = measure(" ");
    assert!(space.width > 0.0 && space.height() == 0.0);
    assert_eq!(measure("a\tb\n"), measure("ab"), "control characters");
    assert!(font.line_height(100.0) >= measure("Ég").height());
}
