//! 自动长截图的滚轮档位。快档只要没接上，就降到慢档，这次不再提回去。

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScrollPace {
    /// 向下滚动量。60 是半格，30 是四分之一格（Windows 一格为 120）。
    pub wheel: i32,
    pub interval_ms: u64,
}

impl ScrollPace {
    pub fn fast() -> Self {
        Self { wheel: 60, interval_ms: 120 }
    }

    pub fn slow() -> Self {
        Self { wheel: 30, interval_ms: 260 }
    }

    /// 残差超过上限就换成慢档。已经是慢档就保持。
    pub fn observe(self, residual: f64, max_residual: f64) -> Self {
        if residual > max_residual { Self::slow() } else { self }
    }
}

#[cfg(test)]
mod tests {
    use super::ScrollPace;

    #[test]
    fn fast_is_half_notch_and_short_interval() {
        let pace = ScrollPace::fast();
        assert_eq!(pace.wheel, 60);
        assert_eq!(pace.interval_ms, 120);
    }

    #[test]
    fn slow_matches_previous_quarter_notch() {
        let pace = ScrollPace::slow();
        assert_eq!(pace.wheel, 30);
        assert_eq!(pace.interval_ms, 260);
    }

    #[test]
    fn one_miss_drops_to_slow_and_stays_there() {
        let pace = ScrollPace::fast().observe(21.0, 20.0).observe(0.0, 20.0);
        assert_eq!(pace, ScrollPace::slow());
    }

    #[test]
    fn residual_at_limit_keeps_fast() {
        assert_eq!(ScrollPace::fast().observe(20.0, 20.0), ScrollPace::fast());
    }
}
