//! The AWS calls inside a state machine of Step Functions and a schedule of EventBridge.
//!
//! Terraform sees one text there. Each call in it is compared with the limits of the AWS API. Both services use the AWS SDK for Java,
//! which writes some names another way, and check part of a call when they are created (model/README.md of the shared rules):
//! a missing argument, a wrong type and a wrong name stop the apply, and the rest makes the call fail when it runs.
//! The same as src/private/integrations.ts of cdk-preflight.
use crate::{
    convert::{UNKNOWN, is_fn},
    limits::{Hit, compile},
};
use regex::Regex;
use serde::Deserialize;
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    io::Read,
    sync::{Arc, LazyLock, Mutex},
};

/// AWS turns the call down
pub const INVALID: &str = "pf-api-call-invalid";
/// A name or a value that the API does not have. AWS may have added it since, so this only warns
pub const SUSPECT: &str = "pf-api-call-suspect";
pub const RULES: [&str; 2] = [INVALID, SUSPECT];

const STATES: &str = "Step Functions";
const SCHEDULER: &str = "EventBridge Scheduler";

#[derive(Deserialize, Default, Clone)]
#[serde(default)]
struct Shape {
    s: Option<BTreeMap<String, usize>>,
    r: Vec<String>,
    l: Option<usize>,
    m: Option<(usize, usize)>,
    t: String,
    min: Option<f64>,
    max: Option<f64>,
    pattern: Option<String>,
    r#as: Option<String>,
    r#enum: Vec<String>,
}
#[derive(Deserialize)]
struct Service {
    operations: BTreeMap<String, i64>,
    shapes: Vec<Shape>,
}
/// model/integrations.json of the shared rules
#[derive(Deserialize)]
struct Integrations {
    services: BTreeMap<String, String>,
    names: BTreeMap<String, BTreeMap<String, String>>,
    types: BTreeMap<String, Vec<String>>,
    unsupported: BTreeMap<String, Vec<String>>,
    required: BTreeMap<String, BTreeMap<String, Vec<String>>>,
    optimized: BTreeMap<String, Optimized>,
    #[serde(rename = "readOnly")]
    read_only: Vec<String>,
}
#[derive(Deserialize)]
struct Optimized {
    api: String,
    operations: BTreeMap<String, Own>,
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct Own {
    without: Vec<String>,
    required: Vec<String>,
}

/// Where each part starts and ends
type Places = BTreeMap<String, (usize, usize)>;
/// data/api.bin: a line with the places, and the parts
static PARTS: LazyLock<(Places, &[u8])> = LazyLock::new(|| {
    let all: &[u8] = include_bytes!("../data/api.bin");
    let end = all.iter().position(|b| *b == b'\n').expect("embedded data");
    let index = serde_json::from_slice(&all[..end]).expect("embedded data");
    (index, &all[end + 1..])
});
fn part<T: serde::de::DeserializeOwned>(name: &str) -> Option<T> {
    let (from, to) = *PARTS.0.get(name)?;
    let mut text = String::new();
    flate2::read::GzDecoder::new(&PARTS.1[from..to])
        .read_to_string(&mut text)
        .expect("embedded data");
    Some(serde_json::from_str(&text).expect("embedded data"))
}
static DATA: LazyLock<Integrations> = LazyLock::new(|| part("").expect("embedded data"));
fn service(name: &str) -> Option<Arc<Service>> {
    static ALL: LazyLock<Mutex<HashMap<String, Arc<Service>>>> = LazyLock::new(Default::default);
    if name.is_empty() {
        return None;
    }
    let mut all = ALL.lock().unwrap();
    if !all.contains_key(name) {
        all.insert(name.into(), Arc::new(part(name)?));
    }
    all.get(name).cloned()
}
fn matches(pattern: &str, v: &str) -> bool {
    static ALL: LazyLock<Mutex<HashMap<String, Option<Regex>>>> = LazyLock::new(Default::default);
    let mut all = ALL.lock().unwrap();
    let re = all
        .entry(pattern.into())
        .or_insert_with(|| compile(pattern).ok());
    // For AWS, $ may also stand before a newline at the end
    re.as_ref()
        .is_none_or(|re| re.is_match(v) || v.strip_suffix('\n').is_some_and(|v| re.is_match(v)))
}

fn camel(s: &str) -> String {
    s[..1].to_lowercase() + &s[1..]
}
fn pascal(s: &str) -> String {
    s[..1].to_uppercase() + &s[1..]
}
/// The name in the AWS SDK for Java. The capitals at the start become small, up to the one that starts the next word:
/// DBClusterIdentifier is DbClusterIdentifier, and SourceARN stays
fn java(name: &str) -> String {
    /// Words that Java or its SDK has taken. An argument with this name gets Value at the end
    const TAKEN: [&str; 14] = [
        "boolean",
        "default",
        "double",
        "enum",
        "equals",
        "float",
        "int",
        "interface",
        "long",
        "overrideconfiguration",
        "package",
        "public",
        "static",
        "wait",
    ];
    let b = name.as_bytes();
    let mut i = 1;
    while i < b.len()
        && b[i].is_ascii_uppercase()
        && !b.get(i + 1).is_some_and(u8::is_ascii_lowercase)
    {
        i += 1;
    }
    let value = if TAKEN.contains(&name.to_lowercase().as_str()) {
        "Value"
    } else {
        ""
    };
    format!(
        "{}{}{}{value}",
        name[..1].to_uppercase(),
        name[1..i].to_lowercase(),
        &name[i..]
    )
}

#[derive(Debug, PartialEq)]
enum Known {
    Yes,
    /// Not until apply
    Apply,
    /// Not until the call runs
    Run,
}
/// Who makes the call, and what it does differently from the API
struct Caller<'a> {
    name: &'static str,
    member: Box<dyn Fn(&str) -> String + 'a>,
    /// Arguments that it does not take
    without: &'a [String],
    /// Arguments that take another type than the API says
    other_types: &'a [String],
    /// Whether it writes an object as JSON where the API takes text
    json: Box<dyn Fn(&str) -> bool>,
    /// DynamoDB takes "a" for {"S": "a"} in the integration of its own
    short: bool,
    /// Whether text stands for something that is only known when the call runs
    runs: Box<dyn Fn(&str) -> bool>,
}
impl Caller<'_> {
    fn known(&self, v: &Value) -> Known {
        match v {
            Value::String(s) if (self.runs)(s) => Known::Run,
            // What is left of ${...} in a file is for something else to fill in
            Value::String(s) if s.contains(UNKNOWN) || s.contains("${") => Known::Apply,
            v if is_fn(v) => Known::Apply,
            _ => Known::Yes,
        }
    }
}

