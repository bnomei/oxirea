//! The X11 host on a server of its own, so nothing touches the desktop of whoever runs this.

use super::*;
use std::env;
use std::ffi::{c_int, c_long, c_uint, c_ulong, CStr, CString};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::process::{Child, Command, Stdio};
use std::ptr;
use std::thread;
use x11_dl::xlib::{self, Xlib};
use x11_dl::xtest::Xf86vmode as XTest;

const SERVER: &str = "/usr/lib/xorg/Xorg";
const NEEDS: &str = "This test needs the packages libxi6 libxrandr2 libxtst6 locales uim-xim \
    xauth xserver-xorg-core xserver-xorg-video-dummy and the locale en_US.UTF-8";
/// Argument that makes this program only report why it cannot open a window.
const REFUSED: &str = "refused";
/// Refreshes per second of the screen in `xorg.conf`.
const RATE: f64 = 40.0;
/// Long enough to notice frames that should not happen.
const REST: Duration = Duration::from_millis(200);

// Codes from linux/input-event-codes.h.
const ONE: u32 = 2;
const W: u32 = 17;
const E: u32 = 18;
const LEFT_CONTROL: u32 = 29;
const A: u32 = 30;
const LEFT_SHIFT: u32 = 42;
const C: u32 = 46;
const LEFT_ALT: u32 = 56;
const LEFT: u32 = 105;
const LEFT_LOGO: u32 = 125;

const SHIFT: Modifiers = Modifiers {
    shift: true,
    ..PLAIN
};
const CONTROL: Modifiers = Modifiers {
    control: true,
    ..PLAIN
};
const ALT: Modifiers = Modifiers { alt: true, ..PLAIN };
const CONTROL_ALT: Modifiers = Modifiers {
    alt: true,
    ..CONTROL
};
const LOGO: Modifiers = Modifiers {
    logo: true,
    ..PLAIN
};

type Other = &'static Peer;

pub fn main() {
    if env::args().nth(1).as_deref() == Some(REFUSED) {
        let stage = oxirea::testkit::Stage::new(1.0, 1.0).err();
        return println!("{}, {stage:?}", refused(Ok(())));
    }
    // Neither the language nor the input method of whoever runs this.
    let locales = Command::new("locale").arg("-a").output().expect(NEEDS);
    let locales = String::from_utf8_lossy(&locales.stdout);
    assert!(locales.contains("en_US.utf8"), "{NEEDS}");
    env::set_var("LC_ALL", "en_US.UTF-8");
    env::remove_var("XMODIFIERS");
    let mut server = Server::start("main", &["+extension", "SECURITY"]);
    env::set_var("DISPLAY", &server.display);
    let peer: Other = Box::leak(Box::new(Peer::connect(&server.touch)));
    // The key codes of Linux, which a real keyboard brings along.
    succeed(
        "setxkbmap",
        &["-rules", "evdev", "-model", "pc105", "-layout", "us"],
    );
    run_all(
        peer,
        &[
            ("a window has a name, an icon and a size", window),
            ("the desktop's font resolution sets the scale", scale),
            ("a scene stands upright on the screen", drawing),
            ("the mouse hovers, drags and scrolls", mouse_moves),
            ("keys press, repeat and type", keys),
            ("a dead key joins the next letter", dead_key),
            ("losing focus lets go of everything", focus),
            ("two fingers keep their ids", fingers),
            ("other programs paste what the game copied", copying),
            ("the game pastes what others copied", pasting),
            ("the window changes its size", resizing),
            ("a window out of sight is suspended", hiding),
            ("a covered window paints itself again", covering),
            ("a game rests until something happens", resting),
            ("frames keep the pace of the display", pacing),
            ("a close request can be refused", closing),
            ("a failed start is reported", failed_start),
            ("a missing input method is replaced", missing_input_method),
            ("an input method in another program", input_method),
            ("a server that offers little is enough", untrusted),
            ("a system without graphics is reported", no_graphics),
        ],
    );
    peer.disconnect();
    server.process.wait().expect("the X server ends");
}

fn window(peer: Other) {
    let icon = Image::painted(2, 1, |at| match at.x < 1.0 {
        true => Color::rgb(0x11, 0x22, 0x33),
        false => Color::rgba(0xFF, 0, 0, 0x80),
    });
    let config = Config::new("Größe", 320, 200)
        .with_icon(icon.unwrap())
        .fullscreen();
    play(config, move |game| async move {
        let window = game.now().view as c_ulong;
        // No window manager runs here, so inspect the startup request itself.
        assert_eq!(
            peer.get(window, "_NET_WM_STATE"),
            Some((xlib::XA_ATOM, vec![peer.atom("_NET_WM_STATE_FULLSCREEN")]))
        );
        let title = "Größe".as_bytes().to_vec();
        let utf8 = peer.atom("UTF8_STRING");
        assert_eq!(peer.get(window, "_NET_WM_NAME"), Some((utf8, title)));
        let latin = b"Gr\xF6\xDFe".to_vec();
        let name = peer.get(window, "WM_NAME");
        assert_eq!(name, Some((xlib::XA_STRING, latin)));
        let class = "Größe\0Größe\0".as_bytes().to_vec();
        let found = peer.get(window, "WM_CLASS");
        assert_eq!(found, Some((xlib::XA_STRING, class)));
        let (kind, icon) = peer.get::<c_ulong>(window, "_NET_WM_ICON").unwrap();
        // Xlib extends the sign of what it reads.
        let icon: Vec<_> = icon.iter().map(|&item| item as u32).collect();
        assert_eq!(kind, xlib::XA_CARDINAL);
        assert_eq!(icon, [2, 1, 0xFF11_2233, 0x80FF_0000]);

        let screen = game.now().screen;
        assert_eq!((screen.size, screen.scale), (vec2(320.0, 200.0), 1.0));
        assert_eq!(screen.safe_area, screen.bounds());
        assert_eq!(peer.size(window), [320, 200]);
        assert!(!screen.focused);
        peer.focus(window);
        game.sees(&[Event::Focused(true)]).await;
        assert!(game.now().screen.focused);
    });
}

