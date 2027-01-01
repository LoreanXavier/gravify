use std::collections::HashMap;

// Sparse prefix sums let wrapped lines change height without measuring the rest of the song.
#[derive(Default)]
pub(crate) struct Heights(HashMap<usize, f32>);
impl Heights {
    pub(crate) fn top(&self, mut i: usize, stride: f32) -> f32 {
        let mut y = i as f32 * stride;
        while i != 0 {
            y += self.0.get(&i).copied().unwrap_or_default();
            i &= i - 1;
        }
        y
    }
    pub(crate) fn measure(&mut self, i: usize, count: usize, stride: f32, height: f32) -> bool {
        let delta = height - (self.top(i + 1, stride) - self.top(i, stride));
        if delta.abs() < 0.05 {
            return false;
        }
        let mut j = i + 1;
        while j <= count {
            *self.0.entry(j).or_default() += delta;
            // From the highest bit it would begin again at 0 and never end.
            let Some(next) = j.checked_add(j.isolate_lowest_one()) else { break };
            j = next;
        }
        true
    }
    pub(crate) fn first(&self, y: f32, count: usize, stride: f32) -> usize {
        let (mut lo, mut hi) = (0, count);
        while lo < hi {
            let mid = (lo + hi) / 2;
            if self.top(mid + 1, stride) <= y {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        lo
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wrapped_lines_change_only_following_offsets() {
        let mut sizes = Heights::default();
        assert_eq!(sizes.first(200.0, 10_000, 20.0), 10);
        assert!(sizes.measure(3, 10_000, 20.0, 60.0));
        assert!(!sizes.measure(3, 10_000, 20.0, 60.0));
        assert_eq!(sizes.top(3, 20.0), 60.0);
        assert_eq!(sizes.top(4, 20.0), 120.0);
        assert_eq!(sizes.first(119.0, 10_000, 20.0), 3);
        assert_eq!(sizes.first(200.0, 10_000, 20.0), 8);
        assert!(sizes.0.len() < 20);
    }

    #[test]
    fn no_count_is_too_large() {
        let mut sizes = Heights::default();
        assert!(sizes.measure(3, usize::MAX, 20.0, 60.0));
        assert_eq!(sizes.top(4, 20.0), 120.0);
    }
}
