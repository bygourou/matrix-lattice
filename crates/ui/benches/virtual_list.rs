//! Criterion benchmark of the virtualised list's state (W5.4c): what the screen pays in
//! [`State`] for a 10 000-row timeline, without rendering. Public API only. The scroll
//! viewport can only be reported by iced (`Message::Scrolled` carries an iced `Viewport`,
//! which has no public constructor), so the layout uses its 800 px fallback viewport here
//! and the scroll positions are set with `scroll_to`.
//!
//! - `state_new_10k`: `State::new` over 10 000 items. Heights are unmeasured until the
//!   sensors report, so the cost does not depend on the height mix.
//! - `prepend_50_state_cost`: 50 `ListDiff::PushFront`, one diff each, on a timeline with
//!   every row measured to the mixed-height model, scrolled to the middle.
//! - `measured_burst_100`: 100 `Measured` reports on an unmeasured timeline, half above the
//!   top row and half below it, as after a jump into unmeasured rows.
//! - `visible_range_after_scroll`: `scroll_to` then `visible_range` at 10 positions.
//!
//! Run: `tools/cargo bench -p ui --bench virtual_list`

use std::hint::black_box;
use std::time::Duration;

use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use lattice_core::api::ListDiff;
use ui::widgets::virtual_list::{Message, State};

/// Rows of the timeline.
const LEN: usize = 10_000;
/// Items prepended per batch, one diff each.
const PREPEND: usize = 50;
/// Sensor reports per burst.
const BURST: usize = 100;
/// Scroll positions of the visible-range scenario (one scroll and one range each).
const SCROLLS: [usize; 10] = [
    0, 1_000, 2_000, 3_000, 4_000, 5_000, 6_000, 7_000, 8_000, 9_000,
];
/// Samples per scenario. Each sample builds 10k-row states, so the count stays small.
const SAMPLES: usize = 10;

/// Height of row `index` in the model: a 20 px title plus 18 px per body line, the body
/// cycling through 1 to 6 lines as in the gallery fixture.
fn model_height(index: usize) -> f32 {
    20.0 + 18.0 * (1 + index % 6) as f32
}

/// The items of the timeline, oldest first.
fn items() -> Vec<u32> {
    (0..LEN as u32).collect()
}

/// A timeline of `LEN` rows with every row measured (generation 0: no diff applied yet),
/// scrolled to the middle (anchor Free).
fn measured_timeline() -> State<u32> {
    let mut state = State::timeline(items());
    for index in 0..LEN {
        let _task = state.update(Message::Measured {
            generation: 0,
            index,
            height: model_height(index),
        });
    }
    let _task = state.scroll_to(LEN / 2);
    state
}

/// A timeline of `LEN` unmeasured rows scrolled to the middle (anchor Free).
fn unmeasured_middle() -> State<u32> {
    let mut state = State::timeline(items());
    let _task = state.scroll_to(LEN / 2);
    state
}

fn benches(c: &mut Criterion) {
    let mut group = c.benchmark_group("virtual_list");
    group
        .sample_size(SAMPLES)
        .warm_up_time(Duration::from_millis(500))
        .measurement_time(Duration::from_secs(3));

    group.bench_function("state_new_10k", |b| {
        b.iter_batched(
            items,
            |items| black_box(State::new(items)),
            BatchSize::PerIteration,
        );
    });

    group.bench_function("prepend_50_state_cost", |b| {
        b.iter_batched(
            measured_timeline,
            |mut state| {
                for n in 0..PREPEND {
                    let _task = state.apply_diff_task(ListDiff::PushFront(1_000_000 + n as u32));
                }
                black_box(state)
            },
            BatchSize::PerIteration,
        );
    });

    group.bench_function("measured_burst_100", |b| {
        let rows = LEN / 2 - BURST / 2..LEN / 2 + BURST / 2;
        b.iter_batched(
            unmeasured_middle,
            |mut state| {
                for index in rows.clone() {
                    let _task = state.update(Message::Measured {
                        generation: 0,
                        index,
                        height: model_height(index),
                    });
                }
                black_box(state)
            },
            BatchSize::PerIteration,
        );
    });

    group.bench_function("visible_range_after_scroll", |b| {
        let mut state = measured_timeline();
        b.iter(|| {
            for index in SCROLLS {
                let _task = state.scroll_to(index);
                black_box(state.visible_range());
            }
        });
    });

    group.finish();
}

criterion_group!(virtual_list, benches);
criterion_main!(virtual_list);