fn scale(peer: Other) {
    let resources = b"Xcursor.size:\t24\nXft.dpi:\t144\n";
    peer.set(peer.root, "RESOURCE_MANAGER", "STRING", resources);
    peer.sync();
    open(peer, move |game, window| async move {
        let screen = game.now().screen;
        assert_eq!((screen.size, screen.scale), (vec2(320.0, 200.0), 1.5));
        assert_eq!(peer.size(window), [480, 300]);
        peer.point(150, 75);
        peer.button(1, true);
        peer.button(1, false);
        let left = |phase| mouse(MouseButton::Left, phase, 100.0, 50.0);
        game.sees(&[PointerPhase::Hover, PointerPhase::Down, PointerPhase::Up].map(left))
            .await;
        peer.touch(1, TOUCH_BEGIN, 300.0, 150.0);
        peer.touch(1, TOUCH_END, 300.0, 150.0);
        let [down, up] = touches(&game).await;
        assert_eq!((down.1, down.2), (PointerPhase::Down, [200, 100]));
        assert_eq!((up.1, up.2), (PointerPhase::Up, [200, 100]));
        game.ask(|host| host.resize(400.0, 100.0));
        game.until(|| peer.size(window) == [600, 150]).await;
        game.until(|| game.now().screen.size == vec2(400.0, 100.0))
            .await;
    });
    peer.unset(peer.root, "RESOURCE_MANAGER");
    peer.sync();
}

fn drawing(peer: Other) {
    open(peer, move |game, _| async move {
        let green = Color::rgb(0, 200, 0);
        let mut scene = Scene::new();
        // The upper half of the panel is cut off. Counted from the bottom it would be the lower.
        let below = Group {
            clip: Some(Rect::new(0.0, 40.0, 320.0, 160.0)),
            ..Group::default()
        };
        scene.group(below, |scene| {
            scene.panel(Rect::new(20.0, 30.0, 100.0, 20.0), 0.0, green);
        });
        game.paint(RED);
        game.show(scene);
        game.until(|| peer.pixel(20, 40) == green).await;
        let corners = [(20, 40), (119, 40), (20, 49), (119, 49)];
        let around = [
            (20, 39),
            (19, 40),
            (120, 49),
            (20, 50),
            (20, 150),
            (20, 159),
        ];
        assert_eq!(corners.map(|(x, y)| peer.pixel(x, y)), [green; 4]);
        assert_eq!(around.map(|(x, y)| peer.pixel(x, y)), [RED; 6]);
    });
}

fn mouse_moves(peer: Other) {
    use MouseButton::{Left, Middle, Right};
    use PointerPhase::{Down, Hover, Leave, Move, Up};
    open(peer, move |game, _| async move {
        assert_eq!(game.now().mouse, None);
        peer.point(50, 60);
        game.sees(&[mouse(Left, Hover, 50.0, 60.0)]).await;
        assert_eq!(game.now().mouse, Some(vec2(50.0, 60.0)));
        peer.point(500, 60);
        game.sees(&[mouse(Left, Leave, 50.0, 60.0)]).await;
        assert_eq!(game.now().mouse, None);

        for (number, button) in [(1, Left), (2, Middle), (3, Right)] {
            peer.point(10, 20);
            peer.button(number, true);
            peer.point(30, 40);
            peer.button(number, false);
            game.sees(&[
                mouse(Left, Hover, 10.0, 20.0),
                mouse(button, Down, 10.0, 20.0),
                mouse(button, Move, 30.0, 40.0),
                mouse(button, Up, 30.0, 40.0),
            ])
            .await;
        }
        // Two buttons are two contacts.
        peer.button(1, true);
        peer.button(3, true);
        peer.point(31, 41);
        peer.button(1, false);
        peer.button(3, false);
        game.sees(&[
            mouse(Left, Down, 30.0, 40.0),
            mouse(Right, Down, 30.0, 40.0),
            mouse(Left, Move, 31.0, 41.0),
            mouse(Right, Move, 31.0, 41.0),
            mouse(Left, Up, 31.0, 41.0),
            mouse(Right, Up, 31.0, 41.0),
        ])
        .await;
        // The mouse leaves for good only once the button is up.
        peer.button(1, true);
        peer.point(500, 300);
        peer.button(1, false);
        game.sees(&[
            mouse(Left, Down, 31.0, 41.0),
            mouse(Left, Move, 500.0, 300.0),
            mouse(Left, Up, 500.0, 300.0),
            mouse(Left, Leave, 500.0, 300.0),
        ])
        .await;
        assert_eq!(game.now().mouse, None);

        peer.point(70, 80);
        game.sees(&[mouse(Left, Hover, 70.0, 80.0)]).await;
        // Eight is the button for going back, which games do not get.
        for button in [4, 5, 6, 7, 8] {
            peer.button(button, true);
            peer.button(button, false);
        }
        let scroll = |x, y| Event::Scroll {
            position: vec2(70.0, 80.0),
            delta: vec2(x, y),
        };
        game.sees(&[
            scroll(0.0, -40.0),
            scroll(0.0, 40.0),
            scroll(-40.0, 0.0),
            scroll(40.0, 0.0),
        ])
        .await;
    });
}

