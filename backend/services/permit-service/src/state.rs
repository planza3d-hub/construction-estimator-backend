//! Where the application stands, from what was recorded.

use chrono::NaiveDate;
use serde::Serialize;

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct State {
    /// "draft", "office", "query", "approved", "expired", "rejected" or "done".
    pub now: &'static str,
    /// Permit number, once there is one.
    pub number: String,
    pub since: Option<NaiveDate>,
    pub valid_until: Option<NaiveDate>,
    /// The drawings that were approved.
    pub revision: Option<i32>,
}

pub struct Step<'a> {
    pub kind: &'a str,
    pub on: NaiveDate,
    pub number: &'a str,
    pub valid_until: Option<NaiveDate>,
    pub revision: Option<i32>,
}

/// `steps`: oldest first.
pub fn of(steps: &[Step], today: NaiveDate) -> State {
    let mut s = State { now: "draft", ..Default::default() };
    // an approval stands while a changed plan is with the office
    let mut held: Option<State> = None;
    for e in steps {
        let next = match e.kind {
            "submitted" | "replied" => "office",
            "query" => "query",
            "approved" => "approved",
            "rejected" => "rejected",
            "completed" | "occupancy" if held.is_some() => "done",
            _ => continue,
        };
        s.now = next;
        s.since = Some(e.on);
        if next == "approved" {
            s.number = e.number.into();
            s.valid_until = e.valid_until;
            s.revision = e.revision;
            held = Some(s.clone());
        }
    }
    if s.now == "approved" && s.valid_until.is_some_and(|d| d < today) {
        s.now = "expired";
    }
    s
}

/// Building may go on: there is an approval that has not run out.
pub fn may_build(s: &State, today: NaiveDate) -> bool {
    s.revision.is_some() && (s.now == "done" || s.valid_until.is_none_or(|d| d >= today))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }
    fn step(kind: &str, on: &str, until: Option<&str>) -> Step<'static> {
        let kind = ["submitted", "query", "replied", "approved", "rejected", "plinth", "completed"].into_iter().find(|k| *k == kind).unwrap();
        Step { kind, on: d(on), number: if kind == "approved" { "BP/12" } else { "" }, valid_until: until.map(d), revision: Some(1) }
    }

    #[test]
    fn follows_the_application() {
        let today = d("2026-12-31");
        assert_eq!(of(&[], today).now, "draft");
        let mut v = vec![step("submitted", "2026-01-05", None), step("query", "2026-01-20", None)];
        assert_eq!(of(&v, today).now, "query");
        assert!(!may_build(&of(&v, today), today));
        v.push(step("replied", "2026-01-25", None));
        assert_eq!(of(&v, today).now, "office");
        v.push(step("approved", "2026-02-10", Some("2028-02-09")));
        let s = of(&v, today);
        assert_eq!((s.now, s.number.as_str(), s.revision), ("approved", "BP/12", Some(1)));
        assert!(may_build(&s, today) && !may_build(&s, d("2028-02-10")));
        assert_eq!(of(&v, d("2028-02-10")).now, "expired");
        v.push(step("plinth", "2026-04-01", None));
        assert_eq!(of(&v, today).now, "approved");
        // a changed plan goes in: the first approval still stands
        v.push(step("submitted", "2026-06-01", None));
        let s = of(&v, today);
        assert!(s.now == "office" && may_build(&s, today));
        v.push(step("completed", "2027-01-01", None));
        assert_eq!(of(&v, today).now, "done");
    }

    #[test]
    fn a_completion_without_approval_changes_nothing() {
        assert_eq!(of(&[step("completed", "2026-01-01", None)], d("2026-02-01")).now, "draft");
    }
}
