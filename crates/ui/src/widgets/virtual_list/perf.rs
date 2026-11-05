//! Performance of the virtualised list's state (W5.4c), without any rendering: the cost of a
//! prepend of 50 items, the visible jump it causes, and the cost of a burst of measures.
//!
//! The rows are 10 000 items of mixed height, every row measured to the height model of
//! [`model_height`] (the fixture's shape: a title line and 1 to 6 body lines). The jump
//! tests are plain assertions; the timings are `#[ignore]`d and only meaningful in release:
//!
//! `tools/cargo test --release -p ui virtual_list::perf -- --ignored --nocapture`

use std::ops::Range;
use std::time::Instant;

use lattice_core::api::ListDiff;

use super::{Message, State};

/// Rows of the list.
const LEN: usize = 10_000;
/// Items prepended per batch, one [`ListDiff::PushFront`] each.
const PREPEND: usize = 50;
/// Viewport height of the simulated timeline, in logical pixels.
const VIEWPORT: f32 = 600.0;
/// Iterations of each timed scenario.
const ITERATIONS: usize = 50;

/// Height of row `index` in the model: a 20 px title plus 18 px per body line, the body
/// cycling through 1 to 6 lines as in the gallery fixture.
fn model_height(index: usize) -> f32 {
    20.0 + 18.0 * (1 + index % 6) as f32
}

/// A timeline of `LEN` rows with every row measured, scrolled to the middle (anchor Free).
fn measured_timeline() -> State<u32> {
    let mut state = State::timeline((0..LEN as u32).collect());
    for index in 0..LEN {
        state.heights.set(index, model_height(index));
    }
    let total = state.heights.total();
    state.scrolled(total / 2.0, VIEWPORT, total);
    state
}

/// The row on top of the viewport, and its screen position (the offset of its top edge
/// relative to the viewport's top; negative when partly scrolled off).
fn top_row(state: &State<u32>) -> (usize, f32) {
    let top = state.heights.index_at(state.offset);
    (top, state.heights.offset_of(top) - state.offset)
}

/// Prepends `count` items, one diff each, as a backfill delivers them.
fn prepend(state: &mut State<u32>, count: usize) {
    for n in 0..count {
        let _task = state.apply_diff_task(ListDiff::PushFront(1_000_000 + n as u32));
    }
}

/// Delivers the measures of rows `rows` at the current generation, as the sensors do.
fn measure(state: &mut State<u32>, rows: Range<usize>) {
    for index in rows {
        let message = Message::Measured {
            generation: state.generation,
            index,
            height: model_height(index),
        };
        let _task = state.update(message);
    }
}

/// Screen position change of the row that was on top before `prepend`, once it sits at
/// index `top + PREPEND`: `(after the prepend, after the new rows are measured)`.
fn prepend_jump(state: &mut State<u32>) -> (f32, f32) {
    let (top, before) = top_row(state);
    let item = state.items()[top];
    let jump = |state: &State<u32>| {
        let row = top + PREPEND;
        assert_eq!(
            state.items()[row],
            item,
            "the top row moved to another item"
        );
        (state.heights.offset_of(row) - state.offset) - before
    };
    prepend(state, PREPEND);
    let unmeasured = jump(state);
    measure(state, 0..PREPEND);
    (unmeasured, jump(state))
}

#[test]
fn prepend_50_keeps_visible_rows_steady() {
    for start in [0.25, 0.5, 0.75] {
        let mut state = measured_timeline();
        let total = state.heights.total();
        state.scrolled(total * start, VIEWPORT, total);
        let (after_prepend, after_measure) = prepend_jump(&mut state);
        assert!(
            after_prepend.abs() <= 1.0,
            "jump {after_prepend} px after the prepend (start {start})"
        );
        assert!(
            after_measure.abs() <= 1.0,
            "jump {after_measure} px after measuring the prepended rows (start {start})"
        );
    }
}

/// Prints one line of the performance table: the samples in milliseconds.
fn report(name: &str, samples: &mut [f64]) {
    samples.sort_by(f64::total_cmp);
    let n = samples.len();
    let mean = samples.iter().sum::<f64>() / n as f64;
    let p95 = samples[((n as f64 * 0.95).ceil() as usize).clamp(1, n) - 1];
    let max = samples[n - 1];
    println!("{name:<28} n={n:<4} mean {mean:>9.3} ms  p95 {p95:>9.3} ms  max {max:>9.3} ms");
}

#[test]
#[ignore = "timing: run in release with --ignored --nocapture"]
fn prepend_50_state_cost() {
    let mut samples = Vec::with_capacity(ITERATIONS);
    for _ in 0..ITERATIONS {
        let mut state = measured_timeline();
        let start = Instant::now();
        prepend(&mut state, PREPEND);
        samples.push(start.elapsed().as_secs_f64() * 1e3);
    }
    report("prepend_50_state_cost", &mut samples);
}

#[test]
#[ignore = "timing: run in release with --ignored --nocapture"]
fn prepend_50_visible_jump_px() {
    let mut worst_after_prepend = 0.0_f32;
    let mut worst_after_measure = 0.0_f32;
    for step in 1..=ITERATIONS {
        let mut state = measured_timeline();
        let total = state.heights.total();
        state.scrolled(
            total * step as f32 / (ITERATIONS + 1) as f32,
            VIEWPORT,
            total,
        );
        let (after_prepend, after_measure) = prepend_jump(&mut state);
        worst_after_prepend = worst_after_prepend.max(after_prepend.abs());
        worst_after_measure = worst_after_measure.max(after_measure.abs());
    }
    println!(
        "prepend_50_visible_jump_px   max |jump| {worst_after_prepend:.3} px after the prepend, \
         {worst_after_measure:.3} px after measuring the new rows (target <= 1 px)"
    );
    assert!(
        worst_after_prepend <= 1.0,
        "prepend jump {worst_after_prepend} px"
    );
    assert!(
        worst_after_measure <= 1.0,
        "measure jump {worst_after_measure} px"
    );
}

#[test]
#[ignore = "timing: run in release with --ignored --nocapture"]
fn measured_burst_100() {
    let mut samples = Vec::with_capacity(ITERATIONS * 4);
    for _ in 0..ITERATIONS * 4 {
        // Unmeasured timeline scrolled to the middle: a burst of 100 sensor reports, half
        // above the top row and half below it, as after a jump into unmeasured rows.
        let mut state = State::timeline((0..LEN as u32).collect());
        let total = state.heights.total();
        state.scrolled(total / 2.0, VIEWPORT, total);
        let (top, _) = top_row(&state);
        let rows = top - 50..top + 50;
        let start = Instant::now();
        measure(&mut state, rows);
        samples.push(start.elapsed().as_secs_f64() * 1e3);
    }
    report("measured_burst_100", &mut samples);
}