fn keys(peer: Other) {
    peer.type_with(LEFT, 0x20AC);
    open(peer, move |game, _| async move {
        peer.tap(A);
        game.sees(&tap(Key::A, PLAIN, "a")).await;
        for (code, held, with, text) in [
            (LEFT_SHIFT, Key::LeftShift, SHIFT, "!"),
            (LEFT_CONTROL, Key::LeftControl, CONTROL, ""),
            (LEFT_ALT, Key::LeftAlt, ALT, "1"),
            (LEFT_LOGO, Key::LeftLogo, LOGO, ""),
        ] {
            peer.key(code, true);
            peer.tap(ONE);
            peer.key(code, false);
            game.sees(&[key(held, true, PLAIN)]).await;
            game.sees(&tap(Key::Digit1, with, text)).await;
            game.sees(&[key(held, false, with)]).await;
        }
        // Some layouts type with both.
        peer.key(LEFT_CONTROL, true);
        peer.key(LEFT_ALT, true);
        peer.tap(ONE);
        peer.key(LEFT_ALT, false);
        peer.key(LEFT_CONTROL, false);
        game.sees(&[key(Key::LeftControl, true, PLAIN)]).await;
        game.sees(&[key(Key::LeftAlt, true, CONTROL)]).await;
        game.sees(&tap(Key::Digit1, CONTROL_ALT, "1")).await;
        game.sees(&[key(Key::LeftAlt, false, CONTROL_ALT)]).await;
        game.sees(&[key(Key::LeftControl, false, CONTROL)]).await;
        // The layout changes while the game runs.
        peer.type_with(C, 0xE4);
        peer.tap(C);
        game.sees(&tap(Key::C, PLAIN, "ä")).await;
        peer.type_with(C, u32::from('c'));
        peer.tap(LEFT);
        game.sees(&tap(Key::Left, PLAIN, "€")).await;
        peer.type_with(LEFT, 0xFF51);

        peer.repeat_after(50);
        peer.key(LEFT, true);
        game.sees(&[key(Key::Left, true, PLAIN)]).await;
        let again = Event::Key {
            key: Key::Left,
            pressed: true,
            repeat: true,
            modifiers: PLAIN,
        };
        game.sees(&[again.clone(), again.clone(), again.clone()])
            .await;
        peer.key(LEFT, false);
        peer.repeat_after(660);
        let (mut rest, up) = (Vec::new(), key(Key::Left, false, PLAIN));
        game.until(|| {
            rest.extend(game.events());
            rest.last() == Some(&up)
        })
        .await;
        rest.pop();
        assert!(rest.iter().all(|event| *event == again), "{rest:?}");
    });
}

fn dead_key(peer: Other) {
    peer.type_with(C, 0xFE51);
    open(peer, move |game, _| async move {
        // An acute accent, the letter it belongs to, and one without.
        for (code, name, text) in [(C, Key::C, ""), (E, Key::E, "é"), (E, Key::E, "e")] {
            peer.key(code, true);
            game.sees(&[key(name, true, PLAIN)]).await;
            // An input method may take its time, so the key stays down until then.
            if !text.is_empty() {
                game.sees(&[Event::Text(text.to_owned())]).await;
            }
            peer.key(code, false);
            game.sees(&[key(name, false, PLAIN)]).await;
        }
    });
    peer.type_with(C, u32::from('c'));
}

fn focus(peer: Other) {
    open(peer, move |game, window| async move {
        peer.point(20, 20);
        peer.button(1, true);
        peer.key(W, true);
        game.sees(&[
            mouse(MouseButton::Left, PointerPhase::Hover, 20.0, 20.0),
            mouse(MouseButton::Left, PointerPhase::Down, 20.0, 20.0),
            key(Key::W, true, PLAIN),
            Event::Text(String::from("w")),
        ])
        .await;
        peer.focus(0);
        game.sees(&[
            Event::Focused(false),
            key(Key::W, false, PLAIN),
            mouse(MouseButton::Left, PointerPhase::Cancel, 20.0, 20.0),
        ])
        .await;
        assert!(!game.now().screen.focused);
        peer.button(1, false);
        peer.key(W, false);
        peer.focus(window);
        peer.tap(W);
        peer.button(1, true);
        peer.button(1, false);
        game.sees(&[Event::Focused(true)]).await;
        game.sees(&tap(Key::W, PLAIN, "w")).await;
        game.sees(&[
            mouse(MouseButton::Left, PointerPhase::Down, 20.0, 20.0),
            mouse(MouseButton::Left, PointerPhase::Up, 20.0, 20.0),
        ])
        .await;
        // A window manager that looks at a shortcut takes the keyboard for a moment.
        peer.grab_keyboard();
        peer.tap(A);
        game.sees(&tap(Key::A, PLAIN, "a")).await;
    });
}

fn fingers(peer: Other) {
    use PointerPhase::{Down, Move, Up};
    open(peer, move |game, _| async move {
        for (finger, step, x, y) in [
            (1, TOUCH_BEGIN, 40.0, 50.0),
            (2, TOUCH_BEGIN, 200.0, 60.0),
            (1, TOUCH_UPDATE, 45.0, 55.0),
            (2, TOUCH_UPDATE, 210.0, 70.0),
            (1, TOUCH_END, 45.0, 55.0),
            (2, TOUCH_UPDATE, 220.0, 80.0),
            // A finger keeps its window when it slides off the edge.
            (2, TOUCH_UPDATE, 500.0, 300.0),
            (2, TOUCH_END, 500.0, 300.0),
        ] {
            peer.touch(finger, step, x, y);
        }
        let seen: [_; 8] = touches(&game).await;
        let (first, second) = (seen[0].0, seen[1].0);
        assert_ne!(first, second);
        assert_eq!(
            seen,
            [
                (first, Down, [40, 50]),
                (second, Down, [200, 60]),
                (first, Move, [45, 55]),
                (second, Move, [210, 70]),
                (first, Up, [45, 55]),
                (second, Move, [220, 80]),
                (second, Move, [500, 300]),
                (second, Up, [500, 300]),
            ]
        );
    });
}

