//! Motion (opening.md, section 6): what moves, how long and on which
//! curve, in one place (the mockup's motion CSS); the monotonic clock it
//! runs on ([`Pace`]); each movement's progress, on iced's `Animation`
//! ([`Tween`]); where a part stands at a point of its movement ([`Pose`]);
//! and [`Moving`], which draws a part where its pose says. With the
//! desktop's reduced motion, nothing here is used: every change shows its
//! end at once.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{self, Tree, Widget};
use iced::advanced::{Clipboard, Shell, overlay, renderer};
use iced::animation::{Animation, Easing};
use iced::{Border, Color, Element, Event, Length, Padding, Rectangle, Size, Vector, mouse};

/// A row leaving (`.row.leaving`): it slides and fades, then its height
/// closes.
pub const LEAVE: Duration = Duration::from_millis(280);
/// The part of [`LEAVE`] spent sliding (the `leave` keyframes' 55 %).
const LEAVE_SLIDE: f32 = 0.55;
/// A fold archived whole: its mails fold up (`.fold.leaving .fitems`)...
pub const FOLD_UP: Duration = Duration::from_millis(160);
/// ...then, from this far in, its card leaves as a row does
/// (`.fold.leaving`, `foldout .3s .14s`).
pub const FOLD_DELAY: Duration = Duration::from_millis(140);
pub const FOLD_LEAVE: Duration = Duration::from_millis(300);
/// The part of [`FOLD_LEAVE`] spent sliding (the `foldout` keyframes' 50 %).
const FOLD_SLIDE: f32 = 0.5;
/// A row arriving: new mail, Plus tard's return (`.row.fresh`).
pub const ARRIVE: Duration = Duration::from_millis(320);
/// A row brought back by an undo, from where it went (`.row.returning`).
pub const RETURN: Duration = Duration::from_millis(300);
/// Either one's ground, in the account's colour, fading (`fresh`).
pub const GLOW: Duration = Duration::from_millis(1200);
/// A sheet (`.sheet`'s `fadein`).
pub const SHEET: Duration = Duration::from_millis(180);
/// A toast, an outbox bar (`rise`).
pub const RISE: Duration = Duration::from_millis(200);
/// "Envoi incertain"'s dot, once in and out (`breath 1s infinite`).
pub const BREATH: Duration = Duration::from_millis(1000);

/// How far a leaving row slides right, and a returning one comes from.
pub const SLIDE: f32 = 32.0;
/// How far above its place an arriving row starts.
pub const DROP: f32 = 8.0;
/// How far above its place a sheet starts.
pub const SHEET_DROP: f32 = 4.0;
/// How far below its place a toast or a bar starts.
pub const RISE_BY: f32 = 10.0;
/// How faint the breathing dot gets, halfway (`breath`'s 50 %).
const BREATH_LOW: f32 = 0.35;

/// The mockup's timing functions, as CSS defines them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Curve {
    Linear,
    /// `cubic-bezier(.4,0,1,1)`: what leaves, speeding up.
    Accelerate,
    /// `cubic-bezier(.2,.9,.25,1)`: what comes, quick then settling.
    Settle,
    /// CSS's `ease-in`, `cubic-bezier(.42,0,1,1)`.
    EaseIn,
    /// CSS's `ease-out`, `cubic-bezier(0,0,.58,1)`.
    EaseOut,
    /// CSS's `ease`, `cubic-bezier(.25,.1,.25,1)`.
    Ease,
}

impl Curve {
    /// Its value at `x`, from 0 to 1.
    pub fn at(self, x: f32) -> f32 {
        let x = x.clamp(0.0, 1.0);
        match self {
            Curve::Linear => x,
            Curve::Accelerate => bezier([0.4, 0.0, 1.0, 1.0], x),
            Curve::Settle => bezier([0.2, 0.9, 0.25, 1.0], x),
            Curve::EaseIn => bezier([0.42, 0.0, 1.0, 1.0], x),
            Curve::EaseOut => bezier([0.0, 0.0, 0.58, 1.0], x),
            Curve::Ease => bezier([0.25, 0.1, 0.25, 1.0], x),
        }
    }
}

