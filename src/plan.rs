//! plan の JSON から、利用者が書いた値だけを取り出す
use crate::{
    convert::{is_fn, unknown},
    data::Data,
    hcl::{self, Index, Tree},
};
use hcl_edit::{expr::Expression, structure::Body};
use regex::Regex;
use serde_json::{Map, Value, json};
use std::{
    cell::RefCell,
    collections::{BTreeSet, HashMap},
    sync::OnceLock,
};

/// provider の既定値が CloudFormation の既定値と違うもの
const KEEP: [&str; 1] = ["return_data"];

pub struct Res<'a> {
    pub rc: &'a Value,
    pub addr: &'a str,
    pub ty: &'a str,
    pub name: &'a str,
    pub module: String,
    pub mkey: String,
    pub cfg: Option<&'a Value>,
    pub vals: Value,
    pub vague: Vec<String>,
    pub region: Option<String>,
    pub kids: Vec<(String, usize)>,
}
fn bare(a: &str) -> String {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"\[[^\]]*\]").unwrap())
        .replace_all(a, "")
        .into_owned()
}

/// 式に直接書かれた値か。変数などを通した値は、呼ぶ側が null にしているかもしれない
fn literal(e: Option<&Value>) -> bool {
    e.is_some_and(|e| e.get("constant_value").is_some())
}

/// 「書かれているかもしれない」値の扱い。両方で出た指摘だけを信じる
#[derive(Clone, Copy, PartialEq)]
pub enum Maybe {
    Written,
    Absent,
}

