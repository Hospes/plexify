//! The order of names in a folder (Kotlin: `FileNameOrder`): which file comes first decides which of two files with the
//! same target keeps it, and which show a season is placed in.

use std::cmp::Ordering;

/// Case aside, with runs of digits compared by value (`E2` before `E10`), the way Windows Explorer and most file
/// managers sort. Names that differ only in case or in leading zeros (`E02`, `E2`) are put in plain string order, so
/// no two different names are equal.
pub fn compare(a: &str, b: &str) -> Ordering {
    let (chars_a, chars_b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    natural(&chars_a, &chars_b).then_with(|| a.cmp(b))
}

fn natural(a: &[char], b: &[char]) -> Ordering {
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        if a[i].is_ascii_digit() && b[j].is_ascii_digit() {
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

/// One letter for one: "İ" sorts as "i", without the dot its lowercase adds.
fn lowercase(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

fn digit_run_end(chars: &[char], start: usize) -> usize {
    start
        + chars[start..]
            .iter()
            .take_while(|c| c.is_ascii_digit())
            .count()
}

fn without_leading_zeros(digits: &[char]) -> &[char] {
    let zeros = digits.iter().take_while(|&&digit| digit == '0').count();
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
        assert_eq!(compare("\u{130}stanbul.mkv", "Matrix.mkv"), Ordering::Less);
        assert_eq!(compare("\u{130}z", "ia"), Ordering::Greater);
    }
}