fn copying(peer: Other) {
    open(peer, move |game, _| async move {
        const TEXT: &str = "von Oxirea: ü";
        game.ask(|host| host.copy(TEXT));
        game.next_frame().await;
        let (utf8, targets) = (peer.atom("UTF8_STRING"), peer.atom("TARGETS"));
        let answer = peer.atom("ANSWER");
        let text = Some((utf8, TEXT.as_bytes().to_vec()));

        peer.request(peer.window, "UTF8_STRING", "ANSWER");
        game.until(|| peer.answered(answer)).await;
        assert_eq!(peer.get(peer.window, "ANSWER"), text);
        // Old programs name no property and look for one called like the target.
        peer.request(peer.window, "UTF8_STRING", "");
        game.until(|| peer.answered(utf8)).await;
        assert_eq!(peer.get(peer.window, "UTF8_STRING"), text);
        peer.request(peer.window, "TARGETS", "ANSWER");
        game.until(|| peer.answered(answer)).await;
        let known = Some((xlib::XA_ATOM, vec![targets, utf8]));
        assert_eq!(peer.get(peer.window, "ANSWER"), known);
        peer.request(peer.window, "image/png", "ANSWER");
        game.until(|| peer.answered(0)).await;

        // A program that is gone before its answer comes does not take the game with it.
        let brief = peer.create_window();
        peer.request(brief, "UTF8_STRING", "ANSWER");
        peer.destroy_window(brief);
        game.ask(Host::request_paste);
        game.sees(&[Event::Pasted(Some(TEXT.to_owned()))]).await;
    });
}

fn pasting(peer: Other) {
    open(peer, move |game, _| async move {
        game.ask(Host::request_paste);
        game.sees(&[Event::Pasted(None)]).await;

        game.ask(|host| host.copy("mine"));
        game.next_frame().await;
        peer.own_clipboard(true);
        for (kind, text) in [
            ("UTF8_STRING", Some("andere größe")),
            // Announces a text in pieces.
            ("INCR", None),
            // Refuses.
            ("", None),
        ] {
            game.ask(Host::request_paste);
            game.until(|| peer.offer(kind, text.unwrap_or("9999")))
                .await;
            game.sees(&[Event::Pasted(text.map(String::from))]).await;
        }
        // The game copies in the very moment another program did, and hears of its loss late.
        game.ask(|host| host.copy("first"));
        game.next_frame().await;
        peer.own_clipboard(true);
        game.ask(|host| host.copy("last"));
        game.next_frame().await;
        game.ask(Host::request_paste);
        game.sees(&[Event::Pasted(Some(String::from("last")))])
            .await;
        // What the game once copied is gone when the clipboard is emptied.
        peer.own_clipboard(true);
        peer.own_clipboard(false);
        game.ask(Host::request_paste);
        game.sees(&[Event::Pasted(None)]).await;
    });
}

fn resizing(peer: Other) {
    open(peer, move |game, window| async move {
        let green = Color::rgb(0, 200, 0);
        game.paint(green);
        game.until(|| peer.pixel(310, 190) == green).await;
        // Every step has to wake the game.
        game.flow(Flow::Wait);
        game.ask(|host| host.resize(500.0, 300.0));
        game.until(|| game.now().screen.size == vec2(500.0, 300.0))
            .await;
        assert_eq!(peer.size(window), [500, 300]);
        peer.resize(window, 640, 100);
        game.until(|| game.now().screen.size == vec2(640.0, 100.0))
            .await;
        assert_eq!(game.now().screen.safe_area, game.now().screen.bounds());
        game.flow(Flow::Continue);
        game.until(|| peer.pixel(630, 90) == green).await;
        assert_eq!(peer.pixel(310, 190), Color::BLACK, "outside the window");
    });
}

fn hiding(peer: Other) {
    open(peer, move |game, window| async move {
        let blue = Color::rgb(0, 0, 200);
        game.paint(blue);
        game.until(|| peer.pixel(100, 100) == blue).await;
        peer.focus(0);
        game.sees(&[Event::Focused(false)]).await;
        peer.map(window, false);
        game.sees(&[Event::Suspended]).await;
        assert_eq!(peer.pixel(100, 100), Color::BLACK, "nothing to see");
        peer.map(window, true);
        game.sees(&[Event::Resumed]).await;
        game.until(|| peer.pixel(100, 100) == blue).await;
        peer.focus(window);
        game.sees(&[Event::Focused(true)]).await;

        let state = |name| peer.set(window, "_NET_WM_STATE", "ATOM", &[peer.atom(name)]);
        state("_NET_WM_STATE_FULLSCREEN");
        peer.point(100, 100);
        let left = |phase| mouse(MouseButton::Left, phase, 100.0, 100.0);
        game.sees(&[left(PointerPhase::Hover)]).await;
        for shown in [Some("_NET_WM_STATE_FULLSCREEN"), None] {
            peer.button(1, true);
            peer.key(W, true);
            game.sees(&[left(PointerPhase::Down), key(Key::W, true, PLAIN)])
                .await;
            game.sees(&[Event::Text(String::from("w"))]).await;
            state("_NET_WM_STATE_HIDDEN");
            game.sees(&[Event::Suspended, key(Key::W, false, PLAIN)])
                .await;
            game.sees(&[left(PointerPhase::Cancel)]).await;
            // Neither input nor a wake-up makes a frame until the window is back.
            let (frames, busy) = (game.frames(), busy());
            game.ask(|host| host.waker().wake());
            peer.button(1, false);
            peer.key(W, false);
            peer.key(A, true);
            // Delay the resume request on the peer's connection, not the host's event loop.
            peer.key_later(A, false, REST);
            match shown {
                Some(name) => state(name),
                None => peer.unset(window, "_NET_WM_STATE"),
            }
            game.sees(&[key(Key::W, false, PLAIN)]).await;
            assert_eq!(game.frames(), frames + 1);
            assert_rested_since(busy);
            game.sees(&tap(Key::A, PLAIN, "a")).await;
            game.sees(&[Event::Resumed]).await;
            assert_eq!(game.frames(), frames + 1, "all in one frame");
        }
    });
}

