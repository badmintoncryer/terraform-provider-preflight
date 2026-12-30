//! The limits of the AWS API: length, range, pattern and the known values of single attributes.
//! They catch what nobody has written a rule for
use crate::{
    convert::{UNKNOWN, is_fn},
    data::{Limit, data},
};
use regex::Regex;
use serde_json::Value;
use std::{
    collections::HashMap,
    sync::{Mutex, OnceLock},
};

/// AWS turns the value down
pub const LIMIT: &str = "tf-api-limit";
/// The value is not in the list that the API has. AWS may have added it since, so this only warns
pub const VALUE: &str = "tf-api-value";
pub const RULES: [&str; 2] = [LIMIT, VALUE];

pub struct Hit {
    /// Where it is: each block or attribute, and which one of a list
    pub at: Vec<(String, Option<usize>)>,
    pub rule: &'static str,
    pub sure: bool,
    /// What is wrong, without the name of the attribute
    pub what: String,
    /// A name inside the text of the attribute, to find the line
    pub leaf: Option<String>,
}

/// Compiles a pattern once, however many resources it is for
fn matches(id: usize, pattern: &str, v: &str) -> bool {
    static ALL: OnceLock<Mutex<HashMap<usize, Regex>>> = OnceLock::new();
    let mut all = ALL.get_or_init(Default::default).lock().unwrap();
    let re = all.entry(id).or_insert_with(|| compile(pattern).unwrap());
    // For AWS, $ may also stand before a newline at the end
    re.is_match(v) || v.strip_suffix('\n').is_some_and(|v| re.is_match(v))
}
pub fn compile(pattern: &str) -> Result<Regex, regex::Error> {
    regex::RegexBuilder::new(pattern)
        .dot_matches_new_line(true)
        .build()
}

/// "1 to 64", "at least 1" or "at most 64"
fn span(l: &Value) -> String {
    match (l["min"].as_f64(), l["max"].as_f64()) {
        (Some(a), Some(b)) if a == b => format!("exactly {a}"),
        (Some(a), Some(b)) => format!("{a} to {b}"),
        (Some(a), None) => format!("at least {a}"),
        (_, b) => format!("at most {}", b.unwrap_or_default()),
    }
}
fn outside(l: &Value, n: f64) -> bool {
    l["min"].as_f64().is_some_and(|m| n < m) || l["max"].as_f64().is_some_and(|m| n > m)
}

/// What is wrong with one value. A secret one is not repeated
fn wrong(l: &Limit, v: &Value, secret: bool) -> Option<(&'static str, String)> {
    let of = &*l.of;
    if of["items"] == true {
        let n = v
            .as_array()
            .map(Vec::len)
            .or(v.as_object().map(|o| o.len()))?;
        return (n > 0 && outside(of, n as f64)).then(|| {
            (
                LIMIT,
                format!("has {n} items, but the AWS API takes {}", span(of)),
            )
        });
    }
    let is = |s: &str| {
        if secret {
            return "has a value that".to_string();
        }
        let cut: String = s.chars().take(60).collect();
        let dots = if cut.len() < s.len() { "..." } else { "" };
        format!("is {:?}, which", format!("{cut}{dots}"))
    };
    match v {
        // Nothing written, or something that is only known at apply
        Value::String(s) if s.is_empty() || s.contains(UNKNOWN) => None,
        Value::String(s) => {
            if let Some(known) = of["values"].as_array() {
                if known.iter().any(|k| k == v) {
                    return None;
                }
                let known = known.iter().filter_map(Value::as_str);
                let same = known.clone().find(|k| !secret && k.eq_ignore_ascii_case(s));
                let some: Vec<_> = known.take(8).collect();
                return Some((
                    VALUE,
                    match same {
                        Some(k) => format!("{} the AWS API writes {k:?}", is(s)),
                        None => format!(
                            "{} is not among the values of the AWS API ({}{})",
                            is(s),
                            some.join(", "),
                            if some.len() == 8 { ", ..." } else { "" }
                        ),
                    },
                ));
            }
            let n = s.chars().count();
            if outside(of, n as f64) {
                return Some((
                    LIMIT,
                    format!("has {n} characters, but the AWS API takes {}", span(of)),
                ));
            }
            let p = of["pattern"].as_str()?;
            if matches(l.id, p, s) {
                return None;
            }
            // Often it is one character that has no place there
            let one = s.chars().find(|c| {
                let rest = s.replace(*c, "");
                !rest.is_empty() && matches(l.id, p, &rest)
            });
            let why = match one {
                Some(c) if !secret => format!(", because of {c:?}"),
                _ => String::new(),
            };
            let shown = of["as"].as_str().unwrap_or(p);
            Some((LIMIT, format!("{} does not match {shown}{why}", is(s))))
        }
        // The provider leaves out 0 and -1 when they stand for "not set"
        Value::Number(n) if of["pattern"].is_null() && of["values"].is_null() => {
            let n = n.as_f64()?;
            (outside(of, n) && n != 0.0 && n != -1.0)
                .then(|| (LIMIT, format!("is {n}, but the AWS API takes {}", span(of))))
        }
        _ => None,
    }
}