struct Found {
    rule: &'static str,
    what: String,
    /// The state machine or the schedule is created, and the call fails when it runs
    late: bool,
}
fn show(v: &Value) -> String {
    let s = v.to_string();
    if s.chars().count() > 60 {
        s.chars().take(57).collect::<String>() + "..."
    } else {
        s
    }
}
/// "Name.$" is a Name whose value is not known until the call runs
fn field(k: &str) -> (&str, bool) {
    k.strip_suffix(".$").map_or((k, false), |k| (k, true))
}

struct Check<'a> {
    api: &'a Service,
    by: &'a Caller<'a>,
    out: Vec<Found>,
}
impl Check<'_> {
    fn add(&mut self, rule: &'static str, at: &str, what: String, late: bool) {
        let space = if at.is_empty() { "" } else { " " };
        let what = format!("{at}{space}{what}");
        self.out.push(Found { rule, what, late });
    }
    fn value(&mut self, i: usize, v: &Value, at: &str) {
        let s = &self.api.shapes[i];
        if v.is_null() || s.t == "any" || self.by.known(v) != Known::Yes {
            return;
        }
        let outside = |n: f64| s.min.is_some_and(|m| n < m) || s.max.is_some_and(|m| n > m);
        let range = || match (s.min, s.max) {
            (Some(a), None) => format!("at least {a}"),
            (a, b) => format!("{} to {}", a.unwrap_or(0.0), b.unwrap_or_default()),
        };
        let bad = |this: &mut Self, kind: &str| {
            this.add(INVALID, at, format!("takes {kind}, not {}", show(v)), false)
        };
        if s.s.is_some() {
            match v.as_object() {
                Some(o) => self.members(s, o, at),
                None if self.by.short && v.is_string() => {}
                None => bad(self, "an object"),
            }
        } else if let Some(item) = s.l {
            let Some(l) = v.as_array() else {
                return bad(self, "a list");
            };
            if outside(l.len() as f64) {
                let what = format!("has {} items, and the API takes {}", l.len(), range());
                self.add(INVALID, at, what, true);
            }
            for (n, x) in l.iter().enumerate() {
                self.value(item, x, &format!("{at}[{n}]"));
            }
        } else if let Some((key, value)) = s.m {
            let Some(o) = v.as_object() else {
                return bad(self, "a map");
            };
            for (k, x) in o {
                let (k, runs) = field(k);
                let at = format!("{at}.{k}");
                self.value(key, &Value::String(k.into()), &at);
                if !runs {
                    self.value(value, x, &at);
                }
            }
        } else if s.t == "string" {
            let Some(text) = v.as_str() else {
                let written = (v.is_object() || v.is_array()) && (self.by.json)(at);
                return if written {
                } else {
                    bad(self, "a string")
                };
            };
            if !s.r#enum.is_empty() {
                if s.r#enum.iter().any(|k| k == text) {
                    return;
                }
                let same = s.r#enum.iter().find(|k| k.eq_ignore_ascii_case(text));
                let what = match same {
                    Some(k) => format!("it is written {k}"),
                    None => {
                        let some = s
                            .r#enum
                            .iter()
                            .take(8)
                            .cloned()
                            .collect::<Vec<_>>()
                            .join(", ");
                        let more = if s.r#enum.len() > 8 { ", ..." } else { "" };
                        format!("the API knows {some}{more}")
                    }
                };
                return self.add(SUSPECT, at, format!("is {}; {what}", show(v)), true);
            }
            let n = text.chars().count();
            if outside(n as f64) {
                let what = format!("has {n} characters, and the API takes {}", range());
                self.add(INVALID, at, what, true);
            } else if let Some(p) = &s.pattern
                && !matches(p, text)
            {
                let shown = s.r#as.as_ref().unwrap_or(p);
                self.add(
                    INVALID,
                    at,
                    format!("is {}, which does not match {shown}", show(v)),
                    true,
                );
            }
        } else if s.t == "number" {
            let Some(n) = v.as_f64() else {
                return bad(self, "a number");
            };
            if outside(n) {
                self.add(
                    INVALID,
                    at,
                    format!("is {v}, and the API takes {}", range()),
                    true,
                );
            }
        } else if !(v.is_boolean() || v.is_number())
            && !v
                .as_str()
                .is_some_and(|s| ["true", "false", ""].contains(&s))
        {
            bad(self, "true or false");
        }
    }
    fn members(&mut self, s: &Shape, o: &serde_json::Map<String, Value>, at: &str) {
        let by = self.by;
        let all = s.s.as_ref().unwrap();
        let mut written = BTreeSet::new();
        for (key, v) in o {
            let (k, path) = field(key);
            if k.contains(UNKNOWN) || k.contains("${") {
                continue;
            }
            let runs = path || by.known(v) == Known::Run;
            let deeper = if at.is_empty() {
                k.to_string()
            } else {
                format!("{at}.{k}")
            };
            if let Some((name, i)) = all.iter().find(|(m, _)| (by.member)(m) == k) {
                written.insert(name);
                if by.other_types.contains(name) {
                } else if by.without.contains(name) {
                    let what = format!("has a parameter {k}, which {} does not take here", by.name);
                    self.add(SUSPECT, at, what, false);
                } else if !path {
                    self.value(*i, v, &deeper);
                }
                continue;
            }
            let same = all
                .keys()
                .find(|m| m.eq_ignore_ascii_case(k) || (by.member)(m).eq_ignore_ascii_case(k));
            // While the value is not known, AWS does not look at the name either
            match same {
                Some(m) => {
                    written.insert(m);
                    let what = format!(
                        "has no parameter {k}; {} writes it {}",
                        by.name,
                        (by.member)(m)
                    );
                    self.add(INVALID, at, what, runs);
                }
                None => {
                    let what = format!(
                        "has no parameter {k}, and {} turns down what it does not know",
                        by.name
                    );
                    self.add(SUSPECT, at, what, runs);
                }
            }
        }
        for r in s.r.iter().filter(|r| !written.contains(r)) {
            self.add(
                INVALID,
                at,
                format!("needs {}", (by.member)(r)),
                !at.is_empty(),
            );
        }
    }
}

