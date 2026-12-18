//! Kotlin's rules for comparing `Double`s, where they differ from IEEE comparisons (`<`, `f64::max`).

use std::cmp::Ordering;

/// `Double.compareTo`, which `maxBy`, `maxByOrNull` and `sortedBy` use: NaN is above every number and equal to itself,
/// and -0.0 is below 0.0.
pub fn compare(a: f64, b: f64) -> Ordering {
    match (a.is_nan(), b.is_nan()) {
        (true, true) => Ordering::Equal,
        (true, false) => Ordering::Greater,
        (false, true) => Ordering::Less,
        (false, false) => a.total_cmp(&b),
    }
}

/// `Double.equals`, which data classes use: NaN equals NaN, and 0.0 differs from -0.0.
pub fn equals(a: f64, b: f64) -> bool {
    compare(a, b) == Ordering::Equal
}

/// `maxOf(a, b)`, which `maxOfOrNull` uses: NaN when either is NaN, and 0.0 above -0.0.
pub fn max(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if compare(a, b) == Ordering::Less {
        b
    } else {
        a
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nan_and_zero_follow_kotlin() {
        assert_eq!(compare(f64::NAN, f64::INFINITY), Ordering::Greater);
        assert_eq!(compare(-f64::NAN, f64::NAN), Ordering::Equal);
        assert_eq!(compare(-0.0, 0.0), Ordering::Less);
        assert!(equals(f64::NAN, f64::NAN));
        assert!(!equals(0.0, -0.0));
        assert!(max(1.0, f64::NAN).is_nan());
        assert_eq!(max(-0.0, 0.0).to_bits(), 0.0f64.to_bits());
        assert_eq!(max(0.0, -0.0).to_bits(), 0.0f64.to_bits());
    }
}
