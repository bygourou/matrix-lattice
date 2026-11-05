//! Row heights of a virtualised list: measured heights, a running-mean estimate for the
//! rows not measured yet, and two Fenwick trees (measured sum, measured count) so that
//! offsets and positions are O(log n) without recomputing a prefix array per measure.

use lattice_core::api::{ListDiff, ListDiffError};

/// Estimate used while no row has been measured yet, in logical pixels.
const DEFAULT_ESTIMATE: f64 = 48.0;

/// Per-row height cache. `slots[i]` is the measured height of row `i`, `None` until the
/// row has been laid out. Unmeasured rows count as the running mean of the measured ones.
#[derive(Clone, Debug)]
pub struct Heights {
    slots: Vec<Option<f32>>,
    /// Prefix sums of the measured heights, by row.
    sums: Fenwick,
    /// Prefix counts of the measured rows, by row.
    counts: Fenwick,
    measured_total: f64,
    measured_count: usize,
}

impl Heights {
    /// `len` rows, none measured.
    pub fn with_len(len: usize) -> Self {
        let mut heights = Self {
            slots: vec![None; len],
            sums: Fenwick::default(),
            counts: Fenwick::default(),
            measured_total: 0.0,
            measured_count: 0,
        };
        heights.rebuild();
        heights
    }

    /// Number of rows.
    pub fn len(&self) -> usize {
        self.slots.len()
    }

    /// Whether there are no rows.
    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    /// The measured height of row `index`, if it was measured.
    pub fn measured(&self, index: usize) -> Option<f32> {
        self.slots.get(index).copied().flatten()
    }

    /// The height used for row `index`: measured, or the estimate. `0` past the end.
    pub fn height_of(&self, index: usize) -> f32 {
        match self.slots.get(index) {
            Some(Some(height)) => *height,
            Some(None) => self.estimate() as f32,
            None => 0.0,
        }
    }

    /// Top edge of row `index`. Indices past the end give the total height.
    pub fn offset_of(&self, index: usize) -> f32 {
        self.offset(index) as f32
    }

    /// Total height of all rows.
    pub fn total(&self) -> f32 {
        self.offset(self.len()) as f32
    }

    /// Index of the row covering `offset` (the last row when `offset` is past the end).
    /// Negative or NaN offsets give row 0. An empty list gives 0.
    pub fn index_at(&self, offset: f32) -> usize {
        let len = self.len();
        if len == 0 || offset.is_nan() || offset <= 0.0 {
            return 0;
        }
        let target = f64::from(offset);
        // Largest `index` in `0..=len` whose top edge is at or above `target`.
        let (mut low, mut high) = (0, len);
        while low < high {
            let mid = (low + high).div_ceil(2);
            if self.offset(mid) <= target {
                low = mid;
            } else {
                high = mid - 1;
            }
        }
        low.min(len - 1)
    }

    /// Records the measured height of row `index`. Returns whether anything changed.
    /// Out-of-range indices, NaN and negative heights are ignored.
    pub fn set(&mut self, index: usize, height: f32) -> bool {
        if index >= self.len() || !height.is_finite() || height < 0.0 {
            return false;
        }
        let previous = self.slots[index];
        if previous == Some(height) {
            return false;
        }
        if let Some(previous) = previous {
            self.sums.add(index, -f64::from(previous));
            self.counts.add(index, -1.0);
            self.measured_total -= f64::from(previous);
            self.measured_count -= 1;
        }
        self.slots[index] = Some(height);
        self.sums.add(index, f64::from(height));
        self.counts.add(index, 1.0);
        self.measured_total += f64::from(height);
        self.measured_count += 1;
        true
    }

    /// Applies a structural diff (same semantics as [`ListDiff::apply`]). Structural
    /// diffs rebuild the trees in O(n); a rejected diff leaves the heights unchanged.
    pub fn apply(&mut self, diff: ListDiff<Option<f32>>) -> Result<(), ListDiffError> {
        diff.apply(&mut self.slots)?;
        self.rebuild();
        Ok(())
    }

    /// Estimate for unmeasured rows: the mean of the measured rows.
    pub fn estimate(&self) -> f64 {
        if self.measured_count == 0 {
            DEFAULT_ESTIMATE
        } else {
            self.measured_total / self.measured_count as f64
        }
    }

    /// Top edge of row `index`, clamped to the list, in f64.
    fn offset(&self, index: usize) -> f64 {
        let index = index.min(self.len());
        let unmeasured_rows = (index as f64 - self.counts.prefix(index)).max(0.0);
        self.sums.prefix(index) + self.estimate() * unmeasured_rows
    }

    /// Recomputes the trees and the measured totals from `slots`.
    fn rebuild(&mut self) {
        self.sums = Fenwick::from_values(self.slots.iter().map(|slot| slot.map_or(0.0, f64::from)));
        self.counts = Fenwick::from_values(
            self.slots
                .iter()
                .map(|slot| if slot.is_some() { 1.0 } else { 0.0 }),
        );
        self.measured_count = self.slots.iter().flatten().count();
        self.measured_total = self.sums.prefix(self.len());
    }
}

