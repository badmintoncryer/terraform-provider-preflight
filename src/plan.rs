//! Extracts from the plan JSON only the values that the user wrote
use crate::{
    convert::{empty, is_fn, segs, unknown, walk},
    data::Data,
    hcl::{self, Index, Tree},
};
use hcl_edit::{expr::Expression, structure::Body, template::Element};
use regex::Regex;
use serde_json::{Map, Value, json};
use std::{
    cell::RefCell,
    collections::{BTreeSet, HashMap},
    sync::OnceLock,
};

/// Where the provider's default differs from CloudFormation's default, or goes against another argument that is written
const KEEP: [&str; 3] = ["return_data", "atime", "mtime"];

pub struct Res<'a> {
    pub rc: &'a Value,
    pub addr: &'a str,
    /// The type. Another name of the same type is replaced by the usual one
    pub ty: &'a str,
    /// The type as it is written
    pub raw: &'a str,
    pub name: &'a str,
    pub module: String,
    pub mkey: String,
    pub cfg: Option<&'a Value>,
    pub vals: Value,
    pub vague: Vec<String>,
    /// Separate resources that may or may not belong to this one
    pub loose: Vec<String>,
    /// Attributes that nobody wrote. They hold the provider's default
    pub defaults: Vec<String>,
    pub region: Option<String>,
    /// Where it goes: the provider block, when the region is not known
    pub place: String,
    pub kids: Vec<(String, usize)>,
    /// Items of its lists that came from separate resources
    pub grown: Vec<Grown>,
    /// It went into another resource
    pub merged: bool,
    /// The resources that this one refers to or depends on, so that they exist before it
    pub after: BTreeSet<usize>,
    /// Which AWS account it goes to, when the plan tells
    pub account: Option<String>,
}
/// Item at of the attribute list came from the resource kid
pub struct Grown {
    pub list: String,
    pub at: usize,
    pub kid: usize,
    /// Which attribute of the resource it was, for a list of plain values
    pub from: Option<String>,
}
fn bare(a: &str) -> String {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"\[[^\]]*\]").unwrap())
        .replace_all(a, "")
        .into_owned()
}

/// How to take a value that may or may not be written. Only findings that occur both ways are trusted
#[derive(Clone, Copy, PartialEq)]
pub enum Maybe {
    Written,
    Absent,
}