fn input(
    call: (&str, &str),
    api: &Service,
    operation: &str,
    more: &[String],
    given: Option<&Value>,
    by: &Caller,
) -> Vec<Found> {
    let mut c = Check {
        api,
        by,
        out: vec![],
    };
    let i = api.operations[operation];
    if let (Some(v), Ok(i)) = (given.filter(|v| !v.is_null()), usize::try_from(i))
        && by.known(v) == Known::Yes
    {
        let mut top = api.shapes[i].clone();
        for m in more {
            if !top.r.contains(m) {
                top.r.push(m.clone());
            }
        }
        match v.as_object() {
            Some(o) => c.members(&top, o, ""),
            None => c.value(i, v, ""),
        }
    }
    for f in &mut c.out {
        f.what = format!("{} {}: {}", call.0, call.1, f.what);
    }
    c.out
}

/// aws-sdk:<service>:<api>
fn sdk(
    name: &str,
    api: &str,
    given: Option<&Value>,
    who: &'static str,
    json: bool,
    runs: fn(&str) -> bool,
) -> Vec<Found> {
    static READS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new("^(poll|receive|search|scan|query|select|read|lookup|discover|validate|batch(Get|Describe|Read)|transactGet|admin(Get|List)|testMigration|retrieve|testConnection|translateDocument|isAuthorized|invokeModel)").unwrap()
    });
    let d = &*DATA;
    let one = |rule, what| {
        vec![Found {
            rule,
            what,
            late: false,
        }]
    };
    let written = |file: &str| {
        let own = d
            .services
            .iter()
            .find(|(_, f)| *f == file)
            .map(|(n, _)| n.clone());
        own.unwrap_or_else(|| file.replace('-', ""))
    };
    let Some(file) = PARTS.0.keys().find(|f| !f.is_empty() && written(f) == name) else {
        let flat = name.to_lowercase().replace('-', "");
        let meant = PARTS
            .0
            .keys()
            .find(|f| !f.is_empty() && (written(f) == flat || f.replace('-', "") == flat));
        return match meant {
            Some(f) => one(
                INVALID,
                format!("{who} has no service {name}; it is written {}", written(f)),
            ),
            None => one(SUSPECT, format!("{who} may have no service {name}")),
        };
    };
    let model = service(file).expect("embedded data");
    let Some(operation) = model.operations.keys().find(|o| camel(o) == api) else {
        let same = model
            .operations
            .keys()
            .find(|o| o.eq_ignore_ascii_case(api));
        return match same {
            Some(o) => one(
                INVALID,
                format!("{name} has no API {api}; it is written {}", camel(o)),
            ),
            None => one(SUSPECT, format!("{name} has no API {api}")),
        };
    };
    if d.unsupported
        .get(file)
        .is_some_and(|l| l.contains(operation))
    {
        return one(INVALID, format!("{who} cannot call {name} {api}"));
    }
    if who == SCHEDULER && (READS.is_match(api) || d.read_only.contains(operation)) {
        return one(
            INVALID,
            format!("{name} {api} only reads, and a schedule cannot call it"),
        );
    }
    let names = d.names.get(file);
    let by = Caller {
        name: who,
        member: Box::new(move |m| {
            names
                .and_then(|n| n.get(m))
                .cloned()
                .unwrap_or_else(|| java(m))
        }),
        without: &[],
        other_types: d.types.get(file).map_or(&[], Vec::as_slice),
        json: Box::new(move |_| json),
        short: false,
        runs: Box::new(runs),
    };
    let more = d.required.get(file).and_then(|o| o.get(operation));
    input(
        (name, api),
        &model,
        operation,
        more.map_or(&[], Vec::as_slice),
        given,
        &by,
    )
}

