//! Kotlin/Native's Unicode data (Unicode 13.0 in Kotlin 2.4.20; Rust's own tables are newer), as the Kotlin test
//! `UnicodeExportTest` exports it to `testdata/unicode/kotlin-unicode.txt`. The file is built into the binary.

use std::collections::HashMap;
use std::sync::LazyLock;

const DATA: &str = include_str!("../../../testdata/unicode/kotlin-unicode.txt");

/// The parsed data.
struct Data {
    /// `Char.category.code` of every BMP char, as an index into [`CATEGORIES`].
    categories: Vec<u8>,
    lowercase_char: HashMap<u16, u16>,
    uppercase_char: HashMap<u16, u16>,
    /// `Char.uppercase()` where it changes the char.
    uppercase: HashMap<u16, Vec<char>>,
    /// `String.lowercase()` of a string of one code point, where it changes it.
    lowercase: HashMap<u32, Vec<char>>,
    /// Code point ranges `String.lowercase()` treats as cased (and not case-ignorable) for a final sigma.
    cased: Vec<(u32, u32)>,
    /// Code point ranges it treats as case-ignorable.
    ignorable: Vec<(u32, u32)>,
}

/// The two-letter general category codes, as Kotlin's `CharCategory.code` gives them.
const CATEGORIES: [&str; 30] = [
    "Cn", "Lu", "Ll", "Lt", "Lm", "Lo", "Mn", "Me", "Mc", "Nd", "Nl", "No", "Zs", "Zl", "Zp", "Cc",
    "Cf", "Co", "Cs", "Pd", "Ps", "Pe", "Pc", "Po", "Sm", "Sc", "Sk", "So", "Pi", "Pf",
];

static DATA_PARSED: LazyLock<Data> = LazyLock::new(parse);

fn hex(field: &str) -> u32 {
    u32::from_str_radix(field, 16)
        .unwrap_or_else(|_| panic!("kotlin-unicode.txt: bad hex {field:?}"))
}

fn bmp(field: &str) -> u16 {
    u16::try_from(hex(field)).expect("kotlin-unicode.txt: a BMP char")
}

fn chars(fields: &[&str]) -> Vec<char> {
    fields
        .iter()
        .map(|field| char::from_u32(hex(field)).expect("kotlin-unicode.txt: a code point"))
        .collect()
}

fn parse() -> Data {
    let mut data = Data {
        categories: vec![0; 0x10000],
        lowercase_char: HashMap::new(),
        uppercase_char: HashMap::new(),
        uppercase: HashMap::new(),
        lowercase: HashMap::new(),
        cased: Vec::new(),
        ignorable: Vec::new(),
    };
    for line in DATA
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
    {
        let fields: Vec<&str> = line.split(' ').collect();
        match fields[0] {
            "category" => {
                let index = CATEGORIES
                    .iter()
                    .position(|code| *code == fields[3])
                    .expect("a known category") as u8;
                for code in hex(fields[1])..=hex(fields[2]) {
                    data.categories[code as usize] = index;
                }
            }
            "lowercaseChar" => {
                data.lowercase_char.insert(bmp(fields[1]), bmp(fields[2]));
            }
            "uppercaseChar" => {
                data.uppercase_char.insert(bmp(fields[1]), bmp(fields[2]));
            }
            "uppercase" => {
                data.uppercase.insert(bmp(fields[1]), chars(&fields[2..]));
            }
            "lowercase" => {
                data.lowercase.insert(hex(fields[1]), chars(&fields[2..]));
            }
            "cased" => data.cased.push((hex(fields[1]), hex(fields[2]))),
            "ignorable" => data.ignorable.push((hex(fields[1]), hex(fields[2]))),
            other => panic!("kotlin-unicode.txt: unknown line kind {other:?}"),
        }
    }
    data
}

/// `Char.category.code` of a BMP char ("Lu", "Nd", …); `None` outside the BMP, where Kotlin has no single `Char`.
pub fn category(c: char) -> Option<&'static str> {
    let code = usize::try_from(u32::from(c))
        .ok()
        .filter(|&code| code <= 0xFFFF)?;
    Some(CATEGORIES[usize::from(DATA_PARSED.categories[code])])
}

/// The BMP chars for which [predicate] holds on their category code, as inclusive ranges.
pub fn bmp_ranges(predicate: impl Fn(char, &str) -> bool) -> Vec<(u32, u32)> {
    let mut ranges: Vec<(u32, u32)> = Vec::new();
    for code in 0..=0xFFFFu32 {
        let Some(c) = char::from_u32(code) else {
            continue;
        };
        let category = CATEGORIES[usize::from(DATA_PARSED.categories[code as usize])];
        if !predicate(c, category) {
            continue;
        }
        match ranges.last_mut() {
            Some((_, last)) if *last + 1 == code => *last = code,
            _ => ranges.push((code, code)),
        }
    }
    ranges
}

fn mapped(map: &HashMap<u16, u16>, c: char) -> char {
    u16::try_from(u32::from(c))
        .ok()
        .and_then(|code| map.get(&code))
        .and_then(|&mapped| char::from_u32(u32::from(mapped)))
        .unwrap_or(c)
}

