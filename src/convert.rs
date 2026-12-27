//! Turns Terraform values into the shape of CloudFormation, following the mapping
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq)]
pub enum K {
    One,
    List,
    First,
}
#[derive(Clone, Debug)]
pub struct Seg {
    pub n: String,
    pub k: K,
}
pub fn segs(p: &str) -> Vec<Seg> {
    p.split('.')
        .map(|s| {
            if let Some(n) = s.strip_suffix("[]") {
                Seg {
                    n: n.into(),
                    k: K::List,
                }
            } else if let Some(n) = s.strip_suffix("[0]") {
                Seg {
                    n: n.into(),
                    k: K::First,
                }
            } else {
                Seg {
                    n: s.into(),
                    k: K::One,
                }
            }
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
        K::First => {
            let y = if let Some(a) = x.as_array() {
                a.first()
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
            let j = if s.k == K::First {
                0
            } else {
                k += 1;
                idx.get(k - 1).copied().unwrap_or(0)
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
fn has(v: &Value, k: &str) -> bool {
    v.get(k).is_some_and(|x| !empty(x))
}

/// Shapes that cannot be written one to one
fn special(name: &str, v: &Value, p: &mut Value) {
    let ks = |h: Option<&Value>, r: Option<&Value>| -> Value {
        Value::Array(
            [(h, "HASH"), (r, "RANGE")]
                .into_iter()
                .filter_map(|(x, t)| {
                    x.filter(|x| !empty(x))
                        .map(|x| json!({"AttributeName": x, "KeyType": t}))
                })
                .collect(),
        )
    };
    match name {
        "ddb" => {
            if has(v, "hash_key") {
                p["KeySchema"] = ks(v.get("hash_key"), v.get("range_key"))
            }
            for (a, b, local) in [
                ("global_secondary_index", "GlobalSecondaryIndexes", false),
                ("local_secondary_index", "LocalSecondaryIndexes", true),
            ] {
                let Some(l) = v.get(a).and_then(Value::as_array).filter(|l| !l.is_empty()) else {
                    continue;
                };
                let r = l.iter().enumerate().map(|(i, g)| {
                    let mut o = p.get(b).and_then(|x| x.get(i)).filter(|x| x.is_object()).cloned().unwrap_or(json!({}));
                    if let Some(n) = g.get("name") { o["IndexName"] = n.clone() }
                    o["KeySchema"] = match g.get("key_schema").and_then(Value::as_array).filter(|x| !x.is_empty()) {
                        Some(k) => Value::Array(k.iter().map(|k| json!({"AttributeName": k["attribute_name"], "KeyType": k["key_type"]})).collect()),
                        None => ks(if local { v.get("hash_key") } else { g.get("hash_key") }, g.get("range_key")),
                    };
                    let mut pr = json!({});
                    if has(g, "projection_type") { pr["ProjectionType"] = g["projection_type"].clone() }
                    if has(g, "non_key_attributes") { pr["NonKeyAttributes"] = g["non_key_attributes"].clone() }
                    o["Projection"] = pr;
                    let mut t = json!({});
                    if has(g, "read_capacity") { t["ReadCapacityUnits"] = g["read_capacity"].clone() }
                    if has(g, "write_capacity") { t["WriteCapacityUnits"] = g["write_capacity"].clone() }
                    if !empty(&t) { o["ProvisionedThroughput"] = t }
                    o
                }).collect();
                p[b] = Value::Array(r);
            }
        }
        "firehose" => {
            if p.get("DeliveryStreamType").is_none() {
                p["DeliveryStreamType"] =
                    json!(if p.get("KinesisStreamSourceConfiguration").is_some() {
                        "KinesisStreamAsSource"
                    } else if p.get("MSKSourceConfiguration").is_some() {
                        "MSKAsSource"
                    } else {
                        "DirectPut"
                    })
            }
        }
        "lbcond" => {
            if let Some(l) = v
                .get("condition")
                .and_then(Value::as_array)
                .filter(|l| !l.is_empty())
            {
                const D: [(&str, &str, &str); 6] = [
                    ("host_header", "host-header", "HostHeaderConfig"),
                    ("path_pattern", "path-pattern", "PathPatternConfig"),
                    (
                        "http_request_method",
                        "http-request-method",
                        "HttpRequestMethodConfig",
                    ),
                    ("source_ip", "source-ip", "SourceIpConfig"),
                    ("http_header", "http-header", "HttpHeaderConfig"),
                    ("query_string", "query-string", "QueryStringConfig"),
                ];
                p["Conditions"] = Value::Array(
                    l.iter()
                        .map(|c| {
                            for (t, f, cfg) in D {
                                let Some(x) =
                                    c.get(t).and_then(Value::as_array).filter(|x| !x.is_empty())
                                else {
                                    continue;
                                };
                                let mut o = json!({});
                                if t == "query_string" {
                                    o["Values"] = Value::Array(
                                        x.iter()
                                            .map(|q| {
                                                let mut r = json!({"Value": q.get("value")});
                                                if has(q, "key") {
                                                    r["Key"] = q["key"].clone()
                                                }
                                                r
                                            })
                                            .collect(),
                                    );
                                } else {
                                    for (a, b) in [
                                        ("values", "Values"),
                                        ("regex_values", "RegexValues"),
                                        ("http_header_name", "HttpHeaderName"),
                                    ] {
                                        if has(&x[0], a) {
                                            o[b] = x[0][a].clone()
                                        }
                                    }
                                }
                                let mut r = json!({"Field": f});
                                r[cfg] = o;
                                return r;
                            }
                            json!({})
                        })
                        .collect(),
                );
            }
        }
        _ => {}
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

fn name(cs: &[Seg]) -> String {
    let l: Vec<&str> = cs.iter().map(|s| s.n.as_str()).collect();
    l.join(".")
}
pub fn to_cfn(m: &Value, vals: &Value) -> Out {
    let (mut props, mut src, mut unk) = (json!({}), BTreeMap::new(), vec![]);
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
                v = Value::Array(
                    v.as_object()
                        .unwrap()
                        .iter()
                        .map(|(k, x)| json!({"Key": k, "Value": x}))
                        .collect(),
                );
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
            if !plain {
                blanks(&v, &cs[cs.len() - 1].n, &mut blank);
            }
            set(&mut props, cs, &idx, v);
            src.insert(name(cs), t.to_string());
        }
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
        special(f, vals, &mut props)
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
            let got = to_cfn(&crate::data::data().map[ty], &c["values"]).props;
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
