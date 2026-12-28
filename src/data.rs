//! The data embedded in the binary: rules, mapping, and which rules the provider covers
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::OnceLock,
};

pub struct Data {
    pub rules_version: String,
    pub rules: Vec<Value>,
    pub libs: Vec<(String, String)>,
    /// Rule -> the CloudFormation types and the property names that it or its helpers look at
    pub reads: BTreeMap<String, BTreeSet<String>>,
    /// CloudFormation type, or AWS::X@aws_y for another resource that makes the same thing
    pub map: BTreeMap<String, Value>,
<<<<<<< HEAD
=======
    /// Another name of a resource type, such as aws_alb, and the usual one
    pub same: BTreeMap<String, String>,
>>>>>>> origin/names
    /// CloudFormation types that stand for several resources of Terraform
    pub groups: BTreeMap<String, Value>,
    pub provider: Value,
    /// Resource type -> attributes whose value the provider or AWS may decide
    pub computed: BTreeMap<String, BTreeSet<String>>,
}
impl Data {
    pub fn usual<'a>(&'a self, ty: &'a str) -> &'a str {
        self.same.get(ty).map_or(ty, String::as_str)
    }
}
/// The CloudFormation type of an entry in the mapping
pub fn cfn(key: &str) -> &str {
    key.split('@').next().unwrap()
}
pub fn data() -> &'static Data {
    static D: OnceLock<Data> = OnceLock::new();
    D.get_or_init(|| {
        let mut v: Value = serde_json::from_reader(std::io::BufReader::new(
            flate2::read::GzDecoder::new(&include_bytes!("../data/data.json.gz")[..]),
        ))
        .expect("embedded data");
        let reads = v["rules"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|r| {
                let l = r["reads"].as_array()?.iter().filter_map(|t| t.as_str());
                Some((r["id"].as_str()?.to_string(), l.map(String::from).collect()))
            })
            .collect();
        let arr = |x: Value| if let Value::Array(a) = x { a } else { vec![] };
        Data {
            rules_version: v["rulesVersion"].as_str().unwrap().into(),
            reads,
            rules: arr(v["rules"].take()),
            libs: arr(v["libs"].take())
                .into_iter()
                .map(|l| (l[0].as_str().unwrap().into(), l[1].as_str().unwrap().into()))
                .collect(),
            map: v["map"]
                .as_object()
                .unwrap()
                .iter()
                .map(|(k, x)| (k.clone(), x.clone()))
                .collect(),
<<<<<<< HEAD
=======
            same: serde_json::from_value(v["same"].take()).expect("embedded data"),
>>>>>>> origin/names
            groups: serde_json::from_value(v["groups"].take()).expect("embedded data"),
            provider: v["provider"].take(),
            computed: serde_json::from_value(v["computed"].take()).expect("embedded data"),
        }
    })
}