/// CSS's `cubic-bezier(x1, y1, x2, y2)` at `x`: the curve's `t` where its
/// x is `x` (Newton's steps, then halving), and its y there.
fn bezier([x1, y1, x2, y2]: [f32; 4], x: f32) -> f32 {
    let along = |a: f32, b: f32, t: f32| {
        let u = 1.0 - t;
        3.0 * u * u * t * a + 3.0 * u * t * t * b + t * t * t
    };
    let slope = |a: f32, b: f32, t: f32| {
        let u = 1.0 - t;
        3.0 * u * u * a + 6.0 * u * t * (b - a) + 3.0 * t * t * (1.0 - b)
    };
    let mut t = x;
    for _ in 0..8 {
        let error = along(x1, x2, t) - x;
        if error.abs() < 1e-5 {
            return along(y1, y2, t);
        }
        let d = slope(x1, x2, t);
        if d.abs() < 1e-6 {
            break;
        }
        t = (t - error / d).clamp(0.0, 1.0);
    }
    let (mut low, mut high) = (0.0f32, 1.0f32);
    t = x;
    for _ in 0..30 {
        let at = along(x1, x2, t);
        if (at - x).abs() < 1e-5 {
            break;
        }
        if at < x {
            low = t;
        } else {
            high = t;
        }
        t = (low + high) / 2.0;
    }
    along(y1, y2, t)
}

/// The monotonic clock motion runs on: the system's, or a test's, moved by
/// hand (opening.md section 6.5: "on a test clock").
#[derive(Debug, Clone, Default)]
pub struct Pace(Option<Arc<Mutex<Instant>>>);

impl Pace {
    /// The system's monotonic clock.
    pub fn system() -> Pace {
        Pace(None)
    }

    /// A clock that stands still until [`Pace::advance`] moves it.
    pub fn manual() -> Pace {
        Pace(Some(Arc::new(Mutex::new(Instant::now()))))
    }

    pub fn now(&self) -> Instant {
        match &self.0 {
            None => Instant::now(),
            Some(at) => *at.lock().unwrap_or_else(PoisonError::into_inner),
        }
    }

    /// A manual clock moved on by `by`; the system's cannot be.
    pub fn advance(&self, by: Duration) {
        if let Some(at) = &self.0 {
            let mut at = at.lock().unwrap_or_else(PoisonError::into_inner);
            *at += by;
        }
    }
}

/// What each part that moves keeps: the clock, whether movements start at
/// all (the desktop asked for motion; not with reduced motion, nor before
/// the desktop said), and whether what turns or shrinks by itself is still
/// (reduced motion: spinners, countdowns, the breathing dot).
#[derive(Debug, Clone, Default)]
pub struct Motion {
    pub pace: Pace,
    pub moves: bool,
    pub still: bool,
}

impl Motion {
    pub fn now(&self) -> Instant {
        self.pace.now()
    }

    /// A movement of `length` from now; none without motion.
    pub fn start(&self, length: Duration) -> Option<Tween> {
        self.moves.then(|| Tween::start(length, self.now()))
    }
}

/// One movement's progress, from 0 to 1 over its time, linear: its
/// [`Pose`] applies the curve. On iced's `Animation`, so a movement turned
/// back halfway (an undo during a leave) goes back from where it is.
#[derive(Debug, Clone)]
pub struct Tween(Animation<bool>);

impl Tween {
    /// A movement of `length` starting `at`.
    pub fn start(length: Duration, at: Instant) -> Tween {
        Tween(
            Animation::new(false)
                .duration(length)
                .easing(Easing::Linear)
                .go(true, at),
        )
    }

    /// Where it is at `now`.
    pub fn at(&self, now: Instant) -> f32 {
        self.0.interpolate(0.0, 1.0, now)
    }

    /// Whether it still moves at `now`.
    pub fn moving(&self, now: Instant) -> bool {
        self.0.is_animating(now)
    }

    /// Turned back toward its start, from where it is at `now`.
    pub fn back(&mut self, now: Instant) {
        self.0.go_mut(false, now);
    }

    /// Going back toward its start.
    pub fn going_back(&self) -> bool {
        !self.0.value()
    }
}

/// Where a part stands, at a point of its movement: moved by `x` and `y`,
/// at `opacity`, with `height` of its own height kept.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pose {
    pub x: f32,
    pub y: f32,
    pub opacity: f32,
    pub height: f32,
}

impl Pose {
    /// In its place, whole.
    pub const REST: Pose = Pose {
        x: 0.0,
        y: 0.0,
        opacity: 1.0,
        height: 1.0,
    };

    /// Gone: nothing shows, no room kept.
    pub const GONE: Pose = Pose {
        x: SLIDE,
        y: 0.0,
        opacity: 0.0,
        height: 0.0,
    };

    pub fn offset(self) -> Vector {
        Vector::new(self.x, self.y)
    }