/// arn:aws:states:::ecs:runTask and the like, which take the names of the API with a capital
fn optimized(name: &str, api: &str, given: Option<&Value>, runs: fn(&str) -> bool) -> Vec<Found> {
    /// A rule looks at what these need (pf-sfn-asl-integration-parameters)
    static COVERED: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new("^(lambda:invoke|sqs:sendMessage|sns:publish|dynamodb:(put|get)Item|states:startExecution|events:putEvents|ecs:runTask|glue:startJobRun)$").unwrap()
    });
    static JSON: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(Message|MessageBody|Input|Entries\[\d+\]\.Detail|MessageAttributes\..*\.StringValue)$").unwrap()
    });
    let Some(o) = DATA.optimized.get(name) else {
        return vec![];
    };
    let Some((operation, own)) = o.operations.iter().find(|(k, _)| camel(k) == api) else {
        return vec![];
    };
    let model = service(&o.api).expect("embedded data");
    let by = Caller {
        name: STATES,
        member: Box::new(pascal),
        without: &own.without,
        other_types: DATA.types.get(&o.api).map_or(&[], Vec::as_slice),
        json: Box::new(|at| JSON.is_match(at)),
        short: name == "dynamodb",
        runs: Box::new(runs),
    };
    let mut out = input((name, api), &model, operation, &own.required, given, &by);
    if COVERED.is_match(&format!("{name}:{api}")) {
        let needs = format!("{name} {api}: needs ");
        out.retain(|f| !f.what.starts_with(&needs));
    }
    out
}

