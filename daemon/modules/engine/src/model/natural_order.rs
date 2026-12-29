use std::{cmp::Ordering, iter::Peekable, str::Chars};

/// 名前の自然順。数字の並びは数値として、それ以外は大文字と小文字を区別せずに比べ、
/// それでも等しい名前はバイト列の順で決める。
pub(crate) struct NaturalOrder;

impl NaturalOrder {
    pub fn compare(a: &str, b: &str) -> Ordering {
        Self::compare_loosely(a, b).then_with(|| a.cmp(b))
    }

    fn compare_loosely(a: &str, b: &str) -> Ordering {
        let mut a = a.chars().peekable();
        let mut b = b.chars().peekable();

        loop {
            let ordering = match (a.peek().copied(), b.peek().copied()) {
                (None, None) => return Ordering::Equal,
                (None, Some(_)) => return Ordering::Less,
                (Some(_), None) => return Ordering::Greater,
                (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => Self::compare_digits(&Self::take_digits(&mut a), &Self::take_digits(&mut b)),
                (Some(x), Some(y)) => {
                    a.next();
                    b.next();
                    x.to_lowercase().cmp(y.to_lowercase())
                }
            };
            if ordering != Ordering::Equal {
                return ordering;
            }
        }
    }

    fn take_digits(chars: &mut Peekable<Chars<'_>>) -> String {
        let mut digits = String::new();
        while let Some(c) = chars.next_if(char::is_ascii_digit) {
            digits.push(c);
        }
        digits
    }

    /// 桁数に上限を設けないよう、整数へ変換せず、先頭の 0 を除いた桁数と並びで比べる。
    fn compare_digits(a: &str, b: &str) -> Ordering {
        let a = a.trim_start_matches('0');
        let b = b.trim_start_matches('0');
        a.len().cmp(&b.len()).then_with(|| a.cmp(b))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_digits_as_numbers_and_letters_without_case() {
        use Ordering::{Equal, Greater, Less};
        for (a, b, expected) in [
            ("2", "10", Less),
            ("page9", "page10", Less),
            ("a", "B", Less),
            // Equal when the case is ignored or as numbers, so the byte order decides.
            ("A", "a", Less),
            ("a", "a", Equal),
            ("x01", "x1", Less),
            ("x1", "x01", Greater),
            // Longer than u64.
            ("x10000000000000000000000", "x99", Greater),
            ("x10000000000000000000000", "x10000000000000000000001", Less),
        ] {
            assert_eq!(NaturalOrder::compare(a, b), expected, "{a} {b}");
        }
    }
}
