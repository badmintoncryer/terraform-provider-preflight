//! Turns Terraform values into the shape of CloudFormation, following the mapping
use crate::shapes;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq)]
pub enum K {
    One,
    List,
    First,
    /// A fixed place in a list, other than the first
    At(usize),
}
#[derive(Clone, Debug)]
pub struct Seg {
    pub n: String,
    pub k: K,
}
pub fn segs(p: &str) -> Vec<Seg> {
    p.split('.')
        .map(|s| {
            let (n, k) = match s.strip_suffix(']').and_then(|s| s.rsplit_once('[')) {
                Some((n, "")) => (n, K::List),
                Some((n, i)) => match i.parse() {
                    Ok(0) => (n, K::First),
                    Ok(i) => (n, K::At(i)),
                    Err(_) => (s, K::One),
                },
                None => (s, K::One),
            };
            Seg { n: n.into(), k }
        })
        .collect()
}
pub fn is_fn(v: &Value) -> bool {
    v.as_object()
        .is_some_and(|o| o.len() == 1 && o.keys().all(|k| k == "Ref" || k.starts_with("Fn::")))
}
pub fn empty(v: &Value) -> bool {
    match v {
        Value::Null => true,
        Value::String(s) => s.is_empty(),
        Value::Array(a) => a.is_empty(),
        Value::Object(o) => o.is_empty(),
        _ => false,
    }
}
pub const UNKNOWN: &str = "TfUnknown";
pub fn unknown() -> Value {
    json!({"Ref": UNKNOWN})
}

pub fn walk<'a>(
    v: &'a Value,
    ss: &[Seg],
    idx: &mut Vec<usize>,
    keep: bool,
    out: &mut Vec<(Vec<usize>, &'a Value)>,
) {
    let Some((s, rest)) = ss.split_first() else {
        if keep || !empty(v) {
            out.push((idx.clone(), v))
        }
        return;
    };
    if !v.is_object() || is_fn(v) {
        return;
    }
    let Some(x) = v.get(&s.n).filter(|x| !x.is_null()) else {
        return;
    };
    match s.k {
        K::List => {
            if let Some(a) = x.as_array() {
                for (i, y) in a.iter().enumerate() {
                    idx.push(i);
                    walk(y, rest, idx, keep, out);
                    idx.pop();
                }
            }
        }
        K::First | K::At(_) => {
            let y = if let Some(a) = x.as_array() {
                a.get(if let K::At(i) = s.k { i } else { 0 })
            } else {
                Some(x)
            };
            if let Some(y) = y.filter(|y| !y.is_null()) {
                walk(y, rest, idx, keep, out)
            }
        }
        K::One => walk(x, rest, idx, keep, out),
    }
}
fn slot(c: &mut Value) -> &mut Map<String, Value> {
    if !c.is_object() {
        *c = json!({})
    }
    c.as_object_mut().unwrap()
}
pub fn set(root: &mut Value, ss: &[Seg], idx: &[usize], val: Value) {
    let (mut c, mut k) = (root, 0);
    for (i, s) in ss.iter().enumerate() {
        if i == ss.len() - 1 && s.k == K::One {
            slot(c).insert(s.n.clone(), val);
            return;
        }
        if s.k == K::One {
            c = slot(c).entry(s.n.clone()).or_insert_with(|| json!({}))
        } else {
            let j = match s.k {
                K::First => 0,
                K::At(i) => i,
                _ => {
                    k += 1;
                    idx.get(k - 1).copied().unwrap_or(0)
                }
            };
            let a = slot(c).entry(s.n.clone()).or_insert_with(|| json!([]));
            if !a.is_array() {
                *a = json!([])
            }
            let a = a.as_array_mut().unwrap();
            while a.len() <= j {
                a.push(Value::Null)
            }
            c = &mut a[j];
        }
    }
    *c = val;
}
fn recase(v: Value, t: Option<&Value>) -> Value {
    let Some(t) = t.filter(|t| !t.is_null()) else {
        return v;
    };
    if is_fn(&v) {
        return v;
    }
    match v {
        Value::Array(a) if t.get("l").is_some() => {
            Value::Array(a.into_iter().map(|x| recase(x, t.get("l"))).collect())
        }
        Value::Object(o) if t.get("o").is_some() => {
            let props = t["o"].as_object().unwrap();
            let by: BTreeMap<String, &String> =
                props.keys().map(|k| (k.to_lowercase(), k)).collect();
            Value::Object(
                o.into_iter()
                    .map(|(k, x)| match by.get(&k.to_lowercase()) {
                        Some(c) => ((*c).clone(), recase(x, props.get(*c))),
                        None => {
                            let mut s = k.clone();
                            if let Some(f) = s.get(..1) {
                                s = f.to_uppercase() + &k[1..]
                            }
                            (s, x)
                        }
                    })
                    .collect(),
            )
        }
        v => v,
    }
}
fn clean(v: Value) -> Value {
    match v {
        Value::Array(a) => {
            Value::Array(a.into_iter().filter(|x| !x.is_null()).map(clean).collect())
        }
        Value::Object(o) => Value::Object(o.into_iter().map(|(k, x)| (k, clean(x))).collect()),
        v => v,
    }
}
fn st(v: &Value) -> Value {
    if is_fn(v) {
        v.clone()
    } else if let Some(s) = v.as_str() {
        json!(s)
    } else {
        json!(v.to_string())
    }
}