/// The Task states, also those in a Map or Parallel state, and whether they are written in JSONata
fn tasks<'a>(machine: &'a Value, jsonata: bool, out: &mut Vec<(&'a str, &'a Value, bool)>) {
    let language = |v: &Value, before| {
        v["QueryLanguage"]
            .as_str()
            .map_or(before, |l| l == "JSONata")
    };
    let jsonata = language(machine, jsonata);
    for (name, s) in machine["States"].as_object().into_iter().flatten() {
        let own = language(s, jsonata);
        if s["Type"] == "Task" {
            out.push((name, s, own));
        }
        let branches = s["Branches"].as_array().into_iter().flatten();
        for inner in [&s["ItemProcessor"], &s["Iterator"]]
            .into_iter()
            .chain(branches)
        {
            tasks(inner, own, out);
        }
    }
}
fn in_braces(s: &str) -> bool {
    let s = s.trim();
    s.starts_with("{%") && s.ends_with("%}")
}
fn machine(definition: &Value) -> Vec<(Option<String>, Found)> {
    static ARN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^arn:[^:]*:states:[^:]*:[^:]*:(aws-sdk:)?([\w-]+):(\w+)(?:\.\w+(?::2)?)?$")
            .unwrap()
    });
    let mut all = vec![];
    tasks(definition, false, &mut all);
    let mut out = vec![];
    for (name, s, jsonata) in all {
        let Some(c) = s["Resource"].as_str().and_then(|r| ARN.captures(r)) else {
            continue;
        };
        let given = s.get(if jsonata { "Arguments" } else { "Parameters" });
        let runs: fn(&str) -> bool = if jsonata { in_braces } else { |_| false };
        let found = if c.get(1).is_some() {
            sdk(&c[2], &c[3], given, STATES, true, runs)
        } else {
            optimized(&c[2], &c[3], given, runs)
        };
        out.extend(found.into_iter().map(|mut f| {
            f.what = format!("State {name:?}: {}", f.what);
            (Some(name.to_string()), f)
        }));
    }
    out
}

