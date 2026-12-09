//! A new user's handle, from the email or the name.
use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

const MAX: usize = 32;

pub fn base(email: Option<&str>, name: Option<&str>) -> String {
    let from = match email.and_then(|e| e.split_once('@')) {
        Some((local, _)) => local,
        None => name.unwrap_or(""),
    };
    let plain: String = from
        .nfd()
        .filter(|c| !is_combining_mark(*c))
        .map(|c| match c {
            'đ' | 'Đ' => 'd',
            c => c,
        })
        .collect::<String>()
        .to_lowercase();
    let mut handle = String::new();
    let mut gap = false;
    for c in plain.chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-') {
            if gap {
                handle.push('-');
            }
            handle.push(c);
            gap = false;
        } else {
            gap = true;
        }
    }
    let trimmed = handle.trim_matches(|c: char| !c.is_ascii_alphanumeric());
    if trimmed.len() < 2 {
        return "user".into();
    }
    trimmed[..trimmed.len().min(MAX)].to_string()
}

/// `base`, then `base2`, `base3`…, never longer than a handle may be.
pub fn with_suffix(base: &str, n: u32) -> String {
    if n < 2 {
        return base.to_string();
    }
    let suffix = n.to_string();
    format!("{}{suffix}", &base[..base.len().min(MAX - suffix.len())])
}

/// What a handle chosen in Profile must match.
pub fn valid(handle: &str) -> bool {
    (2..=MAX).contains(&handle.len())
        && handle
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-'))
        && handle.as_bytes()[0].is_ascii_alphanumeric()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base_from_email_or_name() {
        let of = |e, n| base(e, n);
        assert_eq!(of(Some("Sam.Lee+x@example.test"), None), "sam.lee-x");
        assert_eq!(of(None, Some("Đỗ Thị  Hà!")), "do-thi-ha");
        assert_eq!(of(Some("no-at"), Some("Mai")), "mai");
        assert_eq!(of(Some("a@x"), Some("ignored")), "user");
        assert_eq!(of(None, None), "user");
        assert_eq!(of(Some("__bob__@x"), None), "bob");
        assert_eq!(of(None, Some(&"a".repeat(40))).len(), 32);
    }

    #[test]
    fn suffixes_stay_within_the_limit() {
        assert_eq!(with_suffix("sam", 1), "sam");
        assert_eq!(with_suffix("sam", 2), "sam2");
        let long = "a".repeat(32);
        assert_eq!(with_suffix(&long, 10), format!("{}10", "a".repeat(30)));
    }

    #[test]
    fn what_a_chosen_handle_may_be() {
        assert!(valid("ab") && valid("a.b_c-9"));
        assert!(!valid("a") && !valid("-ab") && !valid("Ab") && !valid("a b") && !valid(&"a".repeat(33)));
    }
}
