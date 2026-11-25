//! Chat effects (W11): an animation over the timeline when a message with an effect arrives live
//! (the `/confetti`, `/fireworks`, `/rainfall`, `/snowfall`, `/spaceinvaders` and `/hearts`
//! commands send one).
//!
//! A message starts an effect when its `msgtype` is the effect's, or its body holds one of the
//! effect's emoji (Element's rule). The room decides which messages count: live appends only, not
//! the backfill, and the setting and reduced motion are checked there. The overlay is a canvas over
//! the timeline area for [`DURATION`]: it draws at most [`MAX_PARTICLES`] particles, computed from
//! their age, and takes its time from the frames (`RedrawRequested`), never from the clock in
//! `draw`. It captures no event, so the timeline below keeps the mouse.

use std::f32::consts::TAU;
use std::time::{Duration, Instant};

use iced::widget::canvas::{self, Canvas};
use iced::{Color, Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, mouse, window};
use lattice_core::api::timeline::MessageKind;

use crate::theme;

/// How long an effect plays.
pub const DURATION: Duration = Duration::from_secs(3);

/// The most particles one effect draws.
pub const MAX_PARTICLES: usize = 200;

/// The longest frame step counted, in seconds: a stalled window does not jump the effect ahead.
const MAX_STEP: f32 = 0.1;

/// The effects a message can start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Confetti,
    Fireworks,
    Rainfall,
    Snowfall,
    SpaceInvaders,
    Hearts,
}

impl Kind {
    /// Every effect.
    pub const ALL: [Kind; 6] = [
        Kind::Confetti,
        Kind::Fireworks,
        Kind::Rainfall,
        Kind::Snowfall,
        Kind::SpaceInvaders,
        Kind::Hearts,
    ];

    /// The effect of a slash command name (without the slash), if it is one.
    pub fn from_command(name: &str) -> Option<Kind> {
        Self::ALL.into_iter().find(|kind| kind.command() == name)
    }

    /// The slash command name of the effect.
    pub fn command(self) -> &'static str {
        match self {
            Kind::Confetti => "confetti",
            Kind::Fireworks => "fireworks",
            Kind::Rainfall => "rainfall",
            Kind::Snowfall => "snowfall",
            Kind::SpaceInvaders => "spaceinvaders",
            Kind::Hearts => "hearts",
        }
    }

    /// The `msgtype` Element sends for the effect.
    pub fn msgtype(self) -> &'static str {
        match self {
            Kind::Confetti => "nic.custom.confetti",
            Kind::Fireworks => "nic.custom.fireworks",
            Kind::Rainfall => "io.element.effect.rainfall",
            Kind::Snowfall => "io.element.effect.snowfall",
            Kind::SpaceInvaders => "io.element.effects.space_invaders",
            Kind::Hearts => "io.element.effect.hearts",
        }
    }

    /// The emoji that start the effect when they are in a message body. The first one is sent by
    /// the commands.
    pub fn emojis(self) -> &'static [&'static str] {
        match self {
            Kind::Confetti => &["🎉", "🎊"],
            Kind::Fireworks => &["🎆"],
            Kind::Rainfall => &["🌧️", "⛈️", "🌦️"],
            Kind::Snowfall => &["❄", "🌨"],
            Kind::SpaceInvaders => &["👾", "🌌"],
            Kind::Hearts => &["💝"],
        }
    }

    /// The emoji a command appends to its message.
    pub fn emoji(self) -> &'static str {
        self.emojis().first().copied().unwrap_or_default()
    }
}

/// The effect a message starts, from its `msgtype` (only the kinds that keep one, see
/// [`MessageKind::Other`]) and its body. An effect starts when the `msgtype` is its own, or when
/// its body holds one of its emoji.
pub fn detect(msgtype: Option<&str>, body: &str) -> Option<Kind> {
    Kind::ALL.into_iter().find(|kind| {
        msgtype == Some(kind.msgtype()) || kind.emojis().iter().any(|emoji| body.contains(emoji))
    })
}

/// [`detect`] for the kind and body of a message as the core gives them.
pub fn detect_message(kind: &MessageKind, body: &str) -> Option<Kind> {
    let msgtype = match kind {
        MessageKind::Other { msgtype } => Some(msgtype.as_str()),
        _ => None,
    };
    detect(msgtype, body)
}