    pub fn is_rest(self) -> bool {
        self == Pose::REST
    }
}

/// The part of a movement between `from` and `to`, from 0 to 1.
fn span(u: f32, from: f32, to: f32) -> f32 {
    ((u - from) / (to - from)).clamp(0.0, 1.0)
}

/// A row leaving, `u` of [`LEAVE`] in: it slides [`SLIDE`] right and
/// fades, then its height closes.
pub fn leaving(u: f32) -> Pose {
    let slid = Curve::Accelerate.at(span(u, 0.0, LEAVE_SLIDE));
    let closed = Curve::Accelerate.at(span(u, LEAVE_SLIDE, 1.0));
    Pose {
        x: SLIDE * slid,
        y: 0.0,
        opacity: 1.0 - slid,
        height: 1.0 - closed,
    }
}

/// A fold archived whole, `u` of [`fold_length`] in: its mails' pose, then
/// its card's (its head and end), which leaves as a row does after
/// [`FOLD_DELAY`].
pub fn fold_leaving(u: f32) -> (Pose, Pose) {
    let ms = u * fold_length().as_secs_f32() * 1000.0;
    let up = Curve::EaseIn.at(span(ms, 0.0, millis(FOLD_UP)));
    let mails = Pose {
        x: 0.0,
        y: 0.0,
        opacity: 1.0 - up,
        height: 1.0 - up,
    };
    let v = span(
        ms,
        millis(FOLD_DELAY),
        millis(FOLD_DELAY) + millis(FOLD_LEAVE),
    );
    let slid = Curve::Accelerate.at(span(v, 0.0, FOLD_SLIDE));
    let closed = Curve::Accelerate.at(span(v, FOLD_SLIDE, 1.0));
    let card = Pose {
        x: SLIDE * slid,
        y: 0.0,
        opacity: 1.0 - slid,
        height: 1.0 - closed,
    };
    (mails, card)
}

/// The whole of a fold's leaving: its mails folded, then its card gone.
pub fn fold_length() -> Duration {
    FOLD_DELAY + FOLD_LEAVE
}

fn millis(d: Duration) -> f32 {
    d.as_secs_f32() * 1000.0
}

/// A row arriving, `u` of [`ARRIVE`] in: from [`DROP`] above, fading in.
pub fn arriving(u: f32) -> Pose {
    let p = Curve::Settle.at(u);
    Pose {
        x: 0.0,
        y: -DROP * (1.0 - p),
        opacity: p,
        height: 1.0,
    }
}

/// A row an undo brings back, `u` of [`RETURN`] in: from [`SLIDE`] right,
/// where it went, fading in.
pub fn returning(u: f32) -> Pose {
    let p = Curve::Settle.at(u);
    Pose {
        x: SLIDE * (1.0 - p),
        y: 0.0,
        opacity: p,
        height: 1.0,
    }
}

/// How much of the account's colour a fresh row's ground holds, `u` of
/// [`GLOW`] in: all of it, then none.
pub fn glow(u: f32) -> f32 {
    1.0 - Curve::EaseOut.at(u)
}

/// A sheet, `u` of [`SHEET`] in: from [`SHEET_DROP`] above, fading in.
pub fn sheet(u: f32) -> Pose {
    let p = Curve::EaseOut.at(u);
    Pose {
        x: 0.0,
        y: -SHEET_DROP * (1.0 - p),
        opacity: p,
        height: 1.0,
    }
}

/// A toast or an outbox bar, `u` of [`RISE`] in: from [`RISE_BY`] below,
/// fading in.
pub fn rising(u: f32) -> Pose {
    let p = Curve::Settle.at(u);
    Pose {
        x: 0.0,
        y: RISE_BY * (1.0 - p),
        opacity: p,
        height: 1.0,
    }
}

/// The breathing dot's opacity, `elapsed` after it started.
pub fn breath(elapsed: Duration) -> f32 {
    let u = (elapsed.as_millis() % BREATH.as_millis()) as f32 / millis(BREATH);
    let low = if u < 0.5 {
        Curve::Ease.at(u * 2.0)
    } else {
        Curve::Ease.at((1.0 - u) * 2.0)
    };
    1.0 - (1.0 - BREATH_LOW) * low
}

/// A fresh row's ground: the account's wash and its line, inside the row's
/// padding, fading as [`glow`] says.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Glow {
    pub ground: Color,
    pub line: Color,
    pub radius: f32,
    /// Where the row's own ground is inside the part.
    pub inset: Padding,
    /// Over the part rather than under it: a fold's card hides what is
    /// under it.
    pub over: bool,
}