/// Checks the calls in one resource
pub fn check(ty: &str, vals: &Value) -> Vec<Hit> {
    static ARN: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^arn:[^:]*:scheduler:::aws-sdk:([\w-]+):(\w+)$").unwrap());
    let read = |v: &Value| serde_json::from_str::<Value>(v.as_str()?).ok();
    let (at, made, found) = match ty {
        "aws_sfn_state_machine" => {
            let Some(d) = read(&vals["definition"]) else {
                return vec![];
            };
            (
                vec![("definition".to_string(), None)],
                "state machine",
                machine(&d),
            )
        }
        "aws_scheduler_schedule" => {
            let t = &vals["target"][0];
            let (Some(c), Some(given)) = (
                t["arn"].as_str().and_then(|a| ARN.captures(a)),
                read(&t["input"]).filter(Value::is_object),
            ) else {
                return vec![];
            };
            // <aws.scheduler.scheduled-time> and the like are filled in when it runs
            let runs = |s: &str| s.contains("<aws.scheduler.");
            let found = sdk(&c[1], &c[2], Some(&given), SCHEDULER, false, runs);
            let at = vec![("target".to_string(), Some(0)), ("input".to_string(), None)];
            (
                at,
                "schedule",
                found.into_iter().map(|f| (None, f)).collect(),
            )
        }
        _ => return vec![],
    };
    found
        .into_iter()
        .map(|(leaf, f)| {
            let then = match (f.rule, f.late) {
                (_, true) => format!("The {made} is created, and the call fails when it runs."),
                (INVALID, _) => format!("AWS turns the {made} down when it is created."),
                _ => "AWS may have added it since.".into(),
            };
            Hit {
                at: at.clone(),
                rule: f.rule,
                sure: f.rule == INVALID && !f.late,
                what: format!("{}. {then}", f.what),
                leaf,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const SSM: &str = "arn:aws:states:::aws-sdk:ssm:putParameter";
    fn says(resource: &str, given: Value) -> Vec<(bool, String)> {
        let d =
            json!({"States": {"A": {"Type": "Task", "Resource": resource, "Parameters": given}}});
        check(
            "aws_sfn_state_machine",
            &json!({"definition": d.to_string()}),
        )
        .into_iter()
        .map(|h| (h.sure, h.what))
        .collect()
    }
    #[track_caller]
    fn one(resource: &str, given: Value, sure: bool, what: &str) {
        let found = says(resource, given);
        assert!(
            found.len() == 1 && found[0].0 == sure && found[0].1.contains(what),
            "{found:?}"
        );
    }

    #[test]
    fn every_service_unpacks() {
        for name in PARTS.0.keys().filter(|n| !n.is_empty()) {
            let s = service(name).unwrap();
            assert!(s.operations.values().all(|i| *i < s.shapes.len() as i64));
            for p in s.shapes.iter().filter_map(|s| s.pattern.as_deref()) {
                compile(p).unwrap();
            }
        }
    }
    #[test]
    fn names_of_the_java_sdk() {
        for (name, want) in [
            ("kmsKeyId", "KmsKeyId"),
            ("DBClusterIdentifier", "DbClusterIdentifier"),
            ("ResourceARN", "ResourceARN"),
            ("BOOL", "Bool"),
            ("package", "PackageValue"),
        ] {
            assert_eq!(java(name), want);
        }
    }
    /// AWS took all of these (2026-12-30)
    #[test]
    fn good_calls_pass() {
        for (resource, given) in [
            (
                SSM,
                json!({"Name": "/a", "Value": {"a": 1}, "Overwrite": "true"}),
            ),
            (
                SSM,
                json!({"Name.$": "$.a", "Value": {"Ref": UNKNOWN}, "KeyId": "${Key}"}),
            ),
            (
                "arn:aws:states:::aws-sdk:config:deleteConfigRule",
                json!({"ConfigRuleName": "a"}),
            ),
            (
                "arn:aws:states:::dynamodb:updateItem",
                json!({"TableName": "abc", "Key": {"a": {"S": "a"}}, "ExpressionAttributeValues": {":a": {"L": ["x"]}}}),
            ),
            (
                "arn:aws:states:::ecs:runTask.sync",
                json!({"TaskDefinition": "a", "Cluster": "b"}),
            ),
            ("arn:aws:states:::eks:call", json!({"Anything": 1})),
        ] {
            assert_eq!(says(resource, given), [], "{resource}");
        }
    }
    /// AWS turned the state machine down (2026-12-30)
    #[test]
    fn what_stops_the_apply() {
        one(
            SSM,
            json!({"Name": "/a"}),
            true,
            "ssm putParameter: needs Value",
        );
        one(
            SSM,
            json!({"Name": "/a", "Value": 1}),
            true,
            "Value takes a string, not 1",
        );
        one(
            SSM,
            json!({"Name": "/a", "value": "v", "Value": "v"}),
            true,
            "writes it Value",
        );
        one(
            "arn:aws:states:::aws-sdk:ssm:PutParameter",
            json!({}),
            true,
            "it is written putParameter",
        );
        one(
            "arn:aws:states:::aws-sdk:DynamoDB:putItem",
            json!({}),
            true,
            "it is written dynamodb",
        );
        one(
            "arn:aws:states:::aws-sdk:sts:assumeRole",
            json!({}),
            true,
            "cannot call sts assumeRole",
        );
        one(
            "arn:aws:states:::aws-sdk:efs:createFileSystem",
            json!({"Encrypted": true}),
            true,
            "needs CreationToken",
        );
    }
    /// AWS took the state machine, and the call failed (2026-12-30)
    #[test]
    fn what_fails_later_only_warns() {
        let with = |k: &str, v: Value| {
            let mut p = json!({"Name": "/a", "Value": "v"});
            p[k] = v;
            p
        };
        one(
            SSM,
            with("Description", json!("a".repeat(1025))),
            false,
            "the call fails when it runs",
        );
        one(
            SSM,
            with("Type", json!("string")),
            false,
            "it is written String",
        );
        one(
            SSM,
            with("Tags", json!([{"Key": "a"}])),
            false,
            "Tags[0] needs Value",
        );
        one(
            SSM,
            with("description.$", json!("$.x")),
            false,
            "writes it Description",
        );
        one(
            SSM,
            with("Foo", json!(1)),
            false,
            "AWS may have added it since",
        );
    }
}