struct Resolver<'a> {
    maybe: Maybe,
    /// Parts that may or may not exist, which is not known until apply
    vague: RefCell<Vec<String>>,
    /// Attributes that hold the provider's default
    defaults: RefCell<Vec<String>>,
    by: HashMap<String, Vec<(usize, Option<String>)>>,
    tree: &'a Tree,
}
impl Resolver<'_> {
    fn target(&self, r: &hcl::Reference, module: &str, me: &Option<String>) -> Option<usize> {
        let l = self.by.get(&format!("{module}|{}.{}", r.ty, r.name))?;
        match &r.index {
            Index::Key(k) => l.iter().find(|x| x.1.as_ref() == Some(k)).map(|x| x.0),
            Index::Same => l.iter().find(|x| x.1 == *me).map(|x| x.0),
            Index::None if l.len() == 1 => Some(l[0].0),
            _ => None,
        }
    }
    fn expr(&self, e: Option<&Expression>, module: &str, me: &Option<String>) -> Value {
        match e {
            Some(Expression::Array(a)) => Value::Array(
                a.iter()
                    .map(|x| {
                        if let Some(s) = x.as_str() {
                            json!(s)
                        } else {
                            self.expr(Some(x), module, me)
                        }
                    })
                    .collect(),
            ),
            Some(Expression::FuncCall(f)) if hcl::json_arg(f).is_some() => {
                // Only a part of the document is not known until apply
                match self.document(hcl::json_arg(f).unwrap(), module, me) {
                    v if v == unknown() => v,
                    v => Value::String(v.to_string()),
                }
            }
            Some(Expression::HeredocTemplate(t)) => {
                self.written(&t.template, module, me).unwrap_or(unknown())
            }
            Some(e) => match hcl::reference(e)
                .and_then(|r| self.target(&r, module, me).map(|t| (t, r.attr)))
            {
                Some((t, None)) => json!({"Ref": id(t)}),
                Some((t, Some(a))) if a == "id" => json!({"Ref": id(t)}),
                // The rules look for the CloudFormation attribute name (Arn)
                Some((t, Some(a))) if a == "arn" => json!({"Fn::GetAtt": [id(t), "Arn"]}),
                Some((t, Some(a))) => json!({"Fn::GetAtt": [id(t), a]}),
                None => unknown(),
            },
            None => unknown(),
        }
    }
    /// JSON written as text, with some of its values filled in. The rest of it is known all the same
    fn written(
        &self,
        t: &hcl_edit::template::Template,
        module: &str,
        me: &Option<String>,
    ) -> Option<Value> {
        static PART: OnceLock<Regex> = OnceLock::new();
        let part = PART.get_or_init(|| {
            Regex::new("(?s)\"(?:[^\"\\\\]|\\\\.)*\"|\u{e000}\\d+\u{e001}").unwrap()
        });
        let mut filled = vec![];
        let mut text = String::new();
        for e in t.iter() {
            match e {
                Element::Literal(s) => text += s.as_str(),
                Element::Interpolation(i) => {
                    text += &format!("\u{e000}{}\u{e001}", filled.len());
                    filled.push(&i.expr);
                }
                Element::Directive(_) => return None,
            }
        }
        let text = part.replace_all(&text, |c: &regex::Captures| match &c[0] {
            s if s.starts_with('"') => s.to_string(),
            s => format!("\"{s}\""),
        });
        let mut v: Value = serde_json::from_str(&text).ok()?;
        self.fill(&mut v, &filled, module, me);
        (v.is_object() || v.is_array()).then(|| Value::String(v.to_string()))
    }
    fn fill(&self, v: &mut Value, filled: &[&Expression], module: &str, me: &Option<String>) {
        match v {
            Value::String(s) if s.contains('\u{e000}') => {
                let one = s
                    .strip_prefix('\u{e000}')
                    .and_then(|s| s.strip_suffix('\u{e001}')?.parse::<usize>().ok());
                let known = |e: &Expression| match e {
                    Expression::FuncCall(f) => {
                        hcl::json_arg(f).map(|a| self.document(a, module, me))
                    }
                    // A reference to another resource
                    e => Some(self.expr(Some(e), module, me)).filter(is_fn),
                };
                *v = one.and_then(|i| known(filled[i])).unwrap_or(unknown());
            }
            Value::Array(a) => a.iter_mut().for_each(|x| self.fill(x, filled, module, me)),
            Value::Object(o) if o.keys().any(|k| k.contains('\u{e000}')) => *v = unknown(),
            Value::Object(o) => o
                .values_mut()
                .for_each(|x| self.fill(x, filled, module, me)),
            _ => {}
        }
    }
    /// The argument of jsonencode. What is not written directly stays unknown
    fn document(&self, e: &Expression, module: &str, me: &Option<String>) -> Value {
        match e {
            Expression::Null(_) => Value::Null,
            Expression::Bool(b) => json!(*b.value()),
            Expression::Number(n) => n
                .value()
                .to_string()
                .parse()
                .map_or(unknown(), Value::Number),
            Expression::String(s) => json!(s.as_str()),
            Expression::Parenthesis(p) => self.document(p.inner(), module, me),
            Expression::Array(a) => a.iter().map(|x| self.document(x, module, me)).collect(),
            Expression::Object(o) => {
                let mut m = Map::new();
                for (k, v) in o.iter() {
                    let k = match (k.as_ident(), k.as_expr()) {
                        (Some(i), _) => i.as_str().to_string(),
                        (_, Some(Expression::String(s))) => s.as_str().to_string(),
                        _ => return unknown(),
                    };
                    m.insert(k, self.document(v.expr(), module, me));
                }
                Value::Object(m)
            }
            _ => self.expr(Some(e), module, me),
        }
    }
    fn build(
        &self,
        after: &Value,
        unk: &Value,
        ex: Option<&Value>,
        body: Option<&Body>,
        at: (&str, &BTreeSet<String>),
        here: (&str, &Option<String>),
    ) -> Value {
        let (module, me) = here;
        let mut o = Map::new();
        let keys: BTreeSet<&String> = after
            .as_object()
            .into_iter()
            .chain(unk.as_object())
            .flat_map(|m| m.keys())
            .collect();
        for k in keys {
            let (u, a) = (&unk[k.as_str()], &after[k.as_str()]);
            let e = ex.and_then(|x| {
                if x.is_array() {
                    x.get(0).and_then(|x| x.get(k))
                } else {
                    x.get(k)
                }
            });
            let attr = body.and_then(|b| b.get_attribute(k)).map(|a| &a.value);
            if u == &json!(true) {
                let path = format!("{}{k}", at.0);
                let block = at.1.contains(&format!("{path}."));
                // A dynamic block whose content is not known until apply
                if a.is_null() && ex.is_none() && !at.0.is_empty() && block {
                    self.vague.borrow_mut().push(path.clone());
                }
                // Expressions inside a dynamic block are not in the plan. An attribute that the provider does not decide was written,
                // and for the others the source says whether they are there. Without the source they may have been written
                let dynamic = ex.is_none()
                    && !at.0.is_empty()
                    && !block
                    && body.is_none_or(|b| b.has_attribute(k));
                if e.is_some() || dynamic || !block && !at.1.contains(&path) {
                    let v = self.expr(attr, module, me);
                    // A null variable gives the same "unknown", when AWS decides what is not written or the null comes at apply
                    let maybe = v == unknown()
                        && (block || at.1.contains(&path) || attr.is_none_or(hcl::nullable));
                    if !maybe || self.maybe == Maybe::Written {
                        o.insert(k.clone(), v);
                    }
                }
                continue;
            }
            if let Some(l) = a.as_array() {
                let ul = u.as_array();
                if l.iter().any(Value::is_object)
                    || ul.is_some_and(|u| u.iter().any(Value::is_object))
                {
                    let mut bs = body.map(|b| hcl::nested(b, k)).unwrap_or_default();
                    // Some blocks are one attribute to the provider, so the plan does not tell what is written in each. As in a
                    // dynamic block, only false, 0 and an empty text may be what was left out
                    let e = e.filter(|e| {
                        e.get("constant_value").is_none() && e.get("references").is_none()
                    });
                    if e.is_none() && bs.len() == l.len() {
                        // They are a set, which is not in the order of the source
                        let mut left = bs.clone();
                        bs.clear();
                        for x in l {
                            let n = left.iter().position(|b| hcl::alike(&b.body, x));
                            bs.push(left.remove(n.unwrap_or(0)));
                        }
                    }
                    let content = body.and_then(|b| hcl::content(b, k));
                    let r = l
                        .iter()
                        .enumerate()
                        .map(|(i, x)| {
                            if x.is_object() {
                                let nb = if bs.len() == l.len() {
                                    Some(&bs[i].body)
                                } else {
                                    content
                                };
                                let ne = e.and_then(|e| {
                                    if let Some(a) = e.as_array() {
                                        a.get(i).or(a.first())
                                    } else {
                                        Some(e)
                                    }
                                });
                                self.build(
                                    x,
                                    ul.and_then(|u| u.get(i)).unwrap_or(&Value::Null),
                                    ne,
                                    nb,
                                    (&format!("{}{k}.", at.0), at.1),
                                    here,
                                )
                            } else {
                                x.clone()
                            }
                        })
                        .collect();
                    o.insert(k.clone(), Value::Array(r));
                    continue;
                }
                if let Some(ul) = ul.filter(|u| u.iter().any(|x| x == &json!(true))) {
                    // A set changes the order, so assign the references in the expression in the order they occur
                    let refs: Vec<Value> = if let Value::Array(v) = self.expr(attr, module, me) {
                        v.into_iter().filter(is_fn).collect()
                    } else {
                        vec![]
                    };
                    let n = ul.iter().filter(|x| *x == &json!(true)).count();
                    let mut it = refs.iter();
                    let same = refs.len() == n;
                    o.insert(
                        k.clone(),
                        Value::Array(
                            l.iter()
                                .enumerate()
                                .map(|(i, x)| {
                                    if ul.get(i) == Some(&json!(true)) {
                                        if same {
                                            it.next().unwrap().clone()
                                        } else {
                                            unknown()
                                        }
                                    } else {
                                        x.clone()
                                    }
                                })
                                .collect(),
                        ),
                    );
                    continue;
                }
            }
            // A value that the user did not write is the provider's default, so take it as not written
            let falsy = matches!(a, Value::Bool(false))
                || a.as_f64() == Some(0.0)
                || a.as_str() == Some("");
            // Expressions inside a dynamic block are not in the plan, so false or 0 may have been written
            let dynamic = ex.is_none() && !at.0.is_empty() && self.maybe == Maybe::Written;
            if e.is_none() && !KEEP.contains(&k.as_str()) && (ex.is_some() || falsy && !dynamic) {
                // The provider sends its default all the same, so a finding also has to hold with it. An empty text or 0 is not sent
                if self.maybe == Maybe::Written && ex.is_some() && (!falsy || a.is_boolean()) {
                    self.defaults.borrow_mut().push(format!("{}{k}", at.0));
                    o.insert(k.clone(), a.clone());
                }
                continue;
            }
            // Most of the provider does not send false, 0 or an empty text, even when it is written. It may also come from null
            if falsy && !KEEP.contains(&k.as_str()) && e.is_some() && self.maybe == Maybe::Absent {
                continue;
            }
            // A data source that is read at apply gives null instead of unknown for what it was not asked for
            let read = e.is_some_and(|e| {
                let mut refs = e["references"].as_array().into_iter().flatten();
                refs.any(|r| r.as_str().is_some_and(|r| r.starts_with("data.")))
            });
            if !a.is_null() {
                o.insert(k.clone(), a.clone());
            } else if read && self.maybe == Maybe::Written {
                o.insert(k.clone(), unknown());
            }
        }
        Value::Object(o)
    }
}
/// Puts what the resource i says into a list of the resource p
fn grow(rs: &mut [Res], p: usize, i: usize, list: &str, take: &Value) {
    let at = |path: &Value| {
        let mut hits = vec![];
        let path = segs(path.as_str().unwrap());
        walk(&rs[i].vals, &path, &mut vec![], false, &mut hits);
        hits.first().map(|(_, v)| (*v).clone())
    };
    let v = match take {
        Value::Object(o) => {
            let l = o.iter().filter_map(|(k, t)| Some((k.clone(), at(t)?)));
            Some(Value::Object(l.collect()))
        }
        t => at(t),
    };
    let to = rs[p].vals.as_object_mut().unwrap();
    let to = to.entry(list).or_insert(Value::Null);
    if to.is_null() {
        *to = json!([])
    }
    let (Some(v), Some(to)) = (v, to.as_array_mut()) else {
        // It is not known what else is in the list
        rs[p].vague.push(list.into());
        return;
    };
    let from = take.as_str().filter(|_| !v.is_object()).map(String::from);
    to.push(v);
    let (list, at) = (list.to_string(), to.len() - 1);
    rs[p].grown.push(Grown {
        list,
        at,
        kid: i,
        from,
    });
}
/// What the provider sends for some values is not what is written
fn sent(ty: &str, vals: &mut Value) {
    match ty {
        // The capacity is left out when it means nothing
        "aws_dynamodb_table" if vals["billing_mode"] == "PAY_PER_REQUEST" => {
            let v = vals.as_object_mut().unwrap();
            let mut l = vec![];
            for (k, x) in v.iter_mut() {
                if k == "global_secondary_index" {
                    l = x.as_array_mut().into_iter().flatten().collect();
                }
            }
            for x in l.into_iter().filter_map(Value::as_object_mut) {
                x.remove("read_capacity");
                x.remove("write_capacity");
            }
            v.remove("read_capacity");
            v.remove("write_capacity");
        }
        "aws_lb_target_group" if !matches!(vals["protocol"].as_str(), Some("TCP" | "TLS")) => {
            vals.as_object_mut().unwrap().remove("target_health_state");
        }
        // -1 stands for no limit, and is not sent
        "aws_lambda_function" if vals["reserved_concurrent_executions"] == -1 => {
            let v = vals.as_object_mut().unwrap();
            v.remove("reserved_concurrent_executions");
        }
        // A rule with a filter always has a priority
        "aws_s3_bucket_replication_configuration" => {
            for r in vals["rule"].as_array_mut().into_iter().flatten() {
                if let Some(r) = r.as_object_mut().filter(|r| r.contains_key("filter")) {
                    r.entry("priority").or_insert(json!(0));
                }
            }
        }
        _ => {}
    }
}
/// A plan does not show what is written to x_wo. It takes the place of x, unless it came from elsewhere and may be null
fn write_only(vals: &mut Value, written: &Value, maybe: Maybe) {
    let Some(vals) = vals.as_object_mut() else {
        return;
    };
    for (k, e) in written.as_object().into_iter().flatten() {
        if let Some(x) = k.strip_suffix("_wo") {
            let v = vals.entry(x).or_insert(Value::Null);
            let there = maybe == Maybe::Written || e.get("constant_value").is_some();
            if empty(v) && there {
                *v = unknown();
            }
        } else if let (Some(l), Some(e)) = (vals.get_mut(k), e.as_array())
            && let Some(l) = l.as_array_mut()
            && l.len() == e.len()
        {
            l.iter_mut()
                .zip(e)
                .for_each(|(v, e)| write_only(v, e, maybe));
        }
    }
}
pub fn id(i: usize) -> String {
    format!("Tf{i}Res")
}
pub fn native(i: usize) -> String {
    format!("Tf{i}Raw")
}

