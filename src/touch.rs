//! Matches pointer events to the hit areas registered by the previous frame's draws.
//!
//! Each contact retains its original zone and bounds until release or cancellation. The zone
//! under the pointer can change independently, for example when dragging between inventory slots.

use crate::{
    Camera, Canvas, Event, Input, Key, MouseButton, PointerId, PointerPhase, Rect, Scene, Time,
};
use glam::Vec2;

/// Release margin and drag threshold in window points.
const SLOP: f32 = 8.0;
/// Seconds until a still finger counts as holding.
const HOLD: f64 = 0.5;

/// One step of a touch or click, matched to the zone it began on.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Gesture<Z> {
    /// Zone where the press began, even if the pointer has since moved outside it.
    pub zone: Z,
    /// Gesture transition for this contact.
    pub kind: GestureKind,
    /// Pointer position in window points.
    pub at: Vec2,
    /// The topmost zone under `at` when the gesture was reported, such as a drop target.
    /// Later draws do not change pending gestures.
    pub over: Option<Z>,
    /// Identifies the contact, including simultaneous touches on the same zone.
    pub pointer: PointerId,
}

/// A gesture transition. Every [`GestureKind::Press`] is followed by exactly one
/// `Tap`, `Drop` or `Cancel`.
///
/// The press must hit the zone itself. For release, the original bounds expand by eight
/// window points on each side. Leaving this area on a tap zone rules out a new hold, but
/// returning still allows a tap.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum GestureKind {
    /// The finger or primary mouse button went down on a zone.
    Press,
    /// The pointer lifted within the release area without a drag or hold.
    Tap,
    /// The contact was still active after half a second without dragging or straying.
    /// Reported once per contact.
    Hold,
    /// Movement in window points on a drag zone. The first delta includes all movement
    /// from the press once the distance exceeds eight points. Later deltas start at the
    /// last reported position, including any final movement on release.
    Drag(Vec2),
    /// The pointer lifted anywhere after a drag, or within the release area after a hold.
    Drop,
    /// The contact was interrupted or ended outside the release area without dragging.
    /// Undo the effects of the press.
    Cancel,
}

/// Interaction values for a zone's visual feedback. All zero for an inactive zone.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct Feel {
    /// One while the mouse is over the zone or a contact that began there is active.
    pub hover: f32,
    /// One while a contact stays within the release area, or throughout contact on a drag
    /// zone. This can be one even when releasing would not tap.
    pub press: f32,
    /// Progress toward a hold, from zero to one. Dragging or straying resets it to zero.
    pub hold: f32,
}

/// Matches fingers and the primary mouse button to zones.
///
/// Each frame, call [`Touch::update`], react to [`Touch::gestures`], record a scene and show it
/// with [`Touch::draw`]. Call [`Touch::consume`] once the game has reacted; a game with a fixed
/// step does so inside a step, and gestures wait until one runs.
#[derive(Clone, Debug)]
pub struct Touch<Z> {
    gestures: Vec<Gesture<Z>>,
    contacts: Vec<Contact<Z>>,
    touched: Vec<Z>,
    keys: Vec<Key>,
    shown: Vec<Shown<Z>>,
    /// Whether `shown` was already matched against input, so the next drawing replaces it.
    read: bool,
    hovered: Option<Z>,
    now: f64,
    stirred: bool,
}

#[derive(Copy, Clone, Debug)]
struct Contact<Z> {
    id: PointerId,
    zone: Z,
    area: Rect,
    start: Vec2,
    at: Vec2,
    /// Position already reported through drags.
    told: Vec2,
    since: f64,
    drags: bool,
    dragged: bool,
    /// Whether the contact left a tap zone. Re-entry allows a tap, but not a hold.
    strayed: bool,
    held: bool,
    /// Whether the contact began after the last [`Touch::consume`].
    fresh: bool,
}

impl<Z> Contact<Z> {
    fn inside(&self) -> bool {
        self.area.inset(-SLOP).contains(self.at)
    }

    fn still(&self) -> bool {
        !self.dragged && !self.strayed
    }
}

/// A zone in window points.
#[derive(Copy, Clone, Debug)]
struct Shown<Z> {
    zone: Z,
    area: Rect,
    drags: bool,
    rank: (i32, u32),
}

