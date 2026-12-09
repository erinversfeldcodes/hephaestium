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

    fn agg(pairs: &[(f64, f64)]) -> Vec<Agg> {
        pairs
            .iter()
            .map(|(num, den)| Agg {
                num: *num,
                den: *den,
            })
            .collect()
    }

    /// The expected figures were made by a second, independent implementation of the generator,
    /// the draw and the percentile rule, written in another language from this description, so
    /// that a change to the seed, the number of draws, the coverage or the way the ends round
    /// shows as a different figure and is not simply what the code now says.
    #[test]
    fn the_interval_of_a_known_sample_is_the_one_an_independent_implementation_gives() {
        let one = |values: &[f64]| agg(&values.iter().map(|v| (*v, 1.0)).collect::<Vec<_>>());
        let a = one(&[
            0.1, 0.9, 0.4, 0.7, 0.2, 0.8, 0.5, 0.3, 0.6, 0.95, 0.15, 0.55, 0.35, 0.75, 0.25, 0.65,
            0.05, 0.85, 0.45, 1.0,
        ]);
        let b = one(&[
            0.2, 0.4, 0.3, 0.1, 0.5, 0.35, 0.6, 0.15, 0.25, 0.7, 0.05, 0.45, 0.55, 0.3, 0.1, 0.4,
            0.2, 0.6, 0.8, 0.5,
        ]);
        let difference = paired(&a, &b, Change::Difference).expect("an interval");
        let want = |got: f64, wanted: f64| assert!((got - wanted).abs() < 1e-9, "{got} {wanted}");
        want(difference.estimate, 0.149_999_999_999_999_97);
        want(difference.lo, 0.027_500_000_000_000_246);
        want(difference.hi, 0.265);

        let two = |values: &[f64]| agg(&values.iter().map(|v| (*v, 2.0)).collect::<Vec<_>>());
        let costs = two(&[
            4.0, 3.0, 5.0, 2.0, 6.0, 4.5, 3.5, 5.5, 2.5, 6.5, 3.2, 4.1, 5.3, 2.2, 6.1, 4.7,
        ]);
        let before = two(&[
            2.0, 3.0, 2.0, 1.0, 3.0, 2.5, 1.5, 3.5, 1.2, 3.1, 2.2, 2.1, 3.3, 1.7, 3.6, 2.4,
        ]);
        let relative = paired(&costs, &before, Change::Relative).expect("an interval");
        want(relative.estimate, 0.787_401_574_803_149_8);
        want(relative.lo, 0.604_113_110_545_643_6);
        want(relative.hi, 0.971_698_113_207_547_5);
    }

    #[test]
    fn a_figure_that_cannot_be_worked_out_in_many_resamples_has_no_interval() {
        // The baseline counted something for one entry of five, so a resample that leaves that
        // one out, about a third of them, has nothing to divide by.
        let arm = agg(&[(1.0, 1.0); 5]);
        let baseline = agg(&[(0.0, 0.0), (0.0, 0.0), (0.0, 0.0), (0.0, 0.0), (1.0, 1.0)]);
        assert!(paired(&arm, &baseline, Change::Relative).is_none());
    }

    #[test]
    fn nothing_counted_is_no_figure() {
        let none = vec![Agg { num: 0.0, den: 0.0 }; 5];
        assert!(paired(&none, &none, Change::Difference).is_none());
    }
}
