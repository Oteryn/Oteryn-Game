//! The scoped donor callback law and its qualified span limit.

use super::truncated_normal_draw::truncated_normal_draw;

pub fn source_normal_draw(draw: u64, minimum: u32, maximum: u32) -> Option<u32> {
    if maximum.checked_sub(minimum)? > 30_000 {
        return None;
    }
    truncated_normal_draw(draw, minimum, maximum)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn srx3_source_normal_cpp_cdf_quantiles() {
        for (draw, want) in [
            (0, 2500),
            (u64::MAX / 100, 2519),
            (u64::MAX / 10, 2602),
            (u64::MAX / 4, 2670),
            (u64::MAX / 2, 2750),
            (u64::MAX / 4 * 3, 2830),
            (u64::MAX / 10 * 9, 2898),
            (u64::MAX / 100 * 99, 2981),
            (u64::MAX, 3000),
        ] {
            assert_eq!(
                source_normal_draw(draw, 2500, 3000),
                Some(want),
                "sourceCDF draw{draw}"
            );
        }
    }
    #[test]
    fn srx3_source_normal_lround_half_and_checked_bounds() {
        assert_eq!(source_normal_draw(u64::MAX / 2, 300, 301), Some(300));
        assert_eq!(source_normal_draw(1_u64 << 63, 300, 301), Some(301));
        assert_eq!(source_normal_draw(0, 9, 8), None);
        assert_eq!(source_normal_draw(0, 0, 30001), None);
        assert_eq!(source_normal_draw(u64::MAX, 0, 30000), Some(30000));
        assert_eq!(source_normal_draw(0, u32::MAX, u32::MAX), Some(u32::MAX));
        assert_eq!(
            source_normal_draw(u64::MAX, u32::MAX - 30000, u32::MAX),
            Some(u32::MAX)
        );
    }
}