impl<Z> Default for Touch<Z> {
    fn default() -> Self {
        Self {
            gestures: Vec::new(),
            contacts: Vec::new(),
            touched: Vec::new(),
            keys: Vec::new(),
            shown: Vec::new(),
            read: false,
            hovered: None,
            now: 0.0,
            stirred: false,
        }
    }
}

impl<Z: Copy + PartialEq> Touch<Z> {
    /// Draws `scene` and registers its zones for the next [`Touch::update`].
    ///
    /// The camera maps zone bounds to window points and clips them to its viewport. Later
    /// draws between updates take precedence over earlier ones. Within a draw, group order
    /// decides which zone is on top, with later zones winning ties.
    pub fn draw(&mut self, window: &mut Canvas<'_>, scene: &Scene<Z>, camera: Camera) {
        if std::mem::take(&mut self.read) {
            self.shown.clear();
        }
        let first = self.shown.len();
        for zone in &scene.zones {
            let corner = camera.to_canvas(zone.area.origin());
            let opposite = camera.to_canvas(zone.area.origin() + zone.area.size());
            let area = Rect::from_origin_size(corner, opposite - corner);
            if let Some(area) = area.intersection(&camera.viewport) {
                self.shown.push(Shown {
                    zone: zone.name,
                    area,
                    drags: zone.drags,
                    rank: zone.rank,
                });
            }
        }
        let shown = &mut self.shown[first..];
        if !shown.is_sorted_by_key(|shown| shown.rank) {
            shown.sort_unstable_by_key(|shown| shown.rank);
        }
        window.draw(scene, camera);
    }

    /// Processes one frame of events and advances hold detection using [`Time::elapsed`].
    ///
    /// Holds are checked after all events. A release in this update ends the contact before
    /// it can trigger a new hold, even if half a second has passed since the press.
    ///
    /// Without a [`Touch::draw`] since the last update, new presses cannot hit a zone.
    /// Existing contacts still receive events. Pending gestures survive updates until
    /// [`Touch::consume`].
    pub fn update(&mut self, input: &Input, time: Time) {
        if std::mem::replace(&mut self.read, true) {
            self.shown.clear();
        }
        self.now = time.elapsed;
        self.stirred = false;
        for event in input.events() {
            match event {
                Event::Key {
                    key,
                    pressed: true,
                    repeat: false,
                    ..
                } => self.keys.push(*key),
                Event::Pointer(pointer) => self.point(pointer.id, pointer.phase, pointer.position),
                _ => {}
            }
        }
        // Contacts that ended while this `Touch` was not updated, as on another screen.
        for index in (0..self.contacts.len()).rev() {
            let id = self.contacts[index].id;
            if !input.contacts().iter().any(|contact| contact.id == id) {
                self.end(index, GestureKind::Cancel);
            }
        }
        for index in 0..self.contacts.len() {
            let contact = &mut self.contacts[index];
            if contact.still() && !contact.held && self.now - contact.since >= HOLD {
                contact.held = true;
                let contact = *contact;
                self.report(&contact, GestureKind::Hold);
            }
        }
        self.hovered = input
            .mouse()
            .and_then(|at| self.hit(at))
            .map(|hit| hit.zone);
    }

    fn point(&mut self, id: PointerId, phase: PointerPhase, at: Vec2) {
        if matches!(
            id,
            PointerId::Mouse(MouseButton::Right | MouseButton::Middle)
        ) {
            return;
        }
        let known = self.contacts.iter().position(|contact| contact.id == id);
        match (phase, known) {
            (PointerPhase::Down, stale) => {
                if let Some(index) = stale {
                    self.end(index, GestureKind::Cancel);
                }
                let Some(hit) = self.hit(at) else {
                    return;
                };
                let contact = Contact {
                    id,
                    zone: hit.zone,
                    area: hit.area,
                    start: at,
                    at,
                    told: at,
                    since: self.now,
                    drags: hit.drags,
                    dragged: false,
                    strayed: false,
                    held: false,
                    fresh: true,
                };
                self.contacts.push(contact);
                self.touched.push(hit.zone);
                self.report(&contact, GestureKind::Press);
            }
            (PointerPhase::Move, Some(index)) => self.follow(index, at),
            (PointerPhase::Up, Some(index)) => {
                self.follow(index, at);
                let contact = &self.contacts[index];
                let kind = match (contact.dragged, contact.inside(), contact.held) {
                    (true, ..) | (_, true, true) => GestureKind::Drop,
                    (_, true, false) => GestureKind::Tap,
                    (_, false, _) => GestureKind::Cancel,
                };
                self.end(index, kind);
            }
            (PointerPhase::Cancel, Some(index)) => self.end(index, GestureKind::Cancel),
            _ => {}
        }
    }

