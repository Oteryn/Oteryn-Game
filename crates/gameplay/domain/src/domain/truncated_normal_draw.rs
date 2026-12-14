/// Map a deterministic draw to Crystal 201189f8's inclusive truncated-normal interval
/// (`src/utils/tools.cpp:442-450`). Use mean 0.5 and deviation 0.25 on [0, 1],
/// then round the scaled fraction to the nearest integer as in `lround`.
pub fn truncated_normal_draw(draw: u64, minimum: u32, maximum: u32) -> Option<u32> {
    let span = maximum.checked_sub(minimum)?;
    if span == 0 {
        return Some(minimum);
    }
    let mut lower = 0;
    let mut upper = span;
    while lower < upper {
        let middle = lower + (upper - lower) / 2;
        // The upper lround boundary is v=(middle+0.5)/span. On the
        // standardized normal axis z=4v-2, always inside[-2,2].
        let z = (4 * i128::from(middle) + 2 - 2 * i128::from(span)) * SCALE / i128::from(span);
        let numerator = normal_integral(z) + INTEGRAL_TWO;
        let denominator = 2 * INTEGRAL_TWO;
        let lhs = u128::from(draw) * u128::try_from(denominator).ok()?;
        let rhs = u128::try_from(numerator).ok()? << 64;
        // Equality belongs to the next integer: source lround rounds a
        // nonnegative half away from zero, rather than ties-to-even.
        if lhs < rhs {
            upper = middle;
        } else {
            lower = middle + 1;
        }
    }
    minimum.checked_add(lower)
}

const SCALE: i128 = 1_i128 << 60;
const INTEGRAL_TWO: i128 = normal_integral(2 * SCALE);

// The normalizing sqrt(2*pi) cancels in the truncated-CDF ratio:
// F(z)=(I(z)+I(2))/(2*I(2)), I(z)=integral_0^z exp(-t*t/2)dt.
// Integrate its alternating Taylor series in Q60. At|z|<=2 each
// un-divided term is at most4*SCALE; multiplication by z*z is at
// most16*SCALE^2<2^125, within i128. Forty terms put the analytic
// remainder below2e-39; integer rounding dominates at Q60 precision.
// No platform floating point/transcendental implementation enters replay.
const fn normal_integral(z: i128) -> i128 {
    if z < 0 {
        return -normal_integral(-z);
    }
    let square = z * z / SCALE;
    let mut term = z;
    let mut sum = z;
    let mut n = 1;
    while n <= 40 {
        term = -(term * square / SCALE) / (2 * n);
        sum += term / (2 * n + 1);
        n += 1;
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::truncated_normal_draw;

    #[test]
    fn creature_melee_draw_follows_crystal_truncated_normal() {
        // Dragon's melee range (Crystal 201189f8, data-crystal/monster/dragons/dragon.lua:112).
        // Expected values are the conditional CDF quantiles rounded on that range.
        for (draw, expected) in [
            (0, 0),
            (u64::MAX / 100, 5),
            (u64::MAX / 10, 24),
            (u64::MAX / 4, 41),
            (u64::MAX / 2, 60),
            (u64::MAX / 4 * 3, 79),
            (u64::MAX / 10 * 9, 96),
            (u64::MAX / 100 * 99, 115),
            (u64::MAX, 120),
        ] {
            assert_eq!(truncated_normal_draw(draw, 0, 120), Some(expected));
        }
        assert_eq!(truncated_normal_draw(u64::MAX, 0, 0), Some(0));
        assert_eq!(truncated_normal_draw(u64::MAX, 0, u32::MAX), Some(u32::MAX));
    }
}