fn configs<'a>(m: &'a Value, pre: &str, out: &mut HashMap<String, &'a Value>) {
    for r in m["resources"].as_array().into_iter().flatten() {
        if let Some(a) = r["address"].as_str() {
            out.insert(format!("{pre}{a}"), r);
        }
    }
    for (n, c) in m["module_calls"].as_object().into_iter().flatten() {
        configs(&c["module"], &format!("{pre}module.{n}."), out)
    }
}

/// The resource types that go into a parent, with the CloudFormation type of that parent
pub fn children(d: &Data) -> HashMap<&str, Vec<(&str, &Value)>> {
    let mut child: HashMap<&str, Vec<(&str, &Value)>> = HashMap::new();
    for (ct, m) in &d.map {
        for c in m["children"].as_array().into_iter().flatten() {
            child
                .entry(c["t"].as_str().unwrap())
                .or_default()
                .push((ct, c))
        }
    }
    child
}

fn provider_key(cfg: Option<&Value>) -> &str {
    cfg.and_then(|c| c["provider_config_key"].as_str())
        .unwrap_or("")
}
/// The account that each provider block works in, as far as the plan tells
fn accounts(plan: &Value, cfg: &HashMap<String, &Value>) -> HashMap<String, String> {
    fn go<'a>(m: &'a Value, out: &mut Vec<&'a Value>) {
        out.extend(m["resources"].as_array().into_iter().flatten());
        for c in m["child_modules"].as_array().into_iter().flatten() {
            go(c, out)
        }
    }
    let of_arn = |v: &Value| v.as_str()?.split(':').nth(4).map(String::from);
    let mut seen: HashMap<String, BTreeSet<String>> = HashMap::new();
    let mut see = |key: &str, id: Option<String>| {
        if let Some(id) = id.filter(|i| i.len() == 12 && i.bytes().all(|b| b.is_ascii_digit())) {
            seen.entry(key.into()).or_default().insert(id);
        }
    };
    for (key, p) in plan["configuration"]["provider_config"]
        .as_object()
        .into_iter()
        .flatten()
    {
        let e = &p["expressions"];
        see(
            key,
            of_arn(&e["assume_role"][0]["role_arn"]["constant_value"]),
        );
        if let [id] = e["allowed_account_ids"]["constant_value"]
            .as_array()
            .map_or(&[][..], |l| l)
        {
            see(key, id.as_str().map(String::from));
        }
    }
    let mut state = vec![];
    go(&plan["prior_state"]["values"]["root_module"], &mut state);
    for r in state {
        let addr = bare(r["address"].as_str().unwrap_or(""));
        let key = provider_key(cfg.get(&addr).copied());
        if key.is_empty() {
            continue;
        }
        if r["type"] == "aws_caller_identity" {
            see(key, r["values"]["account_id"].as_str().map(String::from));
        } else if r["mode"] == "managed" {
            see(key, of_arn(&r["values"]["arn"]));
        }
    }
    // Something shared from another account would give a second one
    seen.retain(|_, ids| ids.len() == 1);
    seen.into_iter()
        .map(|(k, ids)| (k, ids.into_iter().next().unwrap()))
        .collect()
}
/// Everything that a resource names in its arguments and in depends_on
fn mentions<'a>(v: &'a Value, out: &mut BTreeSet<&'a str>) {
    match v {
        Value::Object(o) => {
            for (k, x) in o {
                if k == "references" || k == "depends_on" {
                    out.extend(x.as_array().into_iter().flatten().filter_map(Value::as_str))
                } else {
                    mentions(x, out)
                }
            }
        }
        Value::Array(a) => a.iter().for_each(|x| mentions(x, out)),
        _ => {}
    }
}

