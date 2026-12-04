//! The uncertainty of a paired comparison: a percentile bootstrap that resamples whole entries.
//!
//! The entry is the unit, not the run: the repeats of one entry are alike, so counting them as
//! independent would claim more certainty than the corpus has. Each entry gives a numerator and
//! a denominator for an arm (delivered and runs, dollars and runs, true findings and findings),
//! and the figure for a set of entries is the sum of the numerators over the sum of the
//! denominators. The resamples are drawn from a generator with a fixed seed, so the same results
//! always give the same interval.

/// How many resamples are drawn.
pub const DRAWS: usize = 10_000;
/// The interval is the middle 95% of the resampled figures.
pub const COVERAGE_PERCENT: u32 = 95;
const SEED: u64 = 0x9E37_79B9_7F4A_7C15;

/// What one entry gave for one arm.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Agg {
    pub num: f64,
    pub den: f64,
}

/// A figure and the interval it could lie in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Interval {
    pub estimate: f64,
    pub lo: f64,
    pub hi: f64,
}

/// What is compared between two arms.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// The figure of the first minus the figure of the second.
    Difference,
    /// The figure of the first over the figure of the second, less one.
    Relative,
}

/// The figure for a set of entries, or none when nothing was counted.
#[must_use]
pub fn pooled(aggs: &[Agg]) -> Option<f64> {
    let den: f64 = aggs.iter().map(|a| a.den).sum();
    (den > 0.0).then(|| aggs.iter().map(|a| a.num).sum::<f64>() / den)
}

fn change(a: &[Agg], b: &[Agg], how: Change) -> Option<f64> {
    let (x, y) = (pooled(a)?, pooled(b)?);
    match how {
        Change::Difference => Some(x - y),
        Change::Relative => (y.abs() > f64::EPSILON).then(|| x / y - 1.0),
    }
}

/// A generator of numbers, fixed by its seed.
struct Generator(u64);

impl Generator {
    fn below(&mut self, n: usize) -> usize {
        // xorshift64*
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        let value = self.0.wrapping_mul(0x2545_F491_4F6C_DD1D);
        usize::try_from(value % n as u64).unwrap_or(0)
    }
}

/// The value at a place in a sorted list, the place given in thousandths of the way along it,
/// rounded outwards so that an interval is never narrower than it says.
fn at(sorted: &[f64], thousandths: usize, round_up: bool) -> f64 {
    let last = sorted.len() - 1;
    let scaled = last * thousandths;
    let index = if round_up {
        scaled.div_ceil(1000)
    } else {
        scaled / 1000
    };
    sorted[index.min(last)]
}

/// The change between two arms over the same entries, with its interval. `a` and `b` are the
/// same entries in the same order. None when the figure cannot be worked out.
#[must_use]
pub fn paired(a: &[Agg], b: &[Agg], how: Change) -> Option<Interval> {
    if a.len() != b.len() {
        return None;
    }
    let estimate = change(a, b, how)?;
    let n = a.len();
    let mut generator = Generator(SEED);
    let mut figures = Vec::with_capacity(DRAWS);
    let (mut left, mut right) = (vec![*a.first()?; n], vec![*b.first()?; n]);
    for _ in 0..DRAWS {
        for k in 0..n {
            let pick = generator.below(n);
            left[k] = a[pick];
            right[k] = b[pick];
        }
        if let Some(figure) = change(&left, &right, how) {
            figures.push(figure);
        }
    }
    // A figure that cannot be worked out in many resamples is not one to put an interval on.
    if figures.len() * 10 < DRAWS * 9 {
        return None;
    }
    figures.sort_by(f64::total_cmp);
    let tail = usize::try_from((100 - COVERAGE_PERCENT) * 10 / 2).unwrap_or(25);
    Some(Interval {
        estimate,
        lo: at(&figures, tail, false).min(estimate),
        hi: at(&figures, 1000 - tail, true).max(estimate),
    })
}

/// One arm's figure over its entries, with its interval.
#[must_use]
pub fn single(a: &[Agg]) -> Option<Interval> {
    let zero = vec![Agg { num: 0.0, den: 1.0 }; a.len()];
    // The figure of one arm is its change from nothing counted: a difference from zero.
    paired(a, &zero, Change::Difference)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rates(values: &[f64]) -> Vec<Agg> {
        values.iter().map(|v| Agg { num: *v, den: 1.0 }).collect()
    }

    #[test]
    fn identical_arms_have_a_zero_difference_with_a_zero_width_interval() {
        let a = rates(&[1.0, 0.0, 1.0, 1.0, 0.0]);
        let interval = paired(&a, &a, Change::Difference).unwrap();
        assert_eq!(
            (interval.estimate, interval.lo, interval.hi),
            (0.0, 0.0, 0.0)
        );
    }

    #[test]
    fn a_consistent_gain_has_an_interval_that_excludes_zero_and_a_mixed_one_includes_it() {
        let b = rates(&[0.0; 8]);
        let gain = paired(&rates(&[1.0; 8]), &b, Change::Difference).unwrap();
        assert!(gain.lo > 0.99);
        let mixed = paired(
            &rates(&[1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 0.0]),
            &rates(&[0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0]),
            Change::Difference,
        )
        .unwrap();
        assert!(mixed.lo < 0.0 && mixed.hi > 0.0, "{mixed:?}");
    }

    #[test]
    fn the_interval_widens_as_there_are_fewer_entries() {
        let wide = paired(
            &rates(&[1.0, 0.0, 1.0, 0.0, 1.0]),
            &rates(&[0.0; 5]),
            Change::Difference,
        )
        .unwrap();
        let many: Vec<f64> = (0..50).map(|n| f64::from(n % 2)).collect();
        let narrow = paired(&rates(&many), &rates(&[0.0; 50]), Change::Difference).unwrap();
        assert!(wide.hi - wide.lo > narrow.hi - narrow.lo);
    }

    #[test]
    fn a_relative_change_of_a_halved_cost_is_minus_a_half() {
        let a = rates(&[1.0, 2.0, 3.0, 4.0, 5.0]);
        let b = rates(&[2.0, 4.0, 6.0, 8.0, 10.0]);
        let interval = paired(&a, &b, Change::Relative).unwrap();
        assert!((interval.estimate + 0.5).abs() < 1e-12 && (interval.lo + 0.5).abs() < 1e-12);
    }

    #[test]
    fn nothing_counted_is_no_figure() {
        let none = vec![Agg { num: 0.0, den: 0.0 }; 5];
        assert!(paired(&none, &none, Change::Difference).is_none());
    }
}