struct Resolver<'a> {
    maybe: Maybe,
    /// あるかどうかが apply まで決まらない部分
    vague: RefCell<Vec<String>>,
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
            Some(e) => match hcl::reference(e)
                .and_then(|r| self.target(&r, module, me).map(|t| (t, r.attr)))
            {
                Some((t, None)) => json!({"Ref": id(t)}),
                Some((t, Some(a))) if a == "id" => json!({"Ref": id(t)}),
                // ルールは CloudFormation の属性名（Arn）で見る
                Some((t, Some(a))) if a == "arn" => json!({"Fn::GetAtt": [id(t), "Arn"]}),
                Some((t, Some(a))) => json!({"Fn::GetAtt": [id(t), a]}),
                None => unknown(),
            },
            None => unknown(),
        }
    }
    fn build(
        &self,
        after: &Value,
        unk: &Value,
        ex: Option<&Value>,
        body: Option<&Body>,
        at: (&str, &BTreeSet<String>),
        module: &str,
        me: &Option<String>,
    ) -> Value {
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
                // 中身が apply まで決まらない dynamic ブロック
                if a.is_null() && ex.is_none() && !at.0.is_empty() && block {
                    self.vague.borrow_mut().push(path.clone());
                }
                // dynamic ブロックの中は式が残らない。provider が決めない属性なら、書かれている
                if e.is_some() || !block && !at.1.contains(&path) {
                    let v = self.expr(attr, module, me);
                    // 書かなければ AWS が決める属性は、変数が null でも同じ「不明」になる
                    let maybe = v == unknown() && (block || at.1.contains(&path));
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
                    let bs = body.map(|b| hcl::nested(b, k)).unwrap_or_default();
                    let r = l
                        .iter()
                        .enumerate()
                        .map(|(i, x)| {
                            if x.is_object() {
                                let nb = if bs.len() == l.len() {
                                    Some(&bs[i].body)
                                } else {
                                    None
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
                                    module,
                                    me,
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
                    // set は並びが変わるので、式の中の参照を出てきた順に当てる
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
            // 利用者が書いていない値は provider が埋めた既定値なので、書かれていない扱いにする
            let falsy = matches!(a, Value::Bool(false))
                || a.as_f64() == Some(0.0)
                || a.as_str() == Some("");
            // dynamic ブロックの中は式が残らないので、偽や 0 は書かれているかもしれない
            let dynamic = ex.is_none() && !at.0.is_empty() && self.maybe == Maybe::Written;
            if e.is_none() && !KEEP.contains(&k.as_str()) && (ex.is_some() || falsy && !dynamic) {
                continue;
            }
            // null を渡された属性に、provider が偽や 0 を入れたのかもしれない
            if falsy && !literal(e) && e.is_some() && self.maybe == Maybe::Absent {
                continue;
            }
            if !a.is_null() {
                o.insert(k.clone(), a.clone());
            }
        }
        Value::Object(o)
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

/// 親へ寄せる側のリソースの型と、その親の CloudFormation の型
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

pub fn resources<'a>(plan: &'a Value, tree: &Tree, d: &Data, maybe: Maybe) -> Vec<Res<'a>> {
    let mut cfg = HashMap::new();
    configs(&plan["configuration"]["root_module"], "", &mut cfg);
    let default_region = plan["configuration"]["provider_config"]
        .as_object()
        .into_iter()
        .flatten()
        .find(|(_, p)| p["name"] == "aws" && p.get("alias").is_none())
        .and_then(|(_, p)| {
            p["expressions"]["region"]["constant_value"]
                .as_str()
                .map(String::from)
        });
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
            ty: rc["type"].as_str().unwrap(),
            name: rc["name"].as_str().unwrap(),
            cfg: cfg.get(&bare(addr)).copied(),
            module,
            mkey,
            vals: Value::Null,
            vague: vec![],
            region: rc["change"]["after"]["region"]
                .as_str()
                .map(String::from)
                .or(default_region.clone()),
            kids: vec![],
        });
    }
    let ix = |r: &Value| match &r["index"] {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    };
    let mut by: HashMap<String, Vec<(usize, Option<String>)>> = HashMap::new();
    for (i, r) in rs.iter().enumerate() {
        by.entry(format!("{}|{}.{}", r.module, r.ty, r.name))
            .or_default()
            .push((i, ix(r.rc)));
    }
    let none = BTreeSet::new();
    let cx = Resolver {
        maybe,
        vague: RefCell::default(),
        by,
        tree,
    };
    for r in &mut rs {
        let b = cx.tree.resource(&r.mkey, r.ty, r.name).map(|x| &x.1.body);
        r.vals = cx.build(
            &r.rc["change"]["after"],
            &r.rc["change"]["after_unknown"],
            r.cfg.map(|c| &c["expressions"]),
            b,
            ("", d.computed.get(r.ty).unwrap_or(&none)),
            &r.module,
            &ix(r.rc),
        );
        r.vague = cx.vague.take();
    }
    // 分かれているリソース（S3 のライフサイクルなど）を親へ寄せる
    let child = children(d);
    for i in 0..rs.len() {
        for (ct, c) in child.get(rs[i].ty).into_iter().flatten() {
            let (link, ptype) = (
                c["link"].as_str().unwrap(),
                d.map[*ct]["tf"].as_str().unwrap(),
            );
            let e = tree
                .resource(&rs[i].mkey, rs[i].ty, rs[i].name)
                .and_then(|x| x.1.body.get_attribute(link))
                .and_then(|a| hcl::reference(&a.value))
                .filter(|r| r.ty == ptype);
            let Some(p) = e.and_then(|r| cx.target(&r, &rs[i].module, &ix(rs[i].rc))) else {
                continue;
            };
            let (key, v) = (
                format!("+{}", c["as"].as_str().unwrap()),
                rs[i].vals.clone(),
            );
            rs[p]
                .vals
                .as_object_mut()
                .unwrap()
                .entry(key.clone())
                .or_insert_with(|| json!([]))
                .as_array_mut()
                .unwrap()
                .push(v);
            rs[p].kids.push((key, i));
            let vague = rs[i].vague.clone();
            rs[p].vague.extend(vague);
        }
    }
    rs
}