/// Checks the attributes of one resource
pub fn check(ty: &str, vals: &Value, secrets: &Value, defaults: &[String]) -> Vec<Hit> {
    let mut hits = vec![];
    for l in data().limits.get(ty).into_iter().flatten() {
        if defaults.contains(&l.at.join(".")) {
            continue;
        }
        let secret = !matches!(&secrets[&l.at[0]], Value::Null | Value::Bool(false))
            && secrets[&l.at[0]].to_string().contains("true");
        walk(l, vals, secret, &mut vec![], &mut hits);
    }
    hits
}
fn walk(
    l: &Limit,
    v: &Value,
    secret: bool,
    at: &mut Vec<(String, Option<usize>)>,
    hits: &mut Vec<Hit>,
) {
    if is_fn(v) {
        return;
    }
    let depth = at.len();
    if depth == l.at.len() && l.of["items"] == true || !v.is_array() && depth == l.at.len() {
        // A map has a value for each key
        let all: Vec<_> = match v {
            Value::Object(o) if l.of["items"] != true => o.values().collect(),
            _ => vec![v],
        };
        if let Some((rule, what)) = all.iter().find_map(|v| wrong(l, v, secret)) {
            let sure = l.sure && rule == LIMIT;
            hits.push(Hit {
                at: at.clone(),
                rule,
                sure,
                what,
                leaf: None,
            });
        }
        return;
    }
    if let Value::Array(a) = v {
        for (n, x) in a.iter().enumerate() {
            if let Some(last) = at.last_mut() {
                last.1 = Some(n);
            }
            walk(l, x, secret, at, hits);
        }
        if let Some(last) = at.last_mut() {
            last.1 = None;
        }
        return;
    }
    let Some(x) = l.at.get(depth).and_then(|k| v.get(k)) else {
        return;
    };
    at.push((l.at[depth].clone(), None));
    walk(l, x, secret, at, hits);
    at.pop();
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn limit(of: Value) -> Limit {
        Limit {
            at: vec!["a".into()],
            sure: true,
            id: usize::MAX,
            of: std::sync::Arc::new(of),
        }
    }
    fn says(of: Value, v: Value) -> Option<String> {
        wrong(&limit(of), &v, false).map(|w| w.1)
    }

    #[test]
    fn every_pattern_compiles() {
        for l in data().limits.values().flatten() {
            if let Some(p) = l.of["pattern"].as_str() {
                compile(p).unwrap();
            }
        }
    }
    #[test]
    fn both_sides_of_a_limit() {
        let text = json!({"min": 2, "max": 3});
        assert_eq!(says(text.clone(), json!("ab")), None);
        assert_eq!(says(text.clone(), json!("あいう")), None);
        assert!(
            says(text.clone(), json!("abcd"))
                .unwrap()
                .contains("has 4 characters, but the AWS API takes 2 to 3")
        );
        assert!(says(text.clone(), json!("a")).is_some());
        assert_eq!(says(text, json!("")), None);
        let number = json!({"min": 60, "max": 90});
        assert_eq!(says(number.clone(), json!(60)), None);
        assert_eq!(says(number.clone(), json!(0)), None);
        assert_eq!(
            says(number, json!(59)).unwrap(),
            "is 59, but the AWS API takes 60 to 90"
        );
        let items = json!({"items": true, "max": 1});
        assert_eq!(says(items.clone(), json!(["a"])), None);
        assert_eq!(
            says(items, json!(["a", "b"])).unwrap(),
            "has 2 items, but the AWS API takes at most 1"
        );
    }
    #[test]
    fn names_the_character_that_does_not_fit() {
        let of = json!({"pattern": "^[a-z ]*$", "as": "[a-z ]*"});
        assert_eq!(
            says(of.clone(), json!("a — b")).unwrap(),
            "is \"a — b\", which does not match [a-z ]*, because of '—'"
        );
        assert!(
            says(of.clone(), json!("A — b"))
                .unwrap()
                .ends_with("[a-z ]*")
        );
        // A heredoc ends with a newline, and AWS takes it
        assert_eq!(says(of, json!("a b\n")), None);
    }
    #[test]
    fn known_values_only_warn_and_secrets_stay_out() {
        let l = limit(json!({"values": ["String", "SecureString"]}));
        let (rule, what) = wrong(&l, &json!("string"), false).unwrap();
        assert_eq!(
            (rule, what.as_str()),
            (VALUE, "is \"string\", which the AWS API writes \"String\"")
        );
        for v in ["hunter2", "string"] {
            let what = wrong(&l, &json!(v), true).unwrap().1;
            assert!(!what.contains(v), "{what}");
        }
    }
}