/// Fenwick (binary indexed) tree over `f64`: O(log n) point update and prefix sum.
#[derive(Clone, Debug, Default)]
struct Fenwick {
    /// One-based: `tree[i]` covers the `i & -i` values ending at position `i`.
    tree: Vec<f64>,
}

impl Fenwick {
    /// Builds the tree from `values` in O(n).
    fn from_values(values: impl Iterator<Item = f64>) -> Self {
        let mut tree = vec![0.0];
        tree.extend(values);
        let n = tree.len() - 1;
        for i in 1..=n {
            let parent = i + i.isolate_lowest_one();
            if parent <= n {
                let value = tree[i];
                tree[parent] += value;
            }
        }
        Self { tree }
    }

    /// Adds `delta` to the value at zero-based `index`. Out of range does nothing.
    fn add(&mut self, index: usize, delta: f64) {
        let n = self.tree.len().saturating_sub(1);
        let mut position = index + 1;
        while position <= n {
            self.tree[position] += delta;
            position += position.isolate_lowest_one();
        }
    }

    /// Sum of the first `count` values (clamped to the tree).
    fn prefix(&self, count: usize) -> f64 {
        let mut position = count.min(self.tree.len().saturating_sub(1));
        let mut sum = 0.0;
        while position > 0 {
            sum += self.tree[position];
            position &= position - 1;
        }
        sum
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `len` rows with the given rows measured.
    fn with_measured(len: usize, measures: &[(usize, f32)]) -> Heights {
        let mut heights = Heights::with_len(len);
        for &(index, height) in measures {
            heights.set(index, height);
        }
        heights
    }

    #[test]
    fn unmeasured_rows_use_default_estimate() {
        let heights = Heights::with_len(3);
        assert_eq!(heights.height_of(1), DEFAULT_ESTIMATE as f32);
        assert_eq!(heights.offset_of(2), 2.0 * DEFAULT_ESTIMATE as f32);
        assert_eq!(heights.total(), 3.0 * DEFAULT_ESTIMATE as f32);
    }

    #[test]
    fn estimate_is_running_mean_of_measured_rows() {
        let heights = with_measured(4, &[(0, 10.0), (2, 30.0)]);
        assert_eq!(heights.estimate(), 20.0);
        assert_eq!(heights.height_of(1), 20.0);
        assert_eq!(heights.offset_of(3), 10.0 + 20.0 + 30.0);
    }

    #[test]
    fn offset_and_index_are_consistent_after_measures() {
        let heights = with_measured(5, &[(0, 10.0), (1, 40.0), (3, 5.0)]);
        for index in 0..heights.len() {
            let top = heights.offset_of(index);
            assert_eq!(heights.index_at(top), index);
            let inside = top + heights.height_of(index) - 0.5;
            assert_eq!(heights.index_at(inside), index);
        }
        assert_eq!(heights.total(), heights.offset_of(5));
    }

    #[test]
    fn index_at_clamps_out_of_range_offsets() {
        let heights = with_measured(3, &[(0, 10.0), (1, 10.0), (2, 10.0)]);
        assert_eq!(heights.index_at(-5.0), 0);
        assert_eq!(heights.index_at(f32::NAN), 0);
        assert_eq!(heights.index_at(1000.0), 2);
        assert_eq!(Heights::with_len(0).index_at(10.0), 0);
    }

    #[test]
    fn set_ignores_invalid_input_and_reports_changes() {
        let mut heights = Heights::with_len(2);
        assert!(!heights.set(2, 10.0));
        assert!(!heights.set(0, f32::NAN));
        assert!(!heights.set(0, -1.0));
        assert!(heights.set(0, 10.0));
        assert!(!heights.set(0, 10.0));
        assert_eq!(heights.measured(0), Some(10.0));
        assert_eq!(heights.measured(1), None);
    }

    #[test]
    fn set_replaces_previous_measure_in_totals() {
        let mut heights = with_measured(2, &[(0, 10.0)]);
        heights.set(0, 30.0);
        assert_eq!(heights.estimate(), 30.0);
        assert_eq!(heights.offset_of(1), 30.0);
    }

    #[test]
    fn apply_mirrors_list_semantics_on_slots() {
        let mut heights = with_measured(2, &[(0, 10.0), (1, 20.0)]);
        heights
            .apply(ListDiff::Insert {
                index: 0,
                value: None,
            })
            .unwrap();
        assert_eq!(heights.len(), 3);
        assert_eq!(heights.measured(1), Some(10.0));
        assert_eq!(heights.measured(2), Some(20.0));
        assert_eq!(
            heights.apply(ListDiff::Remove { index: 9 }),
            Err(ListDiffError::OutOfBounds { index: 9, len: 3 })
        );
        assert_eq!(heights.len(), 3);
        assert_eq!(heights.offset_of(3), heights.total());
    }
}
