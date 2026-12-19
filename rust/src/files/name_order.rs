//! The order of names in a folder (Kotlin: `FileNameOrder`): which file comes first decides which of two files with the
//! same target keeps it, and which show a season is placed in.

use std::cmp::Ordering;

use crate::kotlin::text;

/// Case aside, with runs of digits compared by value (`E2` before `E10`), the way Windows Explorer and most file
/// managers sort. Names that differ only in case or in leading zeros (`E02`, `E2`) are put in plain string order, so
/// no two different names are equal. Compares UTF-16 units, as Kotlin does.
pub fn compare(a: &str, b: &str) -> Ordering {
    let a: Vec<u16> = a.encode_utf16().collect();
    let b: Vec<u16> = b.encode_utf16().collect();
    natural(&a, &b).then_with(|| a.cmp(&b))
}

fn is_digit(unit: u16) -> bool {
    (u16::from(b'0')..=u16::from(b'9')).contains(&unit)
}

/// `Char.lowercaseChar()` of one UTF-16 unit; half of a surrogate pair stays as it is.
fn lowercase(unit: u16) -> u16 {
    char::from_u32(u32::from(unit)).map_or(unit, |c| text::lowercase_char(c) as u32 as u16)
}

fn natural(a: &[u16], b: &[u16]) -> Ordering {
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        if is_digit(a[i]) && is_digit(b[j]) {
            let end_a = digit_run_end(a, i);
            let end_b = digit_run_end(b, j);
            let number_a = without_leading_zeros(&a[i..end_a]);
            let number_b = without_leading_zeros(&b[j..end_b]);
            // Without leading zeros, a longer number is a larger one; the same length compares digit by digit.
            let by_value = number_a
                .len()
                .cmp(&number_b.len())
                .then_with(|| number_a.cmp(number_b));
            if by_value != Ordering::Equal {
                return by_value;
            }
            i = end_a;
            j = end_b;
        } else {
            let by_char = lowercase(a[i]).cmp(&lowercase(b[j]));
            if by_char != Ordering::Equal {
                return by_char;
            }
            i += 1;
            j += 1;
        }
    }
    (a.len() - i).cmp(&(b.len() - j))
}

fn digit_run_end(units: &[u16], start: usize) -> usize {
    start
        + units[start..]
            .iter()
            .take_while(|&&unit| is_digit(unit))
            .count()
}

fn without_leading_zeros(digits: &[u16]) -> &[u16] {
    let zeros = digits
        .iter()
        .take_while(|&&unit| unit == u16::from(b'0'))
        .count();
    &digits[zeros..]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_compare_by_value_and_case_is_ignored() {
        let mut names = vec!["E10", "e2", "E02", "E1", "E2", "a"];
        names.sort_by(|a, b| compare(a, b));
        assert_eq!(names, ["a", "E1", "E02", "E2", "e2", "E10"]);
        assert_eq!(compare("Show 1.mkv", "Show 1a.mkv"), Ordering::Less);
        assert_eq!(compare("x", "x"), Ordering::Equal);
    }
}
