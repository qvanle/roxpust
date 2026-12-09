//! The structure guard: every create, move, rename and type change comes here, and a refusal names the rule. The
//! `docs_guard` trigger holds the same parent rules as a backstop.
use crate::api::DocType;
use crate::platform::error::{ApiError, Result};

/// The sub-docs every cycle gets, in order; dailies are added one by one.
pub const FIXED_SUBDOCS: [&str; 6] = ["brief", "scope", "team", "risks", "kickoff", "review"];

/// The type of parent a doc needs; `None` is the root of its area (a free doc may also sit under a free doc).
pub fn parent_type(of: DocType) -> Option<DocType> {
    match of {
        DocType::Pillar | DocType::Free => None,
        DocType::Strategy => Some(DocType::Pillar),
        DocType::Tactic => Some(DocType::Strategy),
        DocType::Plan => Some(DocType::Tactic),
        DocType::Cycle => Some(DocType::Plan),
        DocType::Subdoc => Some(DocType::Cycle),
    }
}

/// The type a new doc under this one gets when none is named.
pub fn child_type(of: DocType) -> Option<DocType> {
    match of {
        DocType::Pillar => Some(DocType::Strategy),
        DocType::Strategy => Some(DocType::Tactic),
        DocType::Tactic => Some(DocType::Plan),
        DocType::Plan => Some(DocType::Cycle),
        DocType::Free => Some(DocType::Free),
        DocType::Cycle | DocType::Subdoc => None,
    }
}

/// Pillars to cycles are Draft or Ratified.
pub fn has_status(of: DocType) -> bool {
    !matches!(of, DocType::Subdoc | DocType::Free)
}

pub fn refuse(rule: impl Into<String>) -> ApiError {
    ApiError::rule("guard.parent_type").detail(rule)
}

fn title_rule(rule: impl Into<String>) -> ApiError {
    ApiError::rule("guard.title").detail(rule)
}

fn type_change(rule: &str) -> ApiError {
    ApiError::rule("guard.type_change").detail(rule)
}

pub fn fixed_subdoc(rule: &str) -> ApiError {
    ApiError::rule("guard.fixed_subdoc").detail(rule)
}

/// Whether a doc of this type may sit under a parent of that type, or, with no parent, at that root.
pub fn require_fits(of: DocType, parent: Option<DocType>, root: Option<&str>) -> Result<()> {
    match of {
        DocType::Free => {
            let fits = match parent {
                None => root == Some("free"),
                Some(p) => p == DocType::Free,
            };
            if !fits {
                return Err(refuse("A free doc must sit in the free area"));
            }
        }
        DocType::Pillar => {
            if parent.is_some() || root != Some("chain") {
                return Err(refuse("A pillar must sit at the chain root"));
            }
        }
        _ => {
            let needed = parent_type(of);
            if parent != needed {
                let needed = needed.map_or_else(String::new, |p| p.to_string());
                return Err(refuse(format!("A {of} must sit under a {needed}")));
            }
        }
    }
    Ok(())
}

/// `Plan N`, optionally followed by `: name`.
fn plan_number(title: &str) -> Option<&str> {
    let rest = title.strip_prefix("Plan ")?;
    let (number, name) = rest.split_at(rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len()));
    let named = name
        .strip_prefix(": ")
        .is_some_and(|n| n.starts_with(|c: char| !c.is_whitespace()) && !n.contains(['\n', '\r']));
    (!number.is_empty() && (name.is_empty() || named)).then_some(number)
}

/// `YYMMDD-slug`.
pub fn is_cycle_name(name: &str) -> bool {
    let Some((date, slug)) = name.split_once('-') else {
        return false;
    };
    date.len() == 6
        && date.bytes().all(|b| b.is_ascii_digit())
        && slug
            .split('-')
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()))
}

