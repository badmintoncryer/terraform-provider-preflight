//! .tf を読み、リソースの位置と、書かれた式を引く
use hcl_edit::{
    Span,
    expr::{Expression, TraversalOperator},
    structure::{Block, Body},
};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

pub struct File {
    pub path: PathBuf,
    pub text: String,
    pub body: Body,
}
#[derive(Default)]
pub struct Tree {
    mods: HashMap<String, Vec<File>>,
}

/// `aws_x.name[...].attr` の形の参照
#[derive(Debug, Clone)]
pub struct Reference {
    pub ty: String,
    pub name: String,
    pub index: Index,
    pub attr: Option<String>,
}
#[derive(Debug, Clone, PartialEq)]
pub enum Index {
    None,
    Key(String),
    Same,
    Other,
}

pub fn reference(e: &Expression) -> Option<Reference> {
    let Expression::Traversal(t) = e else {
        return None;
    };
    let Expression::Variable(v) = &t.expr else {
        return None;
    };
    if !v.as_str().starts_with("aws_") {
        return None;
    }
    let mut ops = t.operators.iter();
    let TraversalOperator::GetAttr(name) = ops.next()?.value() else {
        return None;
    };
    let mut r = Reference {
        ty: v.as_str().into(),
        name: name.as_str().into(),
        index: Index::None,
        attr: None,
    };
    for (i, o) in ops.enumerate() {
        match o.value() {
            TraversalOperator::GetAttr(a) if r.attr.is_none() => r.attr = Some(a.as_str().into()),
            TraversalOperator::Index(x) if i == 0 => {
                r.index = match x {
                    Expression::String(s) => Index::Key(s.as_str().into()),
                    Expression::Number(n) => Index::Key(n.value().to_string()),
                    Expression::Traversal(t) if matches!(&t.expr, Expression::Variable(v) if matches!(v.as_str(), "each" | "count")) => {
                        Index::Same
                    }
                    _ => Index::Other,
                }
            }
            _ => return None,
        }
    }
    Some(r)
}

impl Tree {
    pub fn load(root: &Path) -> Tree {
        let mut dirs = vec![(String::new(), root.to_path_buf())];
        if let Ok(s) = std::fs::read(root.join(".terraform/modules/modules.json")) {
            let v: serde_json::Value = serde_json::from_slice(&s).unwrap_or_default();
            for m in v["Modules"].as_array().into_iter().flatten() {
                if let (Some(k), Some(d)) = (m["Key"].as_str(), m["Dir"].as_str())
                    && !k.is_empty()
                {
                    dirs.push((k.into(), root.join(d)))
                }
            }
        }
        let mut t = Tree::default();
        for (k, d) in dirs {
            let mut fs = vec![];
            for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
                let p = e.path();
                if p.extension().is_none_or(|x| x != "tf") {
                    continue;
                }
                let Ok(text) = std::fs::read_to_string(&p) else {
                    continue;
                };
                if let Ok(body) = text.parse::<Body>() {
                    fs.push(File {
                        path: p.strip_prefix(root).unwrap_or(&p).to_path_buf(),
                        text,
                        body,
                    })
                }
            }
            fs.sort_by(|a, b| a.path.cmp(&b.path));
            t.mods.insert(k, fs);
        }
        t
    }
    pub fn resource(&self, module: &str, ty: &str, name: &str) -> Option<(&File, &Block)> {
        self.mods.get(module)?.iter().find_map(|f| {
            f.body
                .get_blocks("resource")
                .find(|b| {
                    b.labels.len() == 2
                        && b.labels[0].as_str() == ty
                        && b.labels[1].as_str() == name
                })
                .map(|b| (f, b))
        })
    }
}
pub fn nested<'a>(b: &'a Body, name: &'a str) -> Vec<&'a Block> {
    b.get_blocks(name).collect()
}
fn dynamic<'a>(b: &'a Body, name: &str) -> Option<&'a Block> {
    b.get_blocks("dynamic")
        .find(|d| d.labels.first().is_some_and(|l| l.as_str() == name))
}

/// 属性の行。無ければ一番近い親の行
pub fn line(f: &File, b: &Block, path: &[(String, Option<usize>)], leaf: Option<&str>) -> usize {
    let ln = |o: usize| f.text[..o].matches('\n').count() + 1;
    let start = |b: &Block| b.ident.span().map(|s| ln(s.start)).unwrap_or(1);
    let (mut body, mut at) = (&b.body, start(b));
    for (p, i) in path {
        if let Some(a) = body.get_attribute(p) {
            if let Some(s) = a.key.span() {
                at = ln(s.start)
            }
            // JSON や list の中は、同じ名前が1つだけのときに限って行を絞る
            if let (Some(l), Some(s)) = (leaf, a.value.span()) {
                let re = regex::Regex::new(&format!(
                    r#"(?i)(^|[\s{{,"])({})"?\s*[=:]"#,
                    regex::escape(l)
                ))
                .unwrap();
                let m: Vec<_> = re.captures_iter(&f.text[s.clone()]).collect();
                if m.len() == 1 {
                    at = ln(s.start + m[0].get(2).unwrap().start())
                }
            }
            return at;
        }
        let bs = nested(body, p);
        if let Some(n) = bs.get(i.unwrap_or(0)).or(bs.first()) {
            at = start(n);
            body = &n.body
        } else if let Some(d) = dynamic(body, p) {
            at = start(d);
            match d.body.get_blocks("content").next() {
                Some(c) => body = &c.body,
                None => return at,
            }
        } else {
            return at;
        }
    }
    at
}