fn covering(peer: Other) {
    open(peer, move |game, _| async move {
        let blue = Color::rgb(0, 0, 200);
        game.paint(blue);
        game.until(|| peer.pixel(10, 10) == blue).await;
        game.flow(Flow::Wait);
        peer.map(peer.window, true);
        peer.map(peer.window, false);
        assert_eq!(peer.pixel(10, 10), RED, "the picture is lost");
        game.next_frame().await;
        game.flow(Flow::Continue);
        game.until(|| peer.pixel(10, 10) == blue).await;
    });
}

fn resting(peer: Other) {
    open(peer, move |game, _| async move {
        let busy = busy();
        game.flow(Flow::Wait);
        game.ask(|host| {
            let waker = host.waker();
            thread::spawn(move || {
                thread::sleep(REST);
                waker.wake();
            });
        });
        for reason in ["the wake-up", "the end of the wait"] {
            let before = game.now().time.elapsed;
            game.next_frame().await;
            let rest = game.now().time.elapsed - before;
            assert!(rest > 0.9 * REST.as_secs_f64(), "{rest} s until {reason}");
            game.flow(Flow::WaitFor(REST));
        }
        assert_rested_since(busy);
    });
}

fn pacing(peer: Other) {
    open(peer, move |game, _| async move {
        // A mouse that never stops, then a game that always has something new to show.
        // Half a refresh of painting counts as waiting for the display, hence the lower limit.
        for (flow, paints, least) in [(Flow::Wait, false, 19.0), (Flow::Continue, true, 9.0)] {
            let start = game.now().time.elapsed;
            game.flow(flow);
            for step in 0..20u8 {
                peer.point(10 + c_int::from(step), 10);
                if paints {
                    game.paint(Color::rgb(step, 0, 0));
                }
                game.next_frame().await;
            }
            game.events();
            let refreshes = (game.now().time.elapsed - start) * RATE;
            assert!(refreshes > least, "20 frames in {refreshes} refreshes");
        }
        // A driver that waits for the display makes frames long. Nobody waits a second time.
        let mut shade = 0;
        game.until(|| {
            shade ^= 1;
            game.paint(Color::rgb(0, 0, shade));
            thread::sleep(Duration::from_millis(15));
            f64::from(game.now().time.delta) * RATE < 0.9
        })
        .await;
        peer.sync();
        game.next_frame().await;
        game.events();
    });
}

fn closing(peer: Other) {
    open(peer, move |game, window| async move {
        // A question that is none about closing.
        peer.tell(window, "_NET_WM_PING");
        peer.sync();
        game.next_frame().await;
        peer.tell(window, "WM_DELETE_WINDOW");
        game.sees(&[Event::CloseRequested]).await;
        game.ask(Host::keep_open);
        game.next_frame().await;
        game.next_frame().await;
        peer.tell(window, "WM_DELETE_WINDOW");
        game.sees(&[Event::CloseRequested]).await;
        game.ends().await;
    });
}

fn failed_start(_: Other) {
    match refused(Err("no level".into())) {
        RunError::Start(error) => assert_eq!(error.to_string(), "no level"),
        other => panic!("{other:?}"),
    }
}

fn missing_input_method(peer: Other) {
    // What a desktop leaves behind that names a program nobody started.
    with_env("XMODIFIERS", "@im=missing", || dead_key(peer));
}

fn input_method(peer: Other) {
    // It ends with its input, even when this test fails.
    let script = "uim-xim --engine=direct --async & read _; kill $!";
    let mut program = Command::new("sh")
        .args(["-c", script])
        .env("XDG_RUNTIME_DIR", env!("CARGO_TARGET_TMPDIR"))
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    wait_for("uim-xim, from the package of that name");
    while !peer.reaches_input_method(c"@im=uim") {
        thread::sleep(Duration::from_millis(5));
    }
    with_env("XMODIFIERS", "@im=uim", || dead_key(peer));
    program.wait().unwrap();
}

fn untrusted(peer: Other) {
    let cookie = concat!(env!("CARGO_TARGET_TMPDIR"), "/untrusted");
    fs::write(cookie, "").unwrap();
    let display = env::var("DISPLAY").unwrap();
    let grant = ["-q", "-f", cookie, "generate", &display, ".", "untrusted"];
    succeed("xauth", &grant);
    with_env("XAUTHORITY", cookie, || {
        open(peer, move |game, _| async move {
            peer.tap(A);
            game.sees(&tap(Key::A, PLAIN, "a")).await;
            peer.point(20, 30);
            game.sees(&[mouse(MouseButton::Left, PointerPhase::Hover, 20.0, 30.0)])
                .await;
        });
    });
}

fn no_graphics(_: Other) {
    let folder = concat!(env!("CARGO_TARGET_TMPDIR"), "/libraries");
    fs::create_dir_all(folder).unwrap();
    for name in ["libEGL.so.1", "libEGL.so"] {
        fs::write(format!("{folder}/{name}"), "damaged").unwrap();
    }
    let mut few_colors = Server::start("depth16", &["-depth", "16"]);
    for (name, value, reason) in [
        ("DISPLAY", "", "no X11 display"),
        ("DISPLAY", &few_colors.display, "no EGL configuration"),
        ("LD_LIBRARY_PATH", folder, "libEGL 1.5 is not available"),
        // What a machine without a driver looks like.
        ("__EGL_VENDOR_LIBRARY_DIRS", folder, "EGL offers no display"),
    ] {
        // EGL is loaded once per process, so each of them gets its own.
        let mut program = Command::new(env::current_exe().unwrap());
        let output = program.arg(REFUSED).env(name, value).output().unwrap();
        let answer = String::from_utf8_lossy(&output.stdout);
        let system = answer.starts_with("no window or graphics: ");
        assert!(system && answer.contains(reason), "{reason}: {output:?}");
    }
    few_colors.process.wait().expect("the X server ends");
}