/// `content` drawn where a [`Pose`] puts it: moved, faded by its ground's
/// colour laid over it, a glow under or over it.
pub struct Moving<'a, Message, Theme = iced::Theme, Renderer = iced::Renderer> {
    content: Element<'a, Message, Theme, Renderer>,
    offset: Vector,
    /// Laid over it, so that it fades into the ground it is drawn on.
    veil: Option<Color>,
    glow: Option<Glow>,
    /// What it draws past its bounds is cut: a fold's mail folding up.
    clip: bool,
    /// It takes no pointer: a row leaving.
    inert: bool,
}

/// `content`, still in its place until moved.
pub fn moving<'a, Message, Theme, Renderer>(
    content: impl Into<Element<'a, Message, Theme, Renderer>>,
) -> Moving<'a, Message, Theme, Renderer> {
    Moving {
        content: content.into(),
        offset: Vector::ZERO,
        veil: None,
        glow: None,
        clip: false,
        inert: false,
    }
}

impl<'a, Message, Theme, Renderer> Moving<'a, Message, Theme, Renderer> {
    /// Where `pose` puts it, over `ground`: moved, and faded to its
    /// opacity. Its height is its container's to keep.
    pub fn pose(mut self, pose: Pose, ground: Color) -> Self {
        self.offset = pose.offset();
        let veil = 1.0 - pose.opacity.clamp(0.0, 1.0);
        self.veil = (veil > 0.0).then_some(Color {
            a: ground.a * veil,
            ..ground
        });
        self
    }

    /// Its glow, `strength` of it (none at 0).
    pub fn glow(mut self, glow: Glow, strength: f32) -> Self {
        if strength > 0.0 {
            self.glow = Some(Glow {
                ground: glow.ground.scale_alpha(strength),
                line: glow.line.scale_alpha(strength),
                ..glow
            });
        }
        self
    }

    /// Moved by `offset`, as it is: what fades it is its look.
    pub fn offset(mut self, offset: Vector) -> Self {
        self.offset = offset;
        self
    }

    pub fn clip(mut self) -> Self {
        self.clip = true;
        self
    }

    pub fn inert(mut self) -> Self {
        self.inert = true;
        self
    }
}

impl<Message, Theme, Renderer> Widget<Message, Theme, Renderer>
    for Moving<'_, Message, Theme, Renderer>