pub struct Out {
    pub props: Value,
    pub src: BTreeMap<String, String>,
    pub unk: Vec<String>,
    /// The keys inside documents whose value is not known until apply
    pub blank: BTreeSet<String>,
}
/// The keys whose value is unknown, in a document that may be text
fn blanks(v: &Value, key: &str, out: &mut BTreeSet<String>) {
    match v {
        _ if *v == unknown() => {
            out.insert(key.into());
        }
        Value::String(s) if s.contains(UNKNOWN) => {
            if let Ok(x) = serde_json::from_str(s) {
                blanks(&x, key, out)
            }
        }
        Value::Array(a) => a.iter().for_each(|x| blanks(x, key, out)),
        Value::Object(o) => o.iter().for_each(|(k, x)| blanks(x, k, out)),
        _ => {}
    }
}

/// The provider keeps some flags and numbers as strings
fn typed(ck: &str, s: &str) -> Option<Value> {
    match ck {
        "boolean" => s.parse::<bool>().ok().map(Value::from),
        "integer" | "number" => s.parse::<i64>().ok().map(Value::from),
        _ => None,
    }
}

/// The path with the place in each list
fn indexed(ss: &[Seg], at: &[usize]) -> String {
    let mut at = at.iter();
    let l: Vec<String> = ss
        .iter()
        .map(|s| match s.k {
            K::One => s.n.clone(),
            K::List => format!("{}[{}]", s.n, at.next().unwrap_or(&0)),
            K::First => format!("{}[0]", s.n),
            K::At(i) => format!("{}[{i}]", s.n),
        })
        .collect();
    l.join(".")
}
/// Calls f on every object at a path
fn each(v: &mut Value, ss: &[Seg], at: &mut Vec<usize>, f: &mut impl FnMut(&[usize], &mut Value)) {
    let Some((s, rest)) = ss.split_first() else {
        if v.is_object() {
            f(at, v)
        }
        return;
    };
    let Some(x) = v.get_mut(&s.n) else { return };
    match s.k {
        K::List => {
            for (i, y) in x.as_array_mut().into_iter().flatten().enumerate() {
                at.push(i);
                each(y, rest, at, f);
                at.pop();
            }
        }
        K::One => each(x, rest, at, f),
        K::First | K::At(_) => {
            if let Some(y) = x.get_mut(if let K::At(i) = s.k { i } else { 0 }) {
                each(y, rest, at, f)
            }
        }
    }
}
fn name(cs: &[Seg]) -> String {
    let l: Vec<&str> = cs.iter().map(|s| s.n.as_str()).collect();
    l.join(".")
}
/// id is what other resources call this one
pub fn to_cfn(m: &Value, vals: &Value, id: &str) -> Out {
    let (mut props, mut src, mut unk) = (json!({}), BTreeMap::new(), vec![]);
    for (c, v) in m["when"].as_object().into_iter().flatten() {
        set(&mut props, &segs(c), &[], v.clone());
    }
    if let Some(c) = m["self"].as_str() {
        set(&mut props, &segs(c), &[], json!({"Ref": id}));
    }
    let mut blank = BTreeSet::new();
    let pairs: Vec<(Vec<Seg>, Vec<Seg>, &Value)> = m["pairs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| {
            (
                segs(p["c"].as_str().unwrap()),
                segs(p["t"].as_str().unwrap()),
                p,
            )
        })
        .collect();
    let (consts, pairs): (Vec<_>, Vec<_>) = pairs
        .into_iter()
        .partition(|(_, _, p)| p.get("value").is_some());
    let mut places = vec![];
    for (cs, ts, p) in &pairs {
        let (ck, tk) = (
            p["ck"].as_str().unwrap_or(""),
            p["tk"].as_str().unwrap_or(""),
        );
        let t = p["t"].as_str().unwrap();
        let mut hits = vec![];
        walk(vals, ts, &mut vec![], false, &mut hits);
        for (idx, v) in hits {
            let mut v = v.clone();
            // Only what is inside a document. The rules know an unknown value elsewhere
            let plain = !v.as_str().is_some_and(|s| s.contains(UNKNOWN));
            let whole = ck.starts_with("whole:");
            if ck == "tags" && v.is_object() && !is_fn(&v) {
                let n = |i: usize, or: &str| p["names"][i].as_str().unwrap_or(or).to_string();
                let (a, b) = (n(0, "Key"), n(1, "Value"));
                let l = v.as_object().unwrap().iter();
                v = l.map(|(k, x)| json!({&a: k, &b: x})).collect();
            } else if ck == "count" {
                let Some(a) = v.as_array() else { continue };
                v = json!(a.len());
            } else if (whole || ck == "json") && tk == "string" && is_fn(&v)
                || v == unknown() && (ck == "json" || ck == "map" || p.get("doc").is_some())
            {
                unk.push(t.to_string());
                src.insert(name(cs), t.to_string());
                continue;
            } else if whole && v.is_string() {
                match serde_json::from_str::<Value>(v.as_str().unwrap()) {
                    Ok(x) => v = x,
                    Err(_) => {
                        if ck != "whole:json" {
                            continue;
                        }
                    }
                }
                if ck != "whole:json" {
                    v = recase(v, p.get("ty"))
                }
            } else if ck == "slist" && tk == "string" && !is_fn(&v) {
                v = json!([v])
            } else if tk == "string"
                && let Some(x) = v.as_str().and_then(|s| typed(ck, s))
            {
                v = x
            } else if let Some(mp) = p.get("map").and_then(Value::as_object) {
                let k = v
                    .as_str()
                    .map(String::from)
                    .unwrap_or_else(|| v.to_string());
                if let Some(x) = mp.get(&k) {
                    v = x.clone()
                }
            }
            if p.get("neg").is_some()
                && let Some(b) = v.as_bool()
            {
                v = json!(!b)
            }
            if !plain {
                blanks(&v, &cs[cs.len() - 1].n, &mut blank);
            }
            set(&mut props, cs, &idx, v);
            if cs.iter().any(|s| matches!(s.k, K::At(_))) {
                places.push((cs, t));
            } else {
                src.insert(name(cs), t.to_string());
            }
        }
    }
    // What is a block of its own in Terraform says something by being there, even when it is empty
    for (cs, ts, p) in &consts {
        let mut hits = vec![];
        walk(vals, ts, &mut vec![], true, &mut hits);
        for (idx, _) in hits {
            let mut there = vec![];
            walk(&props, cs, &mut vec![], true, &mut there);
            if !there.iter().any(|(i, _)| *i == idx) {
                set(&mut props, cs, &idx, p["value"].clone());
                let t = p["t"].as_str().unwrap();
                if cs.iter().any(|s| matches!(s.k, K::At(_))) {
                    places.push((cs, t));
                } else {
                    src.entry(name(cs)).or_insert_with(|| t.to_string());
                }
            }
        }
    }
    // The places before one that is not there do not count
    for (cs, t) in places {
        let (mut key, mut at) = (vec![], Some(&props));
        for s in cs {
            key.push(s.n.clone());
            at = at.and_then(|v| v.get(&s.n));
            let n = match s.k {
                K::At(n) => n,
                K::First => 0,
                _ => continue,
            };
            let l = at
                .and_then(Value::as_array)
                .map_or(&[][..], |l| &l[..n.min(l.len())]);
            key.push(l.iter().filter(|x| !x.is_null()).count().to_string());
            at = at.and_then(|v| v.get(n));
        }
        src.insert(key.join("."), t.to_string());
    }
    // An empty block still counts as written
    for (cs, ts, p) in &pairs {
        if cs.len() < 2
            || ts.len() < 2
            || p["t"].as_str().unwrap().starts_with('+')
            || ts[ts.len() - 2].k != K::First
            || cs[cs.len() - 2].k == K::List
        {
            continue;
        }
        let mut hits = vec![];
        walk(vals, &ts[..ts.len() - 1], &mut vec![], true, &mut hits);
        let q = &cs[..cs.len() - 1];
        'h: for (idx, _) in hits {
            let (mut c, mut k) = (&mut props, 0);
            for (i, s) in q.iter().enumerate() {
                if s.k == K::List {
                    k += 1;
                    match c
                        .get_mut(&s.n)
                        .and_then(|x| x.get_mut(idx.get(k - 1).copied().unwrap_or(0)))
                    {
                        Some(x) => c = x,
                        None => continue 'h,
                    }
                } else if i == q.len() - 1 {
                    if let Some(o) = c.as_object_mut() {
                        o.entry(s.n.clone()).or_insert_with(|| json!({}));
                    }
                    continue 'h;
                } else {
                    match c.get_mut(&s.n) {
                        Some(x) if x.is_object() => c = x,
                        _ => continue 'h,
                    }
                }
            }
        }
    }
    for kv in m["kv"].as_array().into_iter().flatten() {
        let list = kv["list"].as_str().unwrap();
        let mut a = vec![];
        for (k, t) in kv["keys"].as_object().unwrap() {
            let mut hits = vec![];
            let ts = segs(t.as_str().unwrap());
            walk(vals, &ts, &mut vec![], false, &mut hits);
            for (_, v) in hits {
                src.insert(format!("{list}.{}", a.len()), t.as_str().unwrap().into());
                a.push(json!({"Key": k, "Value": st(v)}))
            }
        }
        if !a.is_empty() {
            props[list] = Value::Array(a)
        }
    }
    if let Some(f) = m["fn"].as_str() {
        shapes::special(f, vals, &mut props, &mut src)
    }
    for k in m["keyed"].as_array().into_iter().flatten() {
        let mut ss = segs(k["c"].as_str().unwrap());
        let last = ss.pop().unwrap().n;
        let list = k["c"]
            .as_str()
            .unwrap()
            .replace("[]", "")
            .replace("[0]", "");
        let mut names = vec![];
        let t = segs(k["t"].as_str().unwrap());
        walk(vals, &t, &mut vec![], false, &mut names);
        each(&mut props, &ss, &mut vec![], &mut |at, o| {
            let Some(l) = o.get_mut(&last).filter(|l| l.is_array()) else {
                return;
            };
            let by = l.as_array_mut().unwrap().drain(..).enumerate();
            *l = by
                .filter(|(_, x)| !x.is_null())
                .filter_map(|(i, x)| {
                    let at: Vec<usize> = at.iter().copied().chain([i]).collect();
                    let key = names.iter().find(|(idx, _)| *idx == at)?.1.as_str()?;
                    src.insert(format!("{list}.{key}"), indexed(&t[..t.len() - 1], &at));
                    Some((key.to_string(), x))
                })
                .collect::<Map<_, _>>()
                .into();
        });
    }
    Out {
        props: clean(props),
        src,
        unk,
        blank,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// On the examples from scripts/parity.js, the result is the same as that of the JavaScript conversion
    #[test]
    #[ignore = "needs .cache/parity.json from scripts/parity.js"]
    fn parity() {
        let text = std::fs::read_to_string(".cache/parity.json").unwrap();
        let cases: Vec<Value> = serde_json::from_str(&text).unwrap();
        let mut bad = std::collections::BTreeMap::new();
        for c in &cases {
            let ty = c["type"].as_str().unwrap();
            let got = to_cfn(&crate::data::data().map[ty], &c["values"], "Self").props;
            if got != c["props"] {
                bad.entry(ty)
                    .or_insert_with(|| (0, format!("{}\n rs {got}\n js {}", c["rule"], c["props"])))
                    .0 += 1;
            }
        }
        for (ty, (n, first)) in &bad {
            println!("{ty} x{n}: {first}");
        }
        assert!(bad.is_empty(), "{} types differ", bad.len());
    }
}