/// Opens a window, gives it the focus as a window manager does, and runs the script.
fn open<S>(peer: Other, script: impl FnOnce(Game, c_ulong) -> S + 'static)
where
    S: Future<Output = ()> + 'static,
{
    peer.point(700, 500);
    peer.sync();
    play(Config::new("Test", 320, 200), move |game| async move {
        let window = game.now().view as c_ulong;
        peer.focus(window);
        game.sees(&[Event::Focused(true)]).await;
        script(game.clone(), window).await;
        // Time for events the script did not expect.
        game.flow(Flow::Continue);
        peer.sync();
        game.next_frame().await;
    });
}

/// Runs a program of the packages this test needs.
fn succeed(program: &str, arguments: &[&str]) {
    let status = Command::new(program).args(arguments).status();
    let status = status.unwrap_or_else(|error| panic!("{program}: {error}. {NEEDS}"));
    assert!(status.success(), "{program}: {status}");
}

/// What `run` answers when it cannot open a window or `start` fails.
fn refused(start: Result<(), StartError>) -> RunError {
    let game = |_: &mut Frame<'_>| -> Flow { panic!("a frame") };
    let result = oxirea::run(Config::new("Test", 320, 200), move |_| start.map(|()| game));
    result.expect_err("nothing to run")
}

/// Runs `then` with another value for an environment variable.
fn with_env(name: &str, value: &str, then: impl FnOnce()) {
    let before = env::var_os(name);
    env::set_var(name, value);
    then();
    match before {
        Some(before) => env::set_var(name, before),
        None => env::remove_var(name),
    }
}

/// Waits for this many steps of fingers. Positions are rounded, because the touchscreen's own
/// units do not match pixels.
async fn touches<const N: usize>(game: &Game) -> [(u64, PointerPhase, [i32; 2]); N] {
    let mut seen = Vec::new();
    game.until(|| {
        seen.extend(game.events().into_iter().map(|event| match event {
            Event::Pointer(Pointer {
                id: PointerId::Touch(id),
                phase,
                position,
            }) => (id, phase, position.round().as_ivec2().to_array()),
            other => panic!("{other:?} is no finger"),
        }));
        seen.len() >= N
    })
    .await;
    seen.try_into().expect("no more than that")
}

/// Processor time of this thread, in hundredths of a second.
fn busy() -> u64 {
    let stat = fs::read_to_string("/proc/thread-self/stat").unwrap();
    let (_, numbers) = stat.rsplit_once(')').unwrap();
    let times = numbers.split_whitespace().skip(11).take(2);
    times.map(|time| time.parse::<u64>().unwrap()).sum()
}

/// A host that polls instead of sleeping would have used all of the [`REST`].
fn assert_rested_since(before: u64) {
    let used = busy() - before;
    assert!(used < 10, "{used}0 ms of work during a rest");
}

/// A private X server with a dummy screen and a virtual touchscreen. The last client
/// disconnecting shuts it down, so the main peer stays connected between scenarios.
struct Server {
    process: Child,
    display: String,
    /// Socket of its touchscreen.
    touch: String,
}

impl Server {
    fn start(name: &str, options: &[&str]) -> Self {
        let file = |kind| format!("{}/{name}.{kind}", env!("CARGO_TARGET_TMPDIR"));
        let (config, log, touch) = (file("conf"), file("log"), file("touch"));
        let text = include_str!("xorg.conf").replace("TOUCH_SOCKET", &touch);
        fs::write(&config, text).unwrap();
        let mut command = Command::new(SERVER);
        command
            .args(["-terminate", "-nolisten", "tcp", "-displayfd", "1"])
            .args(["-config", &config, "-logfile", &log])
            .args(options)
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut process = command
            .spawn()
            .unwrap_or_else(|error| panic!("{SERVER}: {error}. {NEEDS}"));
        let mut number = String::new();
        let mut output = BufReader::new(process.stdout.take().unwrap());
        output.read_line(&mut number).unwrap();
        assert!(!number.is_empty(), "no X server, see {log}. {NEEDS}");
        Self {
            process,
            display: format!(":{}", number.trim()),
            touch,
        }
    }
}

const RED: Color = Color::rgb(255, 0, 0);

// Steps of a finger, from X11/extensions/XI2.h.
const TOUCH_BEGIN: u32 = 18;
const TOUCH_UPDATE: u32 = 19;
const TOUCH_END: u32 = 20;

/// A second connection to the server. It moves the devices, and it plays the window manager and
/// the other programs.
///
/// Requests are sent at once, but only [`Peer::sync`] and answers wait for the server.
struct Peer {
    x: Xlib,
    test: XTest,
    display: *mut xlib::Display,
    root: c_ulong,
    /// A red window on top of the game's when mapped. It also owns and asks for the clipboard.
    window: c_ulong,
    touch: UnixStream,
}

// SAFETY of all calls below: `display` stays open for as long as the peer is used, only the main
// thread uses it, and pointers refer to live locals.
impl Peer {
    fn connect(touch: &str) -> Self {
        let x = Xlib::open().expect("libX11");
        let test = XTest::open().expect(NEEDS);
        // SAFETY: See above.
        let (display, root) = unsafe {
            let display = (x.XOpenDisplay)(ptr::null());
            assert!(!display.is_null(), "the server refuses connections");
            (display, (x.XDefaultRootWindow)(display))
        };
        let mut peer = Self {
            x,
            test,
            display,
            root,
            window: 0,
            touch: UnixStream::connect(touch).expect("the driver's socket"),
        };
        peer.window = peer.create_window();
        // Protocol 1.0 of xf86-input-inputtest-protocol.h, and the driver's answer.
        peer.tell_touchscreen(0, &[1, 0, 0, 0]);
        (&peer.touch).read_exact(&mut [0; 12]).expect("its version");
        peer
    }

    fn disconnect(&self) {
        // SAFETY: Nobody uses the peer afterwards.
        unsafe { (self.x.XCloseDisplay)(self.display) };
    }

    fn flush(&self) {
        // SAFETY: See above.
        unsafe { (self.x.XFlush)(self.display) };
    }

    /// Waits until the server has carried out everything so far.
    fn sync(&self) {
        // SAFETY: See above.
        unsafe { (self.x.XSync)(self.display, xlib::False) };
    }

    fn atom(&self, name: &str) -> c_ulong {
        let name = CString::new(name).unwrap();
        // SAFETY: See above.
        unsafe { (self.x.XInternAtom)(self.display, name.as_ptr(), xlib::False) }
    }

    /// Presses or releases the key with this code of the Linux kernel.
    fn key(&self, code: u32, down: bool) {
        self.key_later(code, down, Duration::ZERO);
    }

    /// The server waits this long before the key and everything sent after it.
    fn key_later(&self, code: u32, down: bool, delay: Duration) {
        let delay = delay.as_millis() as c_ulong;
        // SAFETY: See above.
        unsafe { (self.test.XTestFakeKeyEvent)(self.display, code + 8, down.into(), delay) };
        self.flush();
    }

    fn tap(&self, code: u32) {
        self.key(code, true);
        self.key(code, false);
    }

    /// Changes what a key types to one of the names in X11/keysymdef.h.
    fn type_with(&self, code: u32, symbol: u32) {
        let (code, mut symbol) = (code as c_int + 8, c_ulong::from(symbol));
        // SAFETY: See above.
        unsafe { (self.x.XChangeKeyboardMapping)(self.display, code, 1, &mut symbol, 1) };
        self.sync();
    }

    /// Milliseconds until a held key repeats.
    fn repeat_after(&self, delay: c_uint) {
        const CORE_KEYBOARD: c_uint = 0x100;
        // SAFETY: See above.
        unsafe { (self.x.XkbSetAutoRepeatRate)(self.display, CORE_KEYBOARD, delay, 40) };
        self.flush();
    }

    /// Moves the mouse to a pixel of the screen. The game's window sits in the top left corner.
    fn point(&self, x: c_int, y: c_int) {
        // SAFETY: See above.
        unsafe { (self.test.XTestFakeMotionEvent)(self.display, 0, x, y, 0) };
        self.flush();
    }

    fn button(&self, button: c_uint, down: bool) {
        // SAFETY: See above.
        unsafe { (self.test.XTestFakeButtonEvent)(self.display, button, down.into(), 0) };
        self.flush();
    }

    /// Moves a finger to a pixel of the screen.
    fn touch(&self, finger: u32, step: u32, x: f64, y: f64) {
        const AXIS: f64 = 65535.0;
        let mut event = [0; 1048];
        event[0..4].copy_from_slice(&finger.to_ne_bytes());
        event[4..8].copy_from_slice(&step.to_ne_bytes());
        // Values for the first two axes follow.
        event[12] = 0b11;
        event[24..32].copy_from_slice(&(x * AXIS / 800.0).to_ne_bytes());
        event[32..40].copy_from_slice(&(y * AXIS / 600.0).to_ne_bytes());
        self.tell_touchscreen(6, &event);
    }

    fn tell_touchscreen(&self, kind: u32, event: &[u8]) {
        let length = 8 + event.len() as u32;
        let header = [length.to_ne_bytes(), kind.to_ne_bytes()].concat();
        let message = [&header, event].concat();
        (&self.touch).write_all(&message).expect("the touchscreen");
    }

    /// Gives the keyboard to a window, or to nobody with zero.
    fn focus(&self, window: c_ulong) {
        let revert = xlib::RevertToNone;
        // SAFETY: See above.
        unsafe { (self.x.XSetInputFocus)(self.display, window, revert, xlib::CurrentTime) };
        self.flush();
    }

    /// Takes the keyboard away from everybody and gives it back.
    fn grab_keyboard(&self) {
        let (mode, now) = (xlib::GrabModeAsync, xlib::CurrentTime);
        // SAFETY: See above.
        unsafe {
            (self.x.XGrabKeyboard)(self.display, self.root, xlib::False, mode, mode, now);
            (self.x.XUngrabKeyboard)(self.display, now);
        }
        self.flush();
    }

    fn create_window(&self) -> c_ulong {
        let (root, red) = (self.root, 0xFF_0000);
        // SAFETY: See above.
        unsafe { (self.x.XCreateSimpleWindow)(self.display, root, 0, 0, 50, 50, 0, 0, red) }
    }

    fn destroy_window(&self, window: c_ulong) {
        // SAFETY: See above.
        unsafe { (self.x.XDestroyWindow)(self.display, window) };
        self.sync();
    }

    fn map(&self, window: c_ulong, visible: bool) {
        // SAFETY: See above.
        unsafe {
            match visible {
                true => (self.x.XMapRaised)(self.display, window),
                false => (self.x.XUnmapWindow)(self.display, window),
            }
        };
        self.flush();
    }

    fn resize(&self, window: c_ulong, width: c_uint, height: c_uint) {
        // SAFETY: See above.
        unsafe { (self.x.XResizeWindow)(self.display, window, width, height) };
        self.flush();
    }

    /// Pixels.
    fn size(&self, window: c_ulong) -> [c_int; 2] {
        // SAFETY: See above. Zeros are valid for this struct of numbers and pointers.
        let found = unsafe {
            let mut found: xlib::XWindowAttributes = std::mem::zeroed();
            (self.x.XGetWindowAttributes)(self.display, window, &mut found);
            found
        };
        [found.width, found.height]
    }

    /// What the screen shows.
    fn pixel(&self, x: c_int, y: c_int) -> Color {
        // SAFETY: See above. The image is checked and freed.
        let value = unsafe {
            let format = xlib::ZPixmap;
            let image = (self.x.XGetImage)(self.display, self.root, x, y, 1, 1, !0, format);
            assert!(!image.is_null(), "a pixel of the screen");
            let value = (self.x.XGetPixel)(image, 0, 0);
            (self.x.XDestroyImage)(image);
            value
        };
        Color::hex(value as u32)
    }

    /// Sends a message of the window manager. `WM_DELETE_WINDOW` is the button in the title bar.
    fn tell(&self, window: c_ulong, protocol: &str) {
        let mut data = xlib::ClientMessageData::new();
        data.set_long(0, self.atom(protocol) as c_long);
        let message = xlib::XClientMessageEvent {
            type_: xlib::ClientMessage,
            serial: 0,
            send_event: xlib::True,
            display: self.display,
            window,
            message_type: self.atom("WM_PROTOCOLS"),
            format: 32,
            data,
        };
        self.send(window, message.into());
    }

    fn send(&self, window: c_ulong, mut event: xlib::XEvent) {
        // SAFETY: See above.
        unsafe { (self.x.XSendEvent)(self.display, window, xlib::False, 0, &mut event) };
        self.flush();
    }

    /// Reads a property and its type. Items are bytes, or C longs for 32 bits.
    fn get<T: Copy>(&self, window: c_ulong, name: &str) -> Option<(c_ulong, Vec<T>)> {
        let name = self.atom(name);
        let (mut kind, mut format, mut length, mut rest) = (0, 0, 0, 0);
        let mut data = ptr::null_mut();
        // SAFETY: See above. Xlib allocates `length` items of the size that is asserted.
        unsafe {
            (self.x.XGetWindowProperty)(
                self.display,
                window,
                name,
                0,
                1024,
                xlib::False,
                xlib::AnyPropertyType as c_ulong,
                &mut kind,
                &mut format,
                &mut length,
                &mut rest,
                &mut data,
            );
            if data.is_null() {
                return None;
            }
            assert_eq!(format, bits::<T>());
            let items = std::slice::from_raw_parts(data.cast::<T>(), length as usize).to_vec();
            (self.x.XFree)(data.cast());
            Some((kind, items))
        }
    }

    fn set<T: Copy>(&self, window: c_ulong, name: &str, kind: &str, items: &[T]) {
        let (name, kind) = (self.atom(name), self.atom(kind));
        // SAFETY: See above. `bits` is how Xlib reads these items.
        unsafe {
            (self.x.XChangeProperty)(
                self.display,
                window,
                name,
                kind,
                bits::<T>(),
                xlib::PropModeReplace,
                items.as_ptr().cast(),
                items.len() as c_int,
            )
        };
        self.flush();
    }

    fn unset(&self, window: c_ulong, name: &str) {
        let name = self.atom(name);
        // SAFETY: See above.
        unsafe { (self.x.XDeleteProperty)(self.display, window, name) };
        self.flush();
    }

    /// Copies something, or empties the clipboard.
    fn own_clipboard(&self, own: bool) {
        let (clipboard, owner) = (self.atom("CLIPBOARD"), if own { self.window } else { 0 });
        // SAFETY: See above.
        unsafe { (self.x.XSetSelectionOwner)(self.display, clipboard, owner, xlib::CurrentTime) };
        self.sync();
    }

    /// Whether Xlib can talk to the input method with this name in the current language.
    fn reaches_input_method(&self, name: &CStr) -> bool {
        let none = ptr::null_mut();
        // SAFETY: See above. The connection is checked and closed.
        unsafe {
            (self.x.XSetLocaleModifiers)(name.as_ptr());
            let method = (self.x.XOpenIM)(self.display, none, ptr::null_mut(), ptr::null_mut());
            !method.is_null() && (self.x.XCloseIM)(method) != 0
        }
    }

    /// Hands `text` to a program that pastes, or refuses when `kind` is empty. Returns whether
    /// one had asked.
    fn offer(&self, kind: &str, text: &str) -> bool {
        let Some(event) = self.next_event(xlib::SelectionRequest) else {
            return false;
        };
        // SAFETY: The event has this type.
        let request = unsafe { event.selection_request };
        assert_eq!(request.target, self.atom("UTF8_STRING"));
        assert_eq!(request.property, self.atom("OXIREA_PASTED"));
        if !kind.is_empty() {
            self.set(request.requestor, "OXIREA_PASTED", kind, text.as_bytes());
        }
        let answer = xlib::XSelectionEvent {
            type_: xlib::SelectionNotify,
            serial: 0,
            send_event: xlib::True,
            display: self.display,
            requestor: request.requestor,
            selection: request.selection,
            target: request.target,
            property: if kind.is_empty() { 0 } else { request.property },
            time: request.time,
        };
        self.send(request.requestor, answer.into());
        true
    }

    /// Asks the owner of the clipboard to leave its contents in a property of `window`.
    fn request(&self, window: c_ulong, target: &str, property: &str) {
        let property = match property {
            "" => 0,
            name => self.atom(name),
        };
        let (clipboard, target) = (self.atom("CLIPBOARD"), self.atom(target));
        let now = xlib::CurrentTime;
        // SAFETY: See above.
        unsafe {
            (self.x.XConvertSelection)(self.display, clipboard, target, property, window, now)
        };
        self.flush();
    }

    /// Whether a request was answered, which has to name this property, or zero for a refusal.
    fn answered(&self, property: c_ulong) -> bool {
        let Some(event) = self.next_event(xlib::SelectionNotify) else {
            return false;
        };
        // SAFETY: The event has this type.
        assert_eq!(unsafe { event.selection.property }, property);
        true
    }

    fn next_event(&self, kind: c_int) -> Option<xlib::XEvent> {
        // SAFETY: See above. Zeros are a valid event.
        unsafe {
            let mut event = std::mem::zeroed();
            let found = (self.x.XCheckTypedEvent)(self.display, kind, &mut event);
            (found != xlib::False).then_some(event)
        }
    }
}

/// Size of an item on the wire, which is not its size in memory.
fn bits<T>() -> c_int {
    match size_of::<T>() {
        1 => 8,
        _ => 32,
    }
}
