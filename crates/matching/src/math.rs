//! The math functions a score depends on, computed step by step as Go's `math` package does.
//! [`ln`] weighs the words of a name; the others measure distances.
//!
//! The standard library calls the platform's libm, whose last bit is not Go's and may change from
//! one platform to the next. These use only `+ - * /`, so a score is the same number everywhere.
//! Never write `mul_add` in this crate: the scores are those of Go on amd64, which fuses nothing.

use std::f64::consts::{FRAC_1_SQRT_2, FRAC_PI_2, FRAC_PI_4};

/// Natural logarithm of a positive, normal number, by the method of FreeBSD's `e_log.c`.
///
/// It is only asked for ratios of counts, so zero, infinity and subnormal numbers have no answer
/// here.
pub(crate) fn ln(x: f64) -> f64 {
    const LN2_HI: f64 = 0.6931471803691238;
    const LN2_LO: f64 = 1.9082149292705877e-10;
    const L1: f64 = 0.6666666666666735;
    const L2: f64 = 0.3999999999940942;
    const L3: f64 = 0.2857142874366239;
    const L4: f64 = 0.22222198432149784;
    const L5: f64 = 0.1818357216161805;
    const L6: f64 = 0.15313837699209373;
    const L7: f64 = 0.14798198605116586;
    debug_assert!(x > 0.0 && x.is_normal());

    // x = m * 2^k with m in [0.5, 1)
    let bits = x.to_bits();
    let mut m = f64::from_bits(bits & 0x000F_FFFF_FFFF_FFFF | 0x3FE0_0000_0000_0000);
    let mut k = ((bits >> 52) as i32 - 0x3FE) as f64;
    if m <= FRAC_1_SQRT_2 {
        m *= 2.0;
        k -= 1.0;
    }
    let f = m - 1.0;
    let s = f / (2.0 + f);
    let s2 = s * s;
    let s4 = s2 * s2;
    let t1 = s2 * (L1 + s4 * (L3 + s4 * (L5 + s4 * L7)));
    let t2 = s4 * (L2 + s4 * (L4 + s4 * L6));
    let r = t1 + t2;
    let half_square = 0.5 * f * f;
    k * LN2_HI - ((half_square - (s * (half_square + r) + k * LN2_LO)) - f)
}

/// Sine of an angle in radians, by the method of the Cephes library, as [`cos`] and [`atan`] are.
pub(crate) fn sin(x: f64) -> f64 {
    if x == 0.0 {
        return x;
    }
    let (octant, z) = reduce(x.abs());
    let y = if matches!(octant % 4, 1 | 2) {
        cos_series(z)
    } else {
        sin_series(z)
    };
    if (octant > 3) != (x < 0.0) { -y } else { y }
}

pub(crate) fn cos(x: f64) -> f64 {
    let (octant, z) = reduce(x.abs());
    let y = if matches!(octant % 4, 1 | 2) {
        sin_series(z)
    } else {
        cos_series(z)
    };
    if matches!(octant, 2..=5) { -y } else { y }
}

/// The octant of an angle, made even, and what is left of the angle. Exact below 2^29, far beyond
/// any angle made of degrees.
///
/// Made even, the octant is 0, 2, 4 or 6 and the rest lies within π/4 of zero, where the series
/// hold. π/4 is taken off in three parts of falling size, because in one part it would lose the
/// bits that an `f64` cannot hold.
fn reduce(x: f64) -> (u64, f64) {
    const FOUR_OVER_PI: f64 = 1.2732395447351628;
    const PI4A: f64 = 0.7853981256484985;
    const PI4B: f64 = 3.774894707930798e-08;
    const PI4C: f64 = 2.6951514290790595e-15;
    let octant = (x * FOUR_OVER_PI) as u64;
    let octant = octant + octant % 2;
    let y = octant as f64;
    (octant % 8, ((x - y * PI4A) - y * PI4B) - y * PI4C)
}

/// Sine within π/4 of zero. How the products nest is the order they are rounded in: do not rewrite
/// it, here or in the other series.
fn sin_series(z: f64) -> f64 {
    const S: [f64; 6] = [
        1.5896230157654656e-10,
        -2.5050747762857807e-08,
        2.7557313621385722e-06,
        -0.0001984126982958954,
        0.008333333333322118,
        -0.1666666666666663,
    ];
    let zz = z * z;
    z + z * zz * ((((((S[0] * zz) + S[1]) * zz + S[2]) * zz + S[3]) * zz + S[4]) * zz + S[5])
}

/// Cosine within π/4 of zero.
fn cos_series(z: f64) -> f64 {
    const C: [f64; 6] = [
        -1.1358536521387682e-11,
        2.087570084197473e-09,
        -2.755731417929674e-07,
        2.4801587288851704e-05,
        -0.0013888888888873056,
        0.041666666666666595,
    ];
    let zz = z * z;
    1.0 - 0.5 * zz + zz * zz * ((((((C[0] * zz) + C[1]) * zz + C[2]) * zz + C[3]) * zz + C[4]) * zz + C[5])
}

/// The angle of the point (`x`, `y`), both at least 0 as a haversine makes them. The signs and
/// quadrants of a general `atan2` are not handled.
pub(crate) fn atan2(y: f64, x: f64) -> f64 {
    if y == 0.0 {
        return 0.0;
    }
    if x == 0.0 {
        return FRAC_PI_2;
    }
    atan(y / x)
}

/// Arc tangent of a positive number. The series holds up to 0.66; larger numbers are turned by π/4
/// or π/2 into its range.
fn atan(x: f64) -> f64 {
    /// π/2 less its nearest `f64`.
    const MORE_BITS: f64 = 6.123233995736766e-17;
    const TAN_3_PI_8: f64 = 2.414213562373095;
    if x <= 0.66 {
        atan_series(x)
    } else if x > TAN_3_PI_8 {
        FRAC_PI_2 - atan_series(1.0 / x) + MORE_BITS
    } else {
        FRAC_PI_4 + atan_series((x - 1.0) / (x + 1.0)) + 0.5 * MORE_BITS
    }
}

/// Arc tangent of a number from 0 to 0.66.
fn atan_series(x: f64) -> f64 {
    const P: [f64; 5] = [
        -0.8750608600031904,
        -16.157537187333652,
        -75.00855792314705,
        -122.88666844901361,
        -64.85021904942025,
    ];
    const Q: [f64; 5] = [
        24.858464901423062,
        165.02700983169885,
        432.88106049129027,
        485.3903996359137,
        194.5506571482614,
    ];
    let z = x * x;
    let z = z * ((((P[0] * z + P[1]) * z + P[2]) * z + P[3]) * z + P[4])
        / (((((z + Q[0]) * z + Q[1]) * z + Q[2]) * z + Q[3]) * z + Q[4]);
    x * z + x
}