/// An effect to play. `id` tells one trigger from the next: a new id restarts the effect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Trigger {
    pub id: u64,
    pub kind: Kind,
}

/// The overlay of `trigger`, over the area it is placed in. It draws nothing once the effect is
/// over, and asks for frames only while it plays.
pub fn overlay<'a, M: 'a>(trigger: Trigger) -> Element<'a, M> {
    Canvas::new(ChatEffect { trigger })
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

/// The shape of a particle.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Shape {
    Dot,
    Square,
    Streak,
}

/// One particle. Its place is a closed form of its age, so drawing needs no state.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Particle {
    /// Where it starts, as fractions of the area (0 to 1, down from the top).
    x: f32,
    y: f32,
    /// Its speed, as fractions of the area per second.
    vx: f32,
    vy: f32,
    /// The pull on the vertical speed, as fractions per second squared (positive is down).
    gravity: f32,
    /// The side-to-side swing: amplitude (fraction of the width) and angular speed (radians/s).
    sway: f32,
    swing: f32,
    /// Seconds after the effect starts before it appears.
    delay: f32,
    /// Its size in logical pixels.
    size: f32,
    shape: Shape,
    color: Color,
}

impl Particle {
    /// Where the particle is `age` seconds after the effect started, as fractions of the area, and
    /// its opacity. `None` before it appears and once its life is over.
    fn at(&self, age: f32) -> Option<(f32, f32, f32)> {
        let life = DURATION.as_secs_f32() - self.delay;
        let t = age - self.delay;
        if t < 0.0 || t >= life {
            return None;
        }
        let x = self.x + self.vx * t + self.sway * (self.swing * t).sin();
        let y = self.y + self.vy * t + 0.5 * self.gravity * t * t;
        Some((x, y, 1.0 - t / life))
    }
}

/// A small deterministic generator (splitmix64): the same trigger always draws the same effect.
struct Rng(u64);

