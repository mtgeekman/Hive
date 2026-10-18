//! Summary statistics over timing samples.

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Summary {
    pub p50: f64,
    pub p90: f64,
    pub max: f64,
}

/// Nearest-rank percentiles; `samples` must not be empty.
pub fn summarize(samples: &[f64]) -> Summary {
    let mut sorted = samples.to_vec();
    sorted.sort_by(f64::total_cmp);
    Summary {
        p50: nearest_rank(&sorted, 50.0),
        p90: nearest_rank(&sorted, 90.0),
        max: *sorted.last().expect("at least one sample"),
    }
}

fn nearest_rank(sorted: &[f64], pct: f64) -> f64 {
    let rank = ((pct / 100.0) * sorted.len() as f64).ceil().max(1.0) as usize;
    sorted[rank.min(sorted.len()) - 1]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nearest_rank_over_ten_samples() {
        let s = summarize(&[10.0, 1.0, 9.0, 2.0, 8.0, 3.0, 7.0, 4.0, 6.0, 5.0]);
        assert_eq!(
            s,
            Summary {
                p50: 5.0,
                p90: 9.0,
                max: 10.0
            }
        );
    }

    #[test]
    fn one_sample_is_every_percentile() {
        assert_eq!(
            summarize(&[4.2]),
            Summary {
                p50: 4.2,
                p90: 4.2,
                max: 4.2
            }
        );
    }
}