/// Plans and cycles keep their number.
pub fn require_title(of: DocType, number: Option<i32>, title: &str) -> Result<()> {
    if title.trim().is_empty() {
        return Err(ApiError::rule("validation.required").detail("A title is required"));
    }
    if title.encode_utf16().count() > 200 {
        return Err(ApiError::rule("validation.too_long").detail("A title has at most 200 characters"));
    }
    let number = number.unwrap_or_default();
    let own = |digits: &str| digits.parse() == Ok(number);
    match of {
        DocType::Plan if !plan_number(title).is_some_and(own) => Err(title_rule(format!(
            "A plan is titled \"Plan {number}\", optionally followed by \": name\""
        ))),
        DocType::Cycle
            if !title
                .strip_prefix("Cycle ")
                .and_then(|t| t.split_once(": "))
                .is_some_and(|(digits, name)| own(digits) && is_cycle_name(name)) =>
        {
            Err(title_rule(format!(
                "A cycle is titled \"Cycle {number}: YYMMDD-slug\", for example \"Cycle {number}: 261130-ke-hoach\""
            )))
        }
        _ => Ok(()),
    }
}

/// Only pillars, strategies, tactics and free docs change type, and only if the doc still fits where it is and its
/// children still fit under it.
pub fn require_retype(from: DocType, to: DocType, parent: Option<DocType>, area: &str, children: &[DocType]) -> Result<()> {
    let retypable = |t| matches!(t, DocType::Pillar | DocType::Strategy | DocType::Tactic | DocType::Free);
    if !retypable(from) || !retypable(to) {
        return Err(type_change(
            "Only pillars, strategies, tactics and free docs change type; plans, cycles and sub-docs keep theirs",
        ));
    }
    require_fits(to, parent, parent.is_none().then_some(area))?;
    for &child in children {
        if child == DocType::Free && to == DocType::Free {
            continue;
        }
        if parent_type(child) != Some(to) {
            let needed = parent_type(child).map_or_else(String::new, |p| p.to_string());
            return Err(refuse(format!(
                "Its children would no longer fit: A {child} must sit under a {needed}"
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use DocType::*;

    fn code(r: Result<()>) -> Option<(&'static str, String)> {
        r.err().map(|e| (e.code, e.detail.unwrap_or_default()))
    }

    #[test]
    fn where_each_type_may_sit() {
        assert_eq!(code(require_fits(Pillar, None, Some("chain"))), None);
        assert_eq!(code(require_fits(Cycle, Some(Plan), None)), None);
        assert_eq!(code(require_fits(Free, None, Some("free"))), None);
        assert_eq!(code(require_fits(Free, Some(Free), None)), None);
        let refused = |of, parent, root| code(require_fits(of, parent, root)).unwrap();
        assert_eq!(refused(Cycle, Some(Pillar), None).1, "A cycle must sit under a plan");
        assert_eq!(refused(Pillar, None, Some("free")).1, "A pillar must sit at the chain root");
        assert_eq!(refused(Free, Some(Pillar), None).1, "A free doc must sit in the free area");
        assert_eq!(refused(Strategy, None, Some("chain")).0, "guard.parent_type");
    }

    #[test]
    fn plans_and_cycles_keep_their_number() {
        let ok = |of, title| require_title(of, Some(4), title).is_ok();
        assert!(ok(Plan, "Plan 4") && ok(Plan, "Plan 4: Quarter one"));
        assert!(!ok(Plan, "Plan 5") && !ok(Plan, "Plan 4:x") && !ok(Plan, "Plan 4: ") && !ok(Plan, "Quarter"));
        assert!(ok(Cycle, "Cycle 4: 261130-ke-hoach"));
        for bad in [
            "Cycle 4",
            "Cycle 4: 2611-x",
            "Cycle 4: 261130-",
            "Cycle 4: 261130-X",
            "Cycle 5: 261130-x",
        ] {
            assert!(!ok(Cycle, bad), "{bad}");
        }
        assert_eq!(code(require_title(Free, None, "  ")).unwrap().0, "validation.required");
        assert_eq!(
            code(require_title(Free, None, &"x".repeat(201))).unwrap().0,
            "validation.too_long"
        );
    }

    #[test]
    fn a_type_change_must_still_fit() {
        assert!(require_retype(Strategy, Free, Some(Pillar), "chain", &[]).is_err());
        assert!(require_retype(Free, Pillar, None, "free", &[]).is_err());
        assert!(require_retype(Plan, Free, None, "chain", &[]).is_err());
        let with_child = require_retype(Tactic, Strategy, Some(Pillar), "chain", &[Plan]);
        assert_eq!(
            code(with_child).unwrap().1,
            "Its children would no longer fit: A plan must sit under a tactic"
        );
    }
}