impl Rng {
    fn bits(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// A number in `[0, 1)`.
    fn unit(&mut self) -> f32 {
        (self.bits() >> 40) as f32 / (1u64 << 24) as f32
    }

    /// A number in `[low, high)`.
    fn range(&mut self, low: f32, high: f32) -> f32 {
        low + (high - low) * self.unit()
    }

    /// One of `colours`, or black when there are none.
    fn pick(&mut self, colours: &[Color]) -> Color {
        let index = (self.bits() % colours.len().max(1) as u64) as usize;
        colours.get(index).copied().unwrap_or(Color::BLACK)
    }
}

/// The colours of the effects: the decorative tokens of the active theme.
fn palette() -> [Color; 6] {
    let tokens = theme::active();
    let colors = &tokens.colors;
    [
        colors.text_decorative_1,
        colors.text_decorative_2,
        colors.text_decorative_3,
        colors.text_decorative_4,
        colors.text_decorative_5,
        colors.text_decorative_6,
    ]
}

/// The particles of `kind`, drawn from `seed`. Never more than [`MAX_PARTICLES`].
fn spawn(kind: Kind, seed: u64) -> Vec<Particle> {
    let mut rng = Rng(seed);
    let colours = palette();
    let mut particles = Vec::new();
    match kind {
        Kind::Confetti => {
            for _ in 0..120 {
                particles.push(Particle {
                    x: rng.range(0.0, 1.0),
                    y: rng.range(-0.1, 0.0),
                    vx: rng.range(-0.15, 0.15),
                    vy: rng.range(0.1, 0.35),
                    gravity: 0.4,
                    sway: 0.02,
                    swing: rng.range(3.0, 6.0),
                    delay: rng.range(0.0, 0.3),
                    size: rng.range(5.0, 9.0),
                    shape: Shape::Square,
                    color: rng.pick(&colours),
                });
            }
        }
        Kind::Fireworks => {
            // Five bursts half a second apart, each of 30 sparks thrown out in every direction.
            for burst in 0..5 {
                let (cx, cy) = (rng.range(0.15, 0.85), rng.range(0.15, 0.5));
                for _ in 0..30 {
                    let angle = rng.range(0.0, TAU);
                    let speed = rng.range(0.15, 0.4);
                    particles.push(Particle {
                        x: cx,
                        y: cy,
                        vx: speed * angle.cos(),
                        vy: speed * angle.sin(),
                        gravity: 0.25,
                        sway: 0.0,
                        swing: 0.0,
                        delay: burst as f32 * 0.5,
                        size: rng.range(3.0, 5.0),
                        shape: Shape::Dot,
                        color: rng.pick(&colours),
                    });
                }
            }
        }
        Kind::Rainfall => {
            for _ in 0..150 {
                particles.push(Particle {
                    x: rng.range(0.0, 1.0),
                    y: rng.range(-0.2, 0.0),
                    vx: -0.02,
                    vy: rng.range(0.6, 0.9),
                    gravity: 0.0,
                    sway: 0.0,
                    swing: 0.0,
                    delay: rng.range(0.0, 1.0),
                    size: rng.range(8.0, 12.0),
                    shape: Shape::Streak,
                    color: rng.pick(&colours),
                });
            }
        }
        Kind::Snowfall => {
            for _ in 0..120 {
                particles.push(Particle {
                    x: rng.range(0.0, 1.0),
                    y: rng.range(-0.1, 0.0),
                    vx: 0.0,
                    vy: rng.range(0.08, 0.16),
                    gravity: 0.0,
                    sway: rng.range(0.02, 0.05),
                    swing: rng.range(1.0, 3.0),
                    delay: rng.range(0.0, 1.5),
                    size: rng.range(3.0, 6.0),
                    shape: Shape::Dot,
                    color: rng.pick(&colours),
                });
            }
        }
        Kind::SpaceInvaders => {
            // Four rows of eight blocks, swaying in place.
            for row in 0..4 {
                for column in 0..8 {
                    particles.push(Particle {
                        x: 0.1 + column as f32 * 0.11,
                        y: 0.1 + row as f32 * 0.08,
                        vx: 0.0,
                        vy: 0.0,
                        gravity: 0.0,
                        sway: 0.04,
                        swing: 2.0,
                        delay: rng.range(0.0, 0.5),
                        size: 12.0,
                        shape: Shape::Square,
                        color: rng.pick(&colours),
                    });
                }
            }
        }
        Kind::Hearts => {
            for _ in 0..80 {
                particles.push(Particle {
                    x: rng.range(0.05, 0.95),
                    y: rng.range(0.8, 1.0),
                    vx: 0.0,
                    vy: rng.range(-0.35, -0.2),
                    gravity: 0.0,
                    sway: rng.range(0.02, 0.05),
                    swing: rng.range(2.0, 4.0),
                    delay: rng.range(0.0, 1.5),
                    size: rng.range(8.0, 14.0),
                    shape: Shape::Dot,
                    color: rng.pick(&colours),
                });
            }
        }
    }
    particles.truncate(MAX_PARTICLES);
    particles
}

/// The effect being played: its trigger id, its age and its particles.
struct Run {
    id: u64,
    /// Seconds since the effect started, counted from the frames.
    elapsed: f32,
    /// The time of the last frame counted.
    last_frame: Instant,
    particles: Vec<Particle>,
}

/// What the canvas keeps between frames.
#[derive(Default)]
pub struct State {
    run: Option<Run>,
}

impl State {
    /// Moves the effect of `trigger` on at the frame `now`. A new trigger restarts the effect.
    fn frame(&mut self, trigger: Trigger, now: Instant) {
        let mut run = match self.run.take() {
            Some(run) if run.id == trigger.id => run,
            _ => Run {
                id: trigger.id,
                elapsed: 0.0,
                last_frame: now,
                particles: spawn(trigger.kind, trigger.id),
            },
        };
        let step = now.saturating_duration_since(run.last_frame).as_secs_f32();
        run.elapsed += step.min(MAX_STEP);
        run.last_frame = now;
        self.run = Some(run);
    }

    /// Whether the effect is still playing.
    fn playing(&self) -> bool {
        self.run
            .as_ref()
            .is_some_and(|run| run.elapsed < DURATION.as_secs_f32())
    }
}

/// The canvas of one trigger.
struct ChatEffect {
    trigger: Trigger,
}

impl<M> canvas::Program<M> for ChatEffect {
    type State = State;

