//! The difference between two texts, word by word (Myers' shortest edit script).
use crate::api::{DocDiffPartsItem, DocDiffPartsItemOp as Op};

/// Past this many edits the changed middle is shown as removed and added whole.
const MAX_EDITS: isize = 4_000;

/// Runs of white space and runs of everything else; together they are the text.
fn tokens(text: &str) -> Vec<&str> {
    let space = |c: char| matches!(c, ' ' | '\t' | '\n' | '\u{b}' | '\u{c}' | '\r');
    let mut out = Vec::new();
    let mut start = 0;
    let mut last = None;
    for (at, c) in text.char_indices() {
        if last.is_some_and(|was| was != space(c)) {
            out.push(&text[start..at]);
            start = at;
        }
        last = Some(space(c));
    }
    if start < text.len() {
        out.push(&text[start..]);
    }
    out
}

/// Joins runs of the same kind; empty text is dropped.
fn add(out: &mut Vec<DocDiffPartsItem>, op: Op, text: &str) {
    if text.is_empty() {
        return;
    }
    match out.last_mut() {
        Some(last) if last.op == op => last.text.push_str(text),
        _ => out.push(DocDiffPartsItem {
            op,
            text: text.to_string(),
        }),
    }
}

pub fn words(from: &str, to: &str) -> Vec<DocDiffPartsItem> {
    let (a, b) = (tokens(from), tokens(to));
    let head = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let tail = a[head..]
        .iter()
        .rev()
        .zip(b[head..].iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let (x, y) = (&a[head..a.len() - tail], &b[head..b.len() - tail]);
    let mut out = Vec::new();
    add(&mut out, Op::Eq, &a[..head].concat());
    match edits(x, y) {
        Some(script) => {
            for (op, text) in script {
                add(&mut out, op, text);
            }
        }
        None => {
            add(&mut out, Op::Del, &x.concat());
            add(&mut out, Op::Ins, &y.concat());
        }
    }
    add(&mut out, Op::Eq, &a[a.len() - tail..].concat());
    out
}

/// The shortest script turning `a` into `b`; `None` when they differ in more than `MAX_EDITS` places.
fn edits<'a>(a: &[&'a str], b: &[&'a str]) -> Option<Vec<(Op, &'a str)>> {
    let (n, m) = (a.len() as isize, b.len() as isize);
    let max = (n + m).min(MAX_EDITS);
    let off = max + 1;
    let mut v = vec![0isize; (2 * max + 3) as usize];
    // what step d reached, for diagonals -d..=d
    let mut trace: Vec<Vec<isize>> = Vec::new();
    let mut done = n == 0 && m == 0;
    let mut d = 0;
    while d <= max && !done {
        let mut k = -d;
        while k <= d {
            let at = |k: isize| v[(off + k) as usize];
            let mut x = if k == -d || (k != d && at(k - 1) < at(k + 1)) {
                at(k + 1)
            } else {
                at(k - 1) + 1
            };
            let mut y = x - k;
            while x < n && y < m && a[x as usize] == b[y as usize] {
                x += 1;
                y += 1;
            }
            v[(off + k) as usize] = x;
            if x >= n && y >= m {
                done = true;
                break;
            }
            k += 2;
        }
        trace.push(v[(off - d) as usize..=(off + d) as usize].to_vec());
        d += 1;
    }
    if !done {
        return None;
    }
    let mut out = Vec::new();
    let (mut x, mut y) = (n, m);
    for d in (0..trace.len() as isize).rev() {
        if x == 0 && y == 0 {
            break;
        }
        let k = x - y;
        let (px, py) = if d == 0 {
            (0, 0)
        } else {
            let at = |k: isize| trace[(d - 1) as usize][(k + d - 1) as usize];
            let from = if k == -d || (k != d && at(k - 1) < at(k + 1)) {
                k + 1
            } else {
                k - 1
            };
            (at(from), at(from) - from)
        };
        while x > px && y > py {
            x -= 1;
            y -= 1;
            out.push((Op::Eq, a[x as usize]));
        }
        if d > 0 {
            if x == px {
                y -= 1;
                out.push((Op::Ins, b[y as usize]));
            } else {
                x -= 1;
                out.push((Op::Del, a[x as usize]));
            }
        }
    }
    out.reverse();
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(from: &str, to: &str) -> Vec<String> {
        words(from, to).iter().map(|p| format!("{}:{}", p.op, p.text)).collect()
    }

    #[test]
    fn words_that_changed() {
        assert_eq!(
            shown("weekly sync notes\n", "weekly stand-up notes\n"),
            ["eq:weekly ", "del:sync", "ins:stand-up", "eq: notes\n"]
        );
        assert_eq!(shown("", ""), Vec::<String>::new());
        assert_eq!(shown("same text", "same text"), ["eq:same text"]);
        assert_eq!(shown("", "new words"), ["ins:new words"]);
        assert_eq!(shown("old words", ""), ["del:old words"]);
    }

    #[test]
    fn both_sides_can_be_read_back() {
        let from = "the quick brown fox jumps over the lazy dog and rests";
        let to = "a quick red fox leaps over the dog, then rests well";
        let parts = words(from, to);
        let side = |not: Op| {
            parts
                .iter()
                .filter(|p| p.op != not)
                .map(|p| p.text.as_str())
                .collect::<String>()
        };
        assert_eq!(side(Op::Ins), from);
        assert_eq!(side(Op::Del), to);
    }

    #[test]
    fn too_many_edits_show_the_middle_whole() {
        let from = format!("start {}end", "a ".repeat(3_000));
        let to = format!("start {}end", "b ".repeat(3_000));
        let parts = words(&from, &to);
        assert_eq!(parts.len(), 4);
        assert_eq!(parts[0].text, "start ");
    }
}
