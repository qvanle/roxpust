//! Fractional order keys for siblings: moving one item rewrites one row. Keys are base-62 strings in byte order, so
//! the database column is `collate "C"`. Appending steps one digit, so a long run of appends grows a key by one
//! character every 62 steps. No key ends in `0`, which keeps a gap open below every key.

const DIGITS: &[u8; 62] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
/// The first key of an empty list: the middle of the range.
const FIRST: &str = "V";

fn digit(c: u8) -> usize {
    DIGITS.iter().position(|d| *d == c).unwrap_or(0)
}

fn text(key: Vec<u8>) -> String {
    key.into_iter().map(char::from).collect()
}

/// A key strictly between `a` and `b`; `None` is the start or the end of the list. `a` must come before `b`.
pub fn between(a: Option<&str>, b: Option<&str>) -> String {
    match (a, b) {
        (None, None) => FIRST.into(),
        (Some(a), None) => after(a.as_bytes()),
        (None, Some(b)) => before(b.as_bytes()),
        (Some(a), Some(b)) => text(midpoint(a.as_bytes(), Some(b.as_bytes()))),
    }
}

/// Increment the last digit that can be, dropping what follows it; or append.
fn after(a: &[u8]) -> String {
    for i in (0..a.len()).rev() {
        let d = digit(a[i]);
        if d < DIGITS.len() - 1 {
            let mut key = a[..i].to_vec();
            key.push(DIGITS[d + 1]);
            return text(key);
        }
    }
    let mut key = a.to_vec();
    key.push(DIGITS[1]);
    text(key)
}

/// Decrement the last digit, or, at the bottom, extend downwards.
fn before(b: &[u8]) -> String {
    let (last, head) = b.split_last().map_or((b'1', &[][..]), |(l, h)| (*l, h));
    let mut key = head.to_vec();
    let d = digit(last);
    if d > 1 {
        key.push(DIGITS[d - 1]);
    } else {
        key.extend([DIGITS[0], DIGITS[DIGITS.len() - 1]]);
    }
    text(key)
}

/// Halfway between, digit by digit. `a` may be empty (the bottom) and `b` absent (the top).
fn midpoint(a: &[u8], b: Option<&[u8]>) -> Vec<u8> {
    let rest = |from: usize| a.get(from..).unwrap_or(&[]);
    if let Some(b) = b {
        let n = (0..b.len())
            .take_while(|&n| a.get(n).copied().unwrap_or(DIGITS[0]) == b[n])
            .count();
        if n > 0 {
            let mut key = b[..n].to_vec();
            key.extend(midpoint(rest(n), Some(&b[n..])));
            return key;
        }
    }
    let low = a.first().map_or(0, |c| digit(*c));
    let high = b.and_then(|b| b.first()).map_or(DIGITS.len(), |c| digit(*c));
    if high.saturating_sub(low) > 1 {
        return vec![DIGITS[(low + high).div_ceil(2)]];
    }
    match b {
        Some(b) if b.len() > 1 => b[..1].to_vec(),
        // adjacent first digits: keep a's, and find room above the rest of a
        _ => {
            let mut key = vec![DIGITS[low]];
            key.extend(midpoint(rest(1), None));
            key
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_prototype_keys() {
        assert_eq!(between(None, None), "V");
        assert_eq!(between(Some("V"), None), "W");
        assert_eq!(between(Some("z"), None), "z1");
        assert_eq!(between(None, Some("V")), "U");
        assert_eq!(between(None, Some("1")), "0z");
        assert_eq!(between(Some("V"), Some("W")), "VV");
        assert_eq!(between(Some("A"), Some("C")), "B");
    }

    #[test]
    fn keys_stay_strictly_in_order() {
        let mut keys = vec![between(None, None)];
        // a fixed scramble of positions: front, back and middle
        for i in 0..600usize {
            let at = (i * 7919) % (keys.len() + 1);
            let a = (at > 0).then(|| keys[at - 1].clone());
            let b = keys.get(at).cloned();
            let key = between(a.as_deref(), b.as_deref());
            assert!(!key.ends_with('0'), "{key}");
            assert!(a.is_none_or(|a| a < key) && b.is_none_or(|b| key < b), "{key}");
            keys.insert(at, key);
        }
    }
}
