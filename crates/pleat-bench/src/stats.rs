//! Statistics on measured samples. All values are integers in their unit
//! (nanoseconds, bytes), so results do not depend on float rounding.

/// p95 by the nearest-rank method: the smallest sample such that at least
/// 95% of the samples are less than or equal to it. Index
/// `ceil(0.95 * n) - 1` of the sorted samples; for 20 runs, the 19th value.
/// `None` for no samples.
#[must_use]
pub fn p95(samples: &[u64]) -> Option<u64> {
    percentile_nearest_rank(samples, 95)
}

/// Nearest-rank percentile, `percent` in `1..=100`.
#[must_use]
pub fn percentile_nearest_rank(samples: &[u64], percent: u64) -> Option<u64> {
    if samples.is_empty() || percent == 0 || percent > 100 {
        return None;
    }
    let mut sorted = samples.to_vec();
    sorted.sort_unstable();
    let count = sorted.len() as u64;
    // ceil(percent * count / 100), computed in integers.
    let rank = (percent * count).div_ceil(100);
    let index = usize::try_from(rank.max(1) - 1).ok()?;
    sorted.get(index).copied()
}

/// Median: the middle sample, or the mean of the two middle samples (rounded
/// down) for an even count. `None` for no samples.
#[must_use]
pub fn median(samples: &[u64]) -> Option<u64> {
    if samples.is_empty() {
        return None;
    }
    let mut sorted = samples.to_vec();
    sorted.sort_unstable();
    let middle = sorted.len() / 2;
    if sorted.len() % 2 == 1 {
        Some(sorted[middle])
    } else {
        let (low, high) = (sorted[middle - 1], sorted[middle]);
        Some(low + (high - low) / 2)
    }
}

/// Maximum: the gated value of the idle memory samples. `None` for no samples.
#[must_use]
pub fn maximum(samples: &[u64]) -> Option<u64> {
    samples.iter().copied().max()
}

/// Frame times: the differences between consecutive presentation times.
/// `None` if the times are not strictly increasing or fewer than two.
#[must_use]
pub fn frame_times(present_ns: &[u64]) -> Option<Vec<u64>> {
    if present_ns.len() < 2 {
        return None;
    }
    present_ns
        .windows(2)
        .map(|pair| pair[1].checked_sub(pair[0]).filter(|&delta| delta > 0))
        .collect()
}

/// CPU use as a percentage of one logical core: CPU time over wall time.
/// `None` for zero wall time.
#[must_use]
pub fn cpu_percent_of_one_core(cpu_ns: u64, wall_ns: u64) -> Option<f64> {
    if wall_ns == 0 {
        return None;
    }
    #[expect(
        clippy::cast_precision_loss,
        reason = "nanosecond totals of a 60 s window are far below 2^52"
    )]
    Some(cpu_ns as f64 * 100.0 / wall_ns as f64)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TWENTY: [u64; 20] = [
        20, 1, 19, 2, 18, 3, 17, 4, 16, 5, 15, 6, 14, 7, 13, 8, 12, 9, 11, 10,
    ];

    #[test]
    fn p95_of_twenty_runs_is_the_nineteenth_value() {
        assert_eq!(p95(&TWENTY), Some(19));
    }

    #[test]
    fn p95_of_small_and_empty_sets() {
        assert_eq!(p95(&[]), None);
        assert_eq!(p95(&[42]), Some(42));
        assert_eq!(p95(&[3, 1, 2]), Some(3));
        // 100 samples 1..=100: rank 95.
        let hundred: Vec<u64> = (1..=100).collect();
        assert_eq!(p95(&hundred), Some(95));
        // 1,000 keystrokes 1..=1000: rank 950.
        let thousand: Vec<u64> = (1..=1000).rev().collect();
        assert_eq!(p95(&thousand), Some(950));
    }

    #[test]
    fn median_odd_even_and_empty() {
        assert_eq!(median(&[]), None);
        assert_eq!(median(&[5, 1, 3]), Some(3));
        assert_eq!(median(&[4, 1, 3, 2]), Some(2));
        assert_eq!(median(&TWENTY), Some(10));
    }

    #[test]
    fn maximum_of_idle_memory_samples() {
        assert_eq!(
            maximum(&[30_000_000, 31_500_000, 29_000_000]),
            Some(31_500_000)
        );
        assert_eq!(maximum(&[]), None);
    }

    #[test]
    fn frame_times_are_consecutive_differences() {
        assert_eq!(frame_times(&[100, 107, 120, 127]), Some(vec![7, 13, 7]));
        assert_eq!(
            p95(&frame_times(&[0, 7, 14, 30]).unwrap_or_default()),
            Some(16)
        );
    }

    #[test]
    fn frame_times_reject_short_or_unordered_input() {
        assert_eq!(frame_times(&[]), None);
        assert_eq!(frame_times(&[5]), None);
        assert_eq!(frame_times(&[5, 5]), None);
        assert_eq!(frame_times(&[5, 4]), None);
    }

    #[test]
    fn cpu_percent_of_one_logical_core() {
        // 0.3 s of CPU in 60 s of wall time: 0.5% of one core.
        assert_eq!(
            cpu_percent_of_one_core(300_000_000, 60_000_000_000),
            Some(0.5)
        );
        assert_eq!(cpu_percent_of_one_core(2_000, 1_000), Some(200.0));
        assert_eq!(cpu_percent_of_one_core(1, 0), None);
    }
}