    fn update(
        &self,
        state: &mut State,
        event: &Event,
        _bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Option<canvas::Action<M>> {
        let Event::Window(window::Event::RedrawRequested(now)) = event else {
            return None;
        };
        state.frame(self.trigger, *now);
        state.playing().then(canvas::Action::request_redraw)
    }

    fn draw(
        &self,
        state: &State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        if let Some(run) = state.run.as_ref().filter(|run| run.id == self.trigger.id) {
            for particle in &run.particles {
                let Some((x, y, alpha)) = particle.at(run.elapsed) else {
                    continue;
                };
                let at = Point::new(x * bounds.width, y * bounds.height);
                let colour = Color {
                    a: alpha,
                    ..particle.color
                };
                let size = particle.size;
                match particle.shape {
                    Shape::Dot => frame.fill(&canvas::Path::circle(at, size / 2.0), colour),
                    Shape::Square => frame.fill_rectangle(
                        Point::new(at.x - size / 2.0, at.y - size / 2.0),
                        Size::new(size, size),
                        colour,
                    ),
                    Shape::Streak => {
                        let (width, height) = (size * 0.3, size * 1.6);
                        frame.fill_rectangle(
                            Point::new(at.x - width / 2.0, at.y - height / 2.0),
                            Size::new(width, height),
                            colour,
                        );
                    }
                }
            }
        }
        vec![frame.into_geometry()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trigger(id: u64, kind: Kind) -> Trigger {
        Trigger { id, kind }
    }

    /// Advances `state` by frames of `step_ms` until `total_ms` have passed, from `start`.
    fn play(state: &mut State, trigger: Trigger, start: Instant, step_ms: u64, total_ms: u64) {
        let mut at = 0;
        while at <= total_ms {
            state.frame(trigger, start + Duration::from_millis(at));
            at += step_ms;
        }
    }

    #[test]
    fn commands_name_their_effects() {
        assert_eq!(Kind::from_command("confetti"), Some(Kind::Confetti));
        assert_eq!(Kind::from_command("fireworks"), Some(Kind::Fireworks));
        assert_eq!(Kind::from_command("rainfall"), Some(Kind::Rainfall));
        assert_eq!(Kind::from_command("snowfall"), Some(Kind::Snowfall));
        assert_eq!(
            Kind::from_command("spaceinvaders"),
            Some(Kind::SpaceInvaders)
        );
        assert_eq!(Kind::from_command("hearts"), Some(Kind::Hearts));
        assert_eq!(Kind::from_command("shrug"), None);
        assert_eq!(Kind::from_command(""), None);
    }

    #[test]
    fn a_command_sends_an_emoji_that_starts_its_effect() {
        for kind in Kind::ALL {
            assert_eq!(detect(None, kind.emoji()), Some(kind), "{kind:?}");
        }
    }

    #[test]
    fn a_body_with_an_effect_emoji_starts_it() {
        assert_eq!(detect(None, "party time 🎉"), Some(Kind::Confetti));
        assert_eq!(detect(None, "🎊"), Some(Kind::Confetti));
        assert_eq!(detect(None, "boom 🎆!"), Some(Kind::Fireworks));
        assert_eq!(detect(None, "stormy ⛈️"), Some(Kind::Rainfall));
        assert_eq!(detect(None, "cold ❄"), Some(Kind::Snowfall));
        assert_eq!(detect(None, "invaders 👾"), Some(Kind::SpaceInvaders));
        assert_eq!(detect(None, "love 💝"), Some(Kind::Hearts));
    }

    #[test]
    fn a_msgtype_starts_its_effect() {
        assert_eq!(
            detect(Some("nic.custom.confetti"), "no emoji here"),
            Some(Kind::Confetti)
        );
        assert_eq!(
            detect(Some("io.element.effect.hearts"), ""),
            Some(Kind::Hearts)
        );
        assert_eq!(
            detect_message(
                &MessageKind::Other {
                    msgtype: "io.element.effect.snowfall".to_owned()
                },
                "snow"
            ),
            Some(Kind::Snowfall)
        );
    }

    #[test]
    fn plain_text_starts_nothing() {
        assert_eq!(detect(None, "hello"), None);
        assert_eq!(detect(Some("m.image"), "party 🎉"), Some(Kind::Confetti));
        assert_eq!(detect(Some("m.notice"), "hello"), None);
        assert_eq!(detect_message(&MessageKind::Text, "hello"), None);
        assert_eq!(
            detect_message(&MessageKind::Notice, "hi 👾"),
            Some(Kind::SpaceInvaders)
        );
    }

    #[test]
    fn every_effect_stays_within_the_particle_cap() {
        for kind in Kind::ALL {
            let particles = spawn(kind, 7);
            assert!(!particles.is_empty(), "{kind:?}");
            assert!(particles.len() <= MAX_PARTICLES, "{kind:?}");
        }
    }

    #[test]
    fn the_same_trigger_draws_the_same_particles() {
        assert_eq!(spawn(Kind::Fireworks, 3), spawn(Kind::Fireworks, 3));
        assert_ne!(spawn(Kind::Fireworks, 3), spawn(Kind::Fireworks, 4));
    }

    #[test]
    fn particles_appear_after_their_delay_and_fade_out_at_the_end() {
        let particle = Particle {
            x: 0.5,
            y: 0.0,
            vx: 0.0,
            vy: 0.5,
            gravity: 0.0,
            sway: 0.0,
            swing: 0.0,
            delay: 1.0,
            size: 4.0,
            shape: Shape::Dot,
            color: Color::BLACK,
        };
        assert_eq!(particle.at(0.5), None, "not yet");
        let (x, y, alpha) = particle.at(2.0).expect("alive one second after it appears");
        assert_eq!(x, 0.5);
        assert!((y - 0.5).abs() < 1e-5);
        assert!((alpha - 0.5).abs() < 1e-5);
        assert_eq!(particle.at(DURATION.as_secs_f32()), None, "over at the end");
    }

    #[test]
    fn the_effect_advances_and_ends_after_its_duration() {
        let start = Instant::now();
        let mut state = State::default();
        let t = trigger(1, Kind::Confetti);
        play(&mut state, t, start, 50, 1000);
        assert!(state.playing());
        assert!(state.run.as_ref().is_some_and(|run| run.elapsed > 0.9));
        play(&mut state, t, start + Duration::from_millis(1000), 50, 2500);
        assert!(!state.playing(), "over after its duration");
        let run = state.run.as_ref();
        assert!(run.is_some_and(|run| {
            run.particles
                .iter()
                .all(|particle| particle.at(run.elapsed).is_none())
        }));
    }

    #[test]
    fn a_long_stall_counts_as_one_step() {
        let start = Instant::now();
        let mut state = State::default();
        let t = trigger(2, Kind::Hearts);
        state.frame(t, start);
        state.frame(t, start + Duration::from_secs(10));
        let elapsed = state.run.as_ref().map(|run| run.elapsed);
        assert_eq!(elapsed, Some(MAX_STEP));
        assert!(state.playing(), "a stall does not end the effect");
    }

    #[test]
    fn a_new_trigger_restarts_the_effect() {
        let start = Instant::now();
        let mut state = State::default();
        play(&mut state, trigger(1, Kind::Rainfall), start, 50, 2000);
        state.frame(
            trigger(2, Kind::Snowfall),
            start + Duration::from_millis(2050),
        );
        let run = state.run.as_ref();
        assert_eq!(run.map(|run| run.id), Some(2));
        assert_eq!(run.map(|run| run.elapsed), Some(0.0));
        assert!(state.playing());
    }

    #[test]
    fn update_asks_for_frames_only_while_playing() {
        let start = Instant::now();
        let program = ChatEffect {
            trigger: trigger(5, Kind::Fireworks),
        };
        let mut state = State::default();
        let mut asked = Vec::new();
        // Frames every 50 ms for 3.5 s: the effect asks for the next frame until its duration is
        // over, then stops.
        for step in 0..=70u64 {
            let at = start + Duration::from_millis(step * 50);
            let event = Event::Window(window::Event::RedrawRequested(at));
            let action = <ChatEffect as canvas::Program<()>>::update(
                &program,
                &mut state,
                &event,
                Rectangle::default(),
                mouse::Cursor::Unavailable,
            );
            asked.push(action.is_some());
        }
        assert!(asked[0], "the first frame asks for the next");
        assert!(asked[59], "still playing at 3 s minus a step");
        assert!(!asked[70], "no frame is asked once the effect is over");
        assert!(!state.playing());
    }

    #[test]
    fn pointer_events_pass_through() {
        let program = ChatEffect {
            trigger: trigger(6, Kind::Hearts),
        };
        let mut state = State::default();
        let action = <ChatEffect as canvas::Program<()>>::update(
            &program,
            &mut state,
            &Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            Rectangle::default(),
            mouse::Cursor::Unavailable,
        );
        assert!(action.is_none(), "the overlay does not take the click");
        assert!(
            state.run.is_none(),
            "a pointer event does not move the effect"
        );
    }
}