/// `Char.lowercaseChar()`; a char outside the BMP (two `Char`s in Kotlin) stays as it is.
pub fn lowercase_char(c: char) -> char {
    mapped(&DATA_PARSED.lowercase_char, c)
}

/// `Char.uppercaseChar()`; a char outside the BMP stays as it is.
pub fn uppercase_char(c: char) -> char {
    mapped(&DATA_PARSED.uppercase_char, c)
}

/// `Char.uppercase()` of a BMP char; `None` when it leaves the char as it is.
pub fn uppercase(c: char) -> Option<&'static [char]> {
    let code = u16::try_from(u32::from(c)).ok()?;
    DATA_PARSED.uppercase.get(&code).map(Vec::as_slice)
}

/// `String.lowercase()` of one code point without context; `None` when it leaves it as it is.
pub fn lowercase_code_point(c: char) -> Option<&'static [char]> {
    DATA_PARSED.lowercase.get(&u32::from(c)).map(Vec::as_slice)
}

/// Kotlin's simple case mappings of every BMP char, and who maps to what: for `IGNORE_CASE` in the regex translation.
pub struct CaseTables {
    /// `lowercaseChar()` and `uppercaseChar()` of each BMP char, by code.
    pub lower: Vec<u16>,
    pub upper: Vec<u16>,
    /// The chars whose `lowercaseChar()` is the key.
    pub by_lower: HashMap<u16, Vec<u16>>,
    /// The chars whose `uppercaseChar()` is the key.
    pub by_upper: HashMap<u16, Vec<u16>>,
    /// The chars whose `uppercaseChar().lowercaseChar()` is the key.
    pub by_lower_of_upper: HashMap<u16, Vec<u16>>,
}

static CASE_TABLES: LazyLock<CaseTables> = LazyLock::new(|| {
    let data = &*DATA_PARSED;
    let all = 0..=0xFFFFu16;
    let lower: Vec<u16> = all
        .clone()
        .map(|code| *data.lowercase_char.get(&code).unwrap_or(&code))
        .collect();
    let upper: Vec<u16> = all
        .clone()
        .map(|code| *data.uppercase_char.get(&code).unwrap_or(&code))
        .collect();
    let mut tables = CaseTables {
        by_lower: HashMap::new(),
        by_upper: HashMap::new(),
        by_lower_of_upper: HashMap::new(),
        lower,
        upper,
    };
    for code in all {
        let (l, u) = (
            tables.lower[usize::from(code)],
            tables.upper[usize::from(code)],
        );
        let lu = tables.lower[usize::from(u)];
        tables.by_lower.entry(l).or_default().push(code);
        tables.by_upper.entry(u).or_default().push(code);
        tables.by_lower_of_upper.entry(lu).or_default().push(code);
    }
    tables
});

pub fn case_tables() -> &'static CaseTables {
    &CASE_TABLES
}

fn in_ranges(ranges: &[(u32, u32)], c: char) -> bool {
    let code = u32::from(c);
    let index = ranges.partition_point(|&(_, last)| last < code);
    ranges.get(index).is_some_and(|&(first, _)| first <= code)
}

/// Whether `String.lowercase()` treats [c] as cased (and not case-ignorable) when it decides on a final sigma.
pub fn is_cased(c: char) -> bool {
    in_ranges(&DATA_PARSED.cased, c)
}

/// Whether `String.lowercase()` treats [c] as case-ignorable when it decides on a final sigma.
pub fn is_case_ignorable(c: char) -> bool {
    in_ranges(&DATA_PARSED.ignorable, c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_data_is_kotlins_unicode_13() {
        assert_eq!(category('A'), Some("Lu"));
        assert_eq!(
            category('\u{2C2F}'),
            Some("Cn"),
            "U+2C2F is a letter only since Unicode 14"
        );
        assert_eq!(category('\u{1D538}'), None);
        assert_eq!(lowercase_char('\u{0130}'), 'i');
        assert_eq!(
            lowercase_char('\u{A7C0}'),
            '\u{A7C0}',
            "U+A7C0 has a lowercase only since Unicode 14"
        );
        assert_eq!(
            uppercase_char('\u{A7C1}'),
            '\u{A7C1}',
            "and U+A7C1 an uppercase"
        );
        assert_eq!(uppercase_char('\u{1F80}'), '\u{1F88}');
        assert_eq!(uppercase('\u{00DF}'), Some(&['S', 'S'][..]));
        assert_eq!(
            lowercase_code_point('\u{0130}'),
            Some(&['i', '\u{0307}'][..])
        );
        assert_eq!(lowercase_code_point('\u{10400}'), Some(&['\u{10428}'][..]));
        assert!(is_cased('a') && !is_case_ignorable('a'));
        assert!(is_case_ignorable('\u{0301}') && !is_cased('\u{0301}'));
        assert!(!is_cased('1') && !is_case_ignorable('1'));
    }
}