pub fn resources<'a>(plan: &'a Value, tree: &Tree, d: &'a Data, maybe: Maybe) -> Vec<Res<'a>> {
    let mut cfg = HashMap::new();
    configs(&plan["configuration"]["root_module"], "", &mut cfg);
    // Before version 6 of the provider, the region is only in the provider block
    let region = |c: Option<&&Value>| {
        let p = &plan["configuration"]["provider_config"][c?["provider_config_key"].as_str()?];
        let r = p["expressions"]["region"]["constant_value"].as_str()?;
        Some(r.to_string())
    };
    let accounts = accounts(plan, &cfg);
    let mut rs: Vec<Res> = vec![];
    for rc in plan["resource_changes"].as_array().into_iter().flatten() {
        if rc["mode"] != "managed"
            || !rc["provider_name"]
                .as_str()
                .unwrap_or("")
                .ends_with("hashicorp/aws")
            || !rc["change"]["after"].is_object()
        {
            continue;
        }
        let addr = rc["address"].as_str().unwrap();
        let module = rc["module_address"].as_str().unwrap_or("").to_string();
        let mkey = bare(&module)
            .replace(".module.", ".")
            .trim_start_matches("module.")
            .to_string();
        rs.push(Res {
            rc,
            addr,
            ty: d.usual(rc["type"].as_str().unwrap()),
            raw: rc["type"].as_str().unwrap(),
            name: rc["name"].as_str().unwrap(),
            cfg: cfg.get(&bare(addr)).copied(),
            module,
            mkey,
            vals: Value::Null,
            vague: vec![],
            loose: vec![],
            defaults: vec![],
            place: cfg
                .get(&bare(addr))
                .and_then(|c| c["provider_config_key"].as_str())
                .unwrap_or("")
                .into(),
            region: rc["change"]["after"]["region"]
                .as_str()
                .map(String::from)
                .or_else(|| region(cfg.get(&bare(addr)))),
            kids: vec![],
            grown: vec![],
            merged: false,
            after: BTreeSet::new(),
            account: accounts
                .get(provider_key(cfg.get(&bare(addr)).copied()))
                .cloned(),
        });
    }
    let ix = |r: &Value| match &r["index"] {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    };
    let mut by: HashMap<String, Vec<(usize, Option<String>)>> = HashMap::new();
    for (i, r) in rs.iter().enumerate() {
        by.entry(format!("{}|{}.{}", r.module, r.raw, r.name))
            .or_default()
            .push((i, ix(r.rc)));
    }
    let none = BTreeSet::new();
    let cx = Resolver {
        maybe,
        vague: RefCell::default(),
        defaults: RefCell::default(),
        by,
        tree,
    };
    for r in &mut rs {
        let b = cx.tree.resource(&r.mkey, r.raw, r.name).map(|x| &x.1.body);
        r.vals = cx.build(
            &r.rc["change"]["after"],
            &r.rc["change"]["after_unknown"],
            r.cfg.map(|c| &c["expressions"]),
            b,
            ("", d.computed.get(r.ty).unwrap_or(&none)),
            (&r.module, &ix(r.rc)),
        );
        sent(r.ty, &mut r.vals);
        if let Some(c) = r.cfg {
            write_only(&mut r.vals, &c["expressions"], maybe);
        }
        r.vague = cx.vague.take();
        r.defaults = cx.defaults.take();
        let mut names = BTreeSet::new();
        if let Some(c) = r.cfg {
            mentions(c, &mut names)
        }
        for n in names {
            let n = bare(n);
            let mut l = n.split('.');
            if let (Some(ty), Some(name)) = (l.next(), l.next())
                && let Some(to) = cx.by.get(&format!("{}|{ty}.{name}", r.module))
            {
                r.after.extend(to.iter().map(|x| x.0))
            }
        }
    }
    // Bring separate resources (such as the S3 lifecycle) into their parent
    let child = children(d);
    for i in 0..rs.len() {
        for (ct, c) in child.get(rs[i].ty).into_iter().flatten() {
            let (link, ptype) = (
                c["link"].as_str().unwrap(),
                d.map[*ct]["tf"].as_str().unwrap(),
            );
            let body = tree
                .resource(&rs[i].mkey, rs[i].raw, rs[i].name)
                .map(|x| &x.1.body);
            // Any of these attributes may name the parent, and one that is a list may name several
            let here = |e: &Expression| {
                let l = match e {
                    Expression::Array(a) => a.iter().collect(),
                    e => vec![e],
                };
                l.into_iter()
                    .filter_map(hcl::reference)
                    .filter(|r| d.usual(&r.ty) == ptype)
                    .collect::<Vec<_>>()
            };
            let e = link.split('|').find_map(|l| {
                let l = here(&body?.get_attribute(l)?.value);
                (!l.is_empty()).then_some(l)
            });
            let me = ix(rs[i].rc);
            let to: Vec<usize> = e
                .into_iter()
                .flatten()
                .filter_map(|r| cx.target(&r, &rs[i].module, &me))
                .collect();
            let name = c["into"]
                .as_str()
                .map_or_else(|| format!("+{}", c["as"].as_str().unwrap()), String::from);
            if to.is_empty() {
                // It may belong to any resource that has no name yet
                if link.split('|').all(|l| rs[i].vals[l] == unknown()) {
                    let module = rs[i].module.clone();
                    let all = rs
                        .iter_mut()
                        .filter(|r| r.ty == ptype && r.module == module);
                    all.for_each(|r| r.loose.push(name.clone()));
                }
                continue;
            }
            rs[i].merged = true;
            let vague = rs[i].vague.clone();
            for p in to {
                if c["into"].is_string() {
                    grow(&mut rs, p, i, &name, &c["take"])
                } else {
                    let v = rs[i].vals.clone();
                    let l = rs[p].vals.as_object_mut().unwrap();
                    let l = l.entry(name.clone()).or_insert_with(|| json!([]));
                    l.as_array_mut().unwrap().push(v);
                    rs[p].kids.push((name.clone(), i));
                }
                rs[p].vague.extend(vague.clone());
            }
        }
    }
    rs
}