where
    Renderer: iced::advanced::Renderer,
{
    // The content's own tree, as if unwrapped: a part keeps its state
    // (hover, a text's cut) whether it moves or not.
    fn tag(&self) -> widget::tree::Tag {
        self.content.as_widget().tag()
    }

    fn state(&self) -> widget::tree::State {
        self.content.as_widget().state()
    }

    fn children(&self) -> Vec<Tree> {
        self.content.as_widget().children()
    }

    fn diff(&self, tree: &mut Tree) {
        self.content.as_widget().diff(tree);
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content.as_widget_mut().layout(tree, renderer, limits)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn widget::Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(tree, layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        if self.inert {
            return;
        }
        self.content.as_widget_mut().update(
            tree,
            event,
            layout,
            cursor - self.offset,
            renderer,
            clipboard,
            shell,
            &(*viewport - self.offset),
        );
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        if self.inert {
            return mouse::Interaction::None;
        }
        self.content.as_widget().mouse_interaction(
            tree,
            layout,
            cursor - self.offset,
            &(*viewport - self.offset),
            renderer,
        )
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let moved = bounds + self.offset;
        let Some(shown) = moved.intersection(viewport) else {
            return;
        };
        let draw = |renderer: &mut Renderer| {
            renderer.with_translation(self.offset, |renderer| {
                let glow = |renderer: &mut Renderer, glow: &Glow| {
                    let inside = Rectangle {
                        x: bounds.x + glow.inset.left,
                        y: bounds.y + glow.inset.top,
                        width: bounds.width - glow.inset.left - glow.inset.right,
                        height: bounds.height - glow.inset.top - glow.inset.bottom,
                    };
                    renderer.fill_quad(
                        renderer::Quad {
                            bounds: inside,
                            border: Border::default()
                                .rounded(glow.radius)
                                .width(1.0)
                                .color(glow.line),
                            ..renderer::Quad::default()
                        },
                        glow.ground,
                    );
                };
                if let Some(under) = self.glow.as_ref().filter(|g| !g.over) {
                    glow(renderer, under);
                }
                self.content.as_widget().draw(
                    tree,
                    renderer,
                    theme,
                    style,
                    layout,
                    cursor - self.offset,
                    &(*viewport - self.offset),
                );
                if let Some(over) = self.glow.as_ref().filter(|g| g.over) {
                    glow(renderer, over);
                }
                if let Some(veil) = self.veil {
                    renderer.fill_quad(
                        renderer::Quad {
                            bounds,
                            ..renderer::Quad::default()
                        },
                        veil,
                    );
                }
            });
        };
        if self.clip {
            renderer.with_layer(shown, draw);
        } else {
            draw(renderer);
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        if self.inert {
            return None;
        }
        self.content.as_widget_mut().overlay(
            tree,
            layout,
            renderer,
            viewport,
            translation + self.offset,
        )
    }
}

impl<'a, Message, Theme, Renderer> From<Moving<'a, Message, Theme, Renderer>>
    for Element<'a, Message, Theme, Renderer>
where
    Message: 'a,
    Theme: 'a,
    Renderer: iced::advanced::Renderer + 'a,
{
    fn from(moving: Moving<'a, Message, Theme, Renderer>) -> Self {
        Element::new(moving)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_curves_run_from_zero_to_one_as_css_draws_them() {
        for curve in [
            Curve::Linear,
            Curve::Accelerate,
            Curve::Settle,
            Curve::EaseIn,
            Curve::EaseOut,
            Curve::Ease,
        ] {
            assert!(curve.at(0.0).abs() < 1e-3, "{curve:?}");
            assert!((curve.at(1.0) - 1.0).abs() < 1e-3, "{curve:?}");
            let mut last = 0.0;
            for i in 1..=20 {
                let y = curve.at(i as f32 / 20.0);
                assert!(y + 1e-4 >= last, "{curve:?} goes back at {i}");
                last = y;
            }
        }
        // What leaves starts slowly; what comes is mostly there at once.
        assert!(Curve::Accelerate.at(0.5) < 0.4);
        assert!(Curve::Settle.at(0.3) > 0.7);
        // CSS's `ease` at its middle, as browsers compute it.
        assert!((Curve::Ease.at(0.5) - 0.8024).abs() < 0.01);
    }

    #[test]
    fn a_leaving_row_slides_and_fades_then_closes() {
        assert_eq!(leaving(0.0), Pose::REST);
        let half = leaving(0.5);
        assert!(half.x > 0.0 && half.x < SLIDE);
        assert_eq!(half.height, 1.0, "its room kept while it slides");
        let slid = leaving(LEAVE_SLIDE);
        assert!((slid.x - SLIDE).abs() < 1e-3 && slid.opacity.abs() < 1e-3);
        assert!(leaving(0.8).height < 1.0);
        assert!(leaving(1.0).height.abs() < 1e-3);
    }

    #[test]
    fn a_fold_folds_up_then_leaves() {
        let (mails, card) = fold_leaving(0.3);
        assert!(mails.height < 1.0);
        assert_eq!(card, Pose::REST, "the card waits for its mails");
        let (mails, card) = fold_leaving(1.0);
        assert!(mails.height.abs() < 1e-3 && card.height.abs() < 1e-3);
    }

    #[test]
    fn a_tween_turned_back_goes_back_from_where_it_is() {
        let at = Instant::now();
        let mut tween = Tween::start(LEAVE, at);
        let half = at + LEAVE / 2;
        assert!((tween.at(half) - 0.5).abs() < 0.01);
        tween.back(half);
        assert!((tween.at(half) - 0.5).abs() < 0.01, "no jump");
        assert!(tween.at(half + LEAVE / 4) < 0.5);
        assert!(tween.at(half + LEAVE) < 1e-3);
        assert!(!tween.moving(half + LEAVE * 2));
    }

    #[test]
    fn the_dot_breathes_once_a_second() {
        assert!((breath(Duration::ZERO) - 1.0).abs() < 1e-3);
        assert!((breath(BREATH / 2) - BREATH_LOW).abs() < 1e-3);
        assert!((breath(BREATH) - 1.0).abs() < 1e-3);
    }

    #[test]
    fn a_manual_pace_moves_only_by_hand() {
        let pace = Pace::manual();
        let at = pace.now();
        assert_eq!(pace.now(), at);
        pace.advance(Duration::from_millis(16));
        assert_eq!(pace.now(), at + Duration::from_millis(16));
    }
}