    fn follow(&mut self, index: usize, at: Vec2) {
        let contact = &mut self.contacts[index];
        contact.at = at;
        contact.dragged |= contact.drags && at.distance(contact.start) > SLOP;
        contact.strayed |= !contact.drags && !contact.inside();
        let by = at - contact.told;
        if contact.dragged && by != Vec2::ZERO {
            contact.told = at;
            let contact = *contact;
            self.report(&contact, GestureKind::Drag(by));
        }
    }

    fn end(&mut self, index: usize, kind: GestureKind) {
        let contact = self.contacts.remove(index);
        self.report(&contact, kind);
    }

    fn report(&mut self, contact: &Contact<Z>, kind: GestureKind) {
        self.stirred = true;
        self.gestures.push(Gesture {
            zone: contact.zone,
            kind,
            at: contact.at,
            over: self.hit(contact.at).map(|hit| hit.zone),
            pointer: contact.id,
        });
    }

    fn hit(&self, at: Vec2) -> Option<Shown<Z>> {
        let topmost = self.shown.iter().rev();
        topmost.copied().find(|shown| shown.area.contains(at))
    }

    /// Everything that happened since the last [`Touch::consume`], oldest first.
    pub fn gestures(&self) -> &[Gesture<Z>] {
        &self.gestures
    }

    /// Whether `zone` was tapped since the last [`Touch::consume`].
    pub fn tapped(&self, zone: Z) -> bool {
        self.gestures
            .iter()
            .any(|gesture| gesture.zone == zone && gesture.kind == GestureKind::Tap)
    }

    /// Whether a contact that began on `zone` was active at any time since the last
    /// [`Touch::consume`]. This includes contacts carried over from the previous step and
    /// presses that ended in the same frame, but not drags that began on another zone.
    pub fn touched(&self, zone: Z) -> bool {
        self.touched.contains(&zone)
    }

    /// Whether a contact on `zone` survived a [`Touch::consume`] without dragging or straying.
    /// This does not require the half-second delay of [`GestureKind::Hold`].
    pub fn holding(&self, zone: Z) -> bool {
        self.contacts
            .iter()
            .any(|contact| contact.zone == zone && !contact.fresh && contact.still())
    }

    /// Whether a non-repeating key-down event for `key` arrived since the last
    /// [`Touch::consume`]. A later release does not erase it.
    pub fn pressed(&self, key: Key) -> bool {
        self.keys.contains(&key)
    }

    /// The topmost zone under the mouse at the last [`Touch::update`].
    pub fn hovered(&self) -> Option<Z> {
        self.hovered
    }

    /// Visual feedback from the oldest active contact on `zone`, or just the mouse hover
    /// when there is no such contact.
    pub fn feel(&self, zone: Z) -> Feel {
        let Some(contact) = self.contacts.iter().find(|contact| contact.zone == zone) else {
            return Feel {
                hover: f32::from(self.hovered == Some(zone)),
                ..Feel::default()
            };
        };
        let held = if contact.still() {
            ((self.now - contact.since) / HOLD).min(1.0) as f32
        } else {
            0.0
        };
        Feel {
            hover: 1.0,
            press: f32::from(contact.drags || contact.inside()),
            hold: held,
        }
    }

    /// Whether the last update produced a gesture or a contact is still active. Continue
    /// updates and drawing while true to detect holds and animate pressed zones. Pending
    /// gestures from earlier updates alone do not keep this true.
    pub fn moving(&self) -> bool {
        self.stirred || !self.contacts.is_empty()
    }

    /// Clears pending gestures and key presses while retaining active contacts.
    ///
    /// Call this after a simulation step reads input. If no step runs, skip this call so a
    /// press and release between steps remain observable.
    pub fn consume(&mut self) {
        self.gestures.clear();
        self.keys.clear();
        self.touched.clear();
        for contact in &mut self.contacts {
            contact.fresh = false;
            self.touched.push(contact.zone);
        }
    }
}
