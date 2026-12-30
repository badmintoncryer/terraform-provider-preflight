//! Runs the rules, and turns the findings back into Terraform names and file lines
use crate::{
    calls,
    convert::{self, UNKNOWN},
    data::{cfn, data},
    hcl::{self, Tree},
    limits,
    plan::{self, Maybe, id, native},
    report::{Finding, Report},
    shapes,
};
use anyhow::Result;
use cloudformation_validate::{
    EngineConfig, ExternalRuleSource, RegoEngine, SchemaValidator, Severity, ValidateConfig,
    validate_bytes_with_path,
};
use regex::{Captures, Regex};
use serde_json::{Map, Value, json};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::Path,
    sync::OnceLock,
};

/// Attributes that the user wrote but the mapping does not have
fn missing(m: &Value, vals: &Value, cfg: Option<&Value>) -> Vec<String> {
    missing_in(m, vals, cfg, "")
}
fn missing_in(m: &Value, vals: &Value, cfg: Option<&Value>, at: &str) -> Vec<String> {
    let strip = |t: &str| t.replace("[]", "").replace("[0]", "");
    let known: BTreeSet<String> = m["pairs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| strip(p["t"].as_str().unwrap()))
        .chain(m["kv"].as_array().into_iter().flatten().flat_map(|k| {
            k["keys"]
                .as_object()
                .unwrap()
                .values()
                .map(|t| strip(t.as_str().unwrap()))
        }))
        .chain(
            m["keyed"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|k| strip(k["t"].as_str().unwrap())),
        )
        .collect();
    let f: &[&str] = match m["fn"].as_str() {
        Some("ddb") => &[
            "hash_key",
            "range_key",
            "global_secondary_index",
            "local_secondary_index",
        ],
        Some("lbcond") => &["condition"],
        Some("firehose") => &["destination"],
        Some("s3notif") => &["+notif.queue", "+notif.topic", "+notif.lambda_function"],
        Some("keyspaces") => &["schema_definition"],
        Some("memory") => &["+strategy."],
        Some("budget") => &["notification.subscriber_"],
        Some("sg") => &["ingress", "egress"],
        Some("apigwstage") => &["+set."],
        Some("globaltable") => &["replica"],
        Some("waf") => &["rule.statement"],
        Some("mfas") => &[
            "software_token_mfa_configuration",
            "email_mfa_configuration",
        ],
        _ => &[],
    };
    let actions: Vec<&str>;
    let f = if m["fn"] == "iotrule" {
        actions = shapes::ACTIONS
            .iter()
            .map(|(t, _)| *t)
            .chain(["error_action"])
            .collect();
        &actions[..]
    } else {
        f
    };
    static IG: OnceLock<Regex> = OnceLock::new();
    let ig = IG.get_or_init(|| Regex::new(r"^(tags_all|region|timeouts|name_prefix|skip_|force_|wait_for|apply_immediately|id$|expected_bucket_owner|lifecycle|depends_on|triggers)").unwrap());
    fn go(
        v: &Value,
        p: &str,
        known: &BTreeSet<String>,
        ig: &Regex,
        f: &[&str],
        out: &mut BTreeSet<String>,
    ) {
        for (k, x) in v.as_object().into_iter().flatten() {
            let q = if p.is_empty() {
                k.clone()
            } else {
                format!("{p}.{k}")
            };
            let own = match q.split_once('.') {
                Some((a, b)) if a.starts_with('+') => b,
                _ => &q,
            };
            if k.starts_with('+')
                || ig.is_match(own)
                || f.iter().any(|f| q.starts_with(f))
                || known.contains(&q)
                || convert::empty(x)
                || x == &json!(false)
            {
                continue;
            }
            if x.as_array().is_some_and(|a| a.iter().any(Value::is_object))
                && known.iter().any(|t| t.starts_with(&format!("{q}.")))
            {
                for y in x.as_array().unwrap() {
                    go(y, &q, known, ig, f, out);
                    // A block may say something by being there, and the mapping only has what is deeper in it
                    let leaf = |t: &String| {
                        t.strip_prefix(&format!("{q}."))
                            .is_some_and(|l| !l.contains('.'))
                    };
                    if hollow(y) && !known.iter().any(leaf) {
                        out.insert(q.clone());
                    }
                }
                continue;
            }
            out.insert(q);
        }
    }
    let mut out = BTreeSet::new();
    go(vals, at, &known, ig, f, &mut out);
    // Write-only attributes never reach the state, and look empty in a plan
    for k in cfg
        .and_then(|c| c["expressions"].as_object())
        .into_iter()
        .flatten()
    {
        if k.0.ends_with("_wo") {
            out.insert(k.0.clone());
        }
    }
    out.into_iter().collect()
}
/// Whether nothing at all is written in a block or in the blocks in it
fn hollow(v: &Value) -> bool {
    match v {
        Value::Object(o) => o.values().all(hollow),
        Value::Array(a) => a.iter().all(hollow),
        v => convert::empty(v),
    }
}
/// The logical ids that a value refers to
fn refs(v: &Value, out: &mut BTreeSet<String>) {
    match v {
        Value::Array(a) => a.iter().for_each(|x| refs(x, out)),
        Value::Object(o) => {
            if let Some(l) = o.get("Ref").and_then(Value::as_str) {
                out.insert(l.into());
            }
            if let Some(l) = o.get("Fn::GetAtt").and_then(|x| x[0].as_str()) {
                out.insert(l.into());
            }
            o.values().for_each(|x| refs(x, out))
        }
        _ => {}
    }
}
/// What AWS accepts although the rule says otherwise. near gives the resources that this one refers to
fn fine<'a>(
    rule: &str,
    message: &str,
    own: &Value,
    made: &Value,
    near: impl Fn() -> Vec<&'a Value>,
) -> bool {
    let list = |v: &Value| match v {
        Value::Array(a) => a.clone(),
        v => vec![v.clone()],
    };
    match rule {
        // One subnet is enough in a Local Zone and on an Outpost
        "pf-elbv2-alb-subnet-count" => near().iter().any(|v| {
            let zone = v["availability_zone"].as_str().unwrap_or("");
            zone.split('-').count() > 4 || !v["outpost_arn"].is_null()
        }),
        // With the block, it is another call that turns on MFA, and it is not confirmed that this one fails
        "pf-cognito-mfa-sms-config" => own["software_token_mfa_configuration"][0].is_object(),
        // Only a public zone cannot be a top-level domain
        "pf-route53-hostedzone-name-tld" => own["vpc"].is_array(),
        // The older form of the EC2 actions, which PutMetricAlarm still documents
        "pf-cloudwatch-alarm-action-vendor" => message.contains("'swf'"),
        // A Deny with a condition, such as the usual one for requests without TLS, leaves the way open for others
        "pf-efs-file-system-policy" => {
            message.starts_with("the policy denies ")
                && list(&made["FileSystemPolicy"]["Statement"])
                    .iter()
                    .all(|s| s["Effect"] != "Deny" || s["Condition"].is_object())
        }
        // An empty Sid is like none, and the older aws_iam_policy_document writes one in every statement
        "pf-iam-policy-duplicate-sid" => message.starts_with("Sid '' "),
        // The policy may be an argument of the bucket, in the older form
        "pf-cloudtrail-trail-s3-bucket-policy-missing" => {
            near().iter().any(|v| !v["policy"].is_null())
        }
        // The documentation does not allow a wildcard as the last label, but it is in use
        "pf-elbv2-rule-host-header-format" => message.contains(".*'"),
        _ => false,
    }
}
/// A rule that misses another resource says nothing when one of that type is there and it is not known what it belongs to
fn elsewhere(rule: &str, rs: &[plan::Res]) -> bool {
    let (ty, by) = match rule {
        "pf-cloudtrail-trail-s3-bucket-policy-missing" => ("aws_s3_bucket_policy", "bucket"),
        "pf-iot-rule-lambda-permission" => ("aws_lambda_permission", "function_name"),
        "pf-lambda-efs-mount-target-every-az" => ("aws_efs_mount_target", "subnet_id"),
        "pf-apigwv2-stage-route-settings-key" => ("aws_apigatewayv2_route", "route_key"),
        _ => return false,
    };
    rs.iter()
        .any(|r| r.ty == ty && r.vals[by] == convert::unknown())
}
/// Whether a resource may wait for something that its own module does not show
fn waits(plan: &Value, r: &plan::Res) -> bool {
    let text = r.cfg.map(|c| c.to_string()).unwrap_or_default();
    if text.contains("\"module.") || text.contains("\"local.") {
        return true;
    }
    let mut m = &plan["configuration"]["root_module"];
    r.mkey.split('.').filter(|k| !k.is_empty()).any(|k| {
        let call = &m["module_calls"][k];
        m = &call["module"];
        call["depends_on"].is_array()
    })
}
/// Replaces what is unknown, and what refers to something that is not in the list
fn blur(v: &mut Value, here: Option<&BTreeSet<String>>, new: &mut impl FnMut() -> Value) {
    let gone = |l: &Value| {
        let l = l.as_str().unwrap_or("");
        l == UNKNOWN || here.is_some_and(|h| !h.contains(l))
    };
    if convert::is_fn(v)
        && (v.get("Ref").is_some_and(gone) || v.get("Fn::GetAtt").is_some_and(|x| gone(&x[0])))
    {
        *v = new();
        return;
    }
    match v {
        Value::Array(a) => a.iter_mut().for_each(|x| blur(x, here, new)),
        Value::Object(o) => o.values_mut().for_each(|x| blur(x, here, new)),
        _ => {}
    }
}
/// Whether an entry of the mapping is about this resource
fn fits(m: &Value, r: &plan::Res) -> bool {
    let only = m["only"].as_object();
    let written = |(k, v): (&String, &Value)| {
        r.vals[k] == *v || *v == json!(true) && !convert::empty(&r.vals[k])
    };
    only.is_none_or(|o| o.iter().all(written))
}
/// What each of the resources says that CloudFormation needs for this one, and the value of a list that it is about
fn parts(m: &Value, vals: &Value) -> Vec<(Value, Option<(String, usize)>)> {
    let Some(lists) = m["spread"].as_array() else {
        return vec![(vals.clone(), None)];
    };
    let mut rest = vals.clone();
    let mut each = vec![];
    for k in lists.iter().filter_map(Value::as_str) {
        match rest.as_object_mut().and_then(|o| o.remove(k)) {
            Some(Value::Array(l)) => {
                each.extend(l.into_iter().enumerate().map(|(n, v)| (k, json!([v]), n)))
            }
            Some(v) if !convert::empty(&v) && v != json!(false) => each.push((k, v, 0)),
            _ => {}
        }
    }
    each.into_iter()
        .map(|(k, v, n)| {
            let mut one = rest.clone();
            one[k] = v;
            (one, Some((k.to_string(), n)))
        })
        .collect()
}
/// The resources that one refers to or that refer to it, and those that share such a resource with it.
/// A list that separate resources add to only counts for a rule that reads it
fn near_by<'a>(
    props: &'a BTreeMap<String, BTreeSet<(String, Option<String>)>>,
    l: &str,
    reads: &BTreeSet<String>,
) -> BTreeSet<&'a str> {
    let hop = |from: &BTreeSet<&'a str>| {
        let mut to = from.clone();
        for (a, bs) in props {
            for (b, list) in bs {
                if list.as_ref().is_some_and(|p| !reads.contains(p)) {
                    continue;
                }
                if from.contains(a.as_str()) {
                    to.insert(b);
                }
                if from.contains(b.as_str()) {
                    to.insert(a);
                }
            }
        }
        to
    };
    let start = props
        .keys()
        .filter(|k| *k == l)
        .map(String::as_str)
        .collect();
    let mut all = hop(&hop(&start));
    all.retain(|x| *x != l);
    all
}
/// The provider's version, from .terraform.lock.hcl
fn provider_version(dir: &Path) -> Option<Vec<u64>> {
    let s = std::fs::read_to_string(dir.join(".terraform.lock.hcl")).ok()?;
    let c = Regex::new(r#"(?s)provider "[^"]*hashicorp/aws" \{.*?version\s*=\s*"([^"]+)""#)
        .unwrap()
        .captures(&s)?;
    ver(&c[1])
}
fn ver(s: &str) -> Option<Vec<u64>> {
    s.split('.').map(|x| x.parse().ok()).collect()
}

/// Replaces the CloudFormation names in a message with the Terraform names
fn rename(
    msg: &str,
    m: &Value,
    src: &BTreeMap<String, String>,
    names: &HashMap<String, String>,
) -> String {
    let tidy = |t: &str| {
        let t = t.replace("[]", "").replace("[0]", "");
        if let Some(r) = t.strip_prefix('+') {
            r.split_once('.')
                .map(|x| x.1.to_string())
                .unwrap_or_default()
        } else {
            t
        }
    };
    let mut by: HashMap<String, BTreeSet<String>> = HashMap::new();
    for p in m["pairs"].as_array().unwrap() {
        by.entry(
            p["c"]
                .as_str()
                .unwrap()
                .replace("[]", "")
                .replace("[0]", "")
                .rsplit('.')
                .next()
                .unwrap()
                .into(),
        )
        .or_default()
        .insert(tidy(p["t"].as_str().unwrap()));
    }
    let mut own: HashMap<String, BTreeSet<String>> = HashMap::new();
    for (c, t) in src {
        own.entry(c.rsplit('.').next().unwrap().into())
            .or_default()
            .insert(tidy(t));
    }
    static W: OnceLock<Regex> = OnceLock::new();
    let w = W.get_or_init(|| {
        Regex::new(
            r"(?:[A-Z][A-Za-z0-9]*\.)*([A-Z][A-Za-z0-9]{4,})\b|\bTf\d+(?:Res|Raw|With\d*|Group)\b",
        )
        .unwrap()
    });
    w.replace_all(msg, |c: &Captures| {
        if let Some(a) = names.get(&c[0]) {
            return a.clone();
        }
        let Some(l) = c.get(1) else {
            return c[0].to_string();
        };
        // In several places it may still have the same name
        let one = |s: Option<&BTreeSet<String>>| {
            let s = s?;
            let last: BTreeSet<&str> = s.iter().filter_map(|t| t.rsplit('.').next()).collect();
            let t = match (s.len(), last.first()) {
                (1, _) => s.first()?.as_str(),
                (_, Some(t)) if last.len() == 1 => t,
                _ => return None,
            };
            (!t.is_empty()).then(|| t.to_string())
        };
        // Names that are also English words (such as Memory) stay as they are when they are one word in lower case after the first letter
        if c[0].contains('.')
            && let Some(p) = m["pairs"].as_array().unwrap().iter().find(|p| {
                p["c"]
                    .as_str()
                    .unwrap()
                    .replace("[]", "")
                    .replace("[0]", "")
                    == c[0]
            })
        {
            return tidy(p["t"].as_str().unwrap());
        }
        let camel = l.as_str().chars().skip(1).any(|c| c.is_uppercase());
        if !camel {
            return c[0].to_string();
        }
        one(own.get(l.as_str()))
            .or_else(|| one(by.get(l.as_str())))
            .unwrap_or_else(|| c[0].to_string())
    })
    .into_owned()
}

/// Rewrites CloudFormation phrases into words that Terraform users know
fn wording(s: &str) -> String {
    static R: OnceLock<Vec<(Regex, &str)>> = OnceLock::new();
    let rules = R.get_or_init(|| {
        [
            (r" ?\(in CDK[^()]*(?:\([^()]*\)[^()]*)*\)", ""),
            (r"\b(?:Fn::)?GetAtt [A-Z]\w*\.Arn\b", "the arn attribute"),
            (r"\bRef\b", "id"),
            (
                r"\bthe (?:stack|resource handler) fails\b",
                "the apply fails",
            ),
            (r"\b(this|the) stack\b", "$1 configuration"),
            (r"\bthis template\b", "this configuration"),
            (r"\bCloudFormation (may create|generates)\b", "Terraform $1"),
            (
                r"\b[Aa]dd DependsOn for\b",
                "Refer to it, or add depends_on for",
            ),
            (r"([ (])DependsOn it\b", "${1}depends_on it"),
        ]
        .map(|(re, to)| (Regex::new(re).unwrap(), to))
        .into()
    });
    rules
        .iter()
        .fold(s.to_string(), |s, (re, to)| re.replace_all(&s, *to).into())
}

/// The bundled schemas. The engine asks for them, and they take a while to load
fn schemas() -> &'static SchemaValidator {
    static S: OnceLock<SchemaValidator> = OnceLock::new();
    S.get_or_init(SchemaValidator::default)
}
/// Loads what every check needs, whatever is in the plan
pub fn warm_up() {
    data();
    schemas();
}

/// The engines of one check by the rules in them. Compiling the rules takes longer than running them, and every pass has the same ones
#[derive(Default)]
struct Engines(Vec<(Vec<(String, String)>, RegoEngine)>);
impl Engines {
    fn get(&mut self, rules: Vec<(String, String)>) -> Result<&RegoEngine> {
        let i = match self.0.iter().position(|(r, _)| *r == rules) {
            Some(i) => i,
            None => {
                let custom_rules = rules
                    .iter()
                    .cloned()
                    .map(|(name, content)| ExternalRuleSource { name, content })
                    .collect();
                let e = RegoEngine::new_external_only(EngineConfig {
                    custom_rules,
                    ..Default::default()
                })?;
                self.0.push((rules, e));
                self.0.len() - 1
            }
        };
        Ok(&self.0[i].1)
    }
}

pub fn check(plan: &Value, dir: &Path, exclude: &BTreeSet<String>, warn: bool) -> Result<Report> {
    let tree = Tree::load(dir);
    let mut engines = Engines::default();
    let mut rep = pass(
        &mut engines,
        plan,
        dir,
        &tree,
        exclude,
        warn,
        Maybe::Written,
    )?;
    // A value that came through a variable may be null, which means not written. Keep only findings that occur either way
    let key = |f: &Finding| (f.rule.clone(), f.address.clone(), f.message.clone());
    if !rep.findings.is_empty() {
        let other = pass(&mut engines, plan, dir, &tree, exclude, warn, Maybe::Absent)?;
        let both: BTreeMap<_, _> = other.findings.iter().map(|f| (key(f), f.error)).collect();
        rep.findings.retain_mut(|f| {
            let error = both.get(&key(f));
            f.unsure |= f.error && error == Some(&false);
            f.error &= error == Some(&true);
            if f.unsure {
                f.destroyed = None;
            }
            error.is_some()
        });
    }
    // What AWS already has with the same problem, it took once. A change of something else, like a tag, does not bring it up again
    if let Some(now) = as_it_is(plan, &rep.findings) {
        let old = pass(
            &mut engines,
            &now,
            dir,
            &tree,
            exclude,
            warn,
            Maybe::Written,
        )?;
        let old: BTreeSet<_> = old.findings.iter().map(key).collect();
        rep.findings.retain(|f| !old.contains(&key(f)));
    }
    Ok(rep)
}

/// The plan with only the resources that stay, and with the values that they have now. None when no finding is about one
fn as_it_is(plan: &Value, findings: &[Finding]) -> Option<Value> {
    let stays = |r: &Value| {
        let a = &r["change"]["actions"];
        *a == json!(["no-op"]) || *a == json!(["update"])
    };
    let all = plan["resource_changes"].as_array()?;
    all.iter()
        .find(|r| stays(r) && findings.iter().any(|f| r["address"] == *f.address))?;
    let mut now = plan.clone();
    let list = now["resource_changes"].as_array_mut()?;
    list.retain(stays);
    for r in list {
        r["change"]["after"] = r["change"]["before"].clone();
        r["change"]["after_unknown"] = json!({});
    }
    Some(now)
}

fn pass(
    engines: &mut Engines,
    plan: &Value,
    dir: &Path,
    tree: &Tree,
    exclude: &BTreeSet<String>,
    warn: bool,
    maybe: Maybe,
) -> Result<Report> {
    let d = data();
    let rs = plan::resources(plan, tree, d, maybe);
    let child = plan::children(d);
    let mut inv: HashMap<&str, Vec<&str>> = HashMap::new();
    for (ct, m) in d.map.iter().filter(|(_, m)| m["beside"].is_null()) {
        inv.entry(m["tf"].as_str().unwrap()).or_default().push(ct)
    }
    let mut beside: HashMap<&str, Vec<&str>> = HashMap::new();
    for (ct, m) in d.map.iter().filter(|(_, m)| m["beside"].is_string()) {
        beside
            .entry(m["tf"].as_str().unwrap())
            .or_default()
            .push(ct)
    }
    struct Info {
        i: usize,
        /// Its entry in the mapping
        ct: Option<String>,
        /// Of a list where each value is a resource of its own: the name, and which one this is
        nth: Option<(String, usize)>,
        src: BTreeMap<String, String>,
        props: Value,
        miss: Vec<String>,
        /// Documents that are written but not known until apply
        unk: Vec<String>,
        /// Keys inside its documents whose value is not known until apply
        blank: BTreeSet<String>,
        /// Some of it is not known until apply, and the rules cannot see that
        opaque: bool,
        /// The resources that this one stands for
        of: Vec<String>,
    }
    let mut info: HashMap<String, Info> = HashMap::new();
    let mut names = HashMap::new();
    let mut docs: BTreeMap<(Option<String>, &str), Map<String, Value>> = BTreeMap::new();
    let mut owners: BTreeMap<(Option<String>, &str), BTreeSet<Option<&String>>> = BTreeMap::new();
    let mut rep = Report {
        findings: vec![],
        resources: rs.len(),
        checked: 0,
        unchecked: vec![],
        no_rules: BTreeSet::new(),
        opaque: vec![],
        ignored: 0,
    };
    let mut types: BTreeSet<String> = BTreeSet::new();
    // What goes past a limit of the AWS API
    let mut over: Vec<(usize, limits::Hit)> = vec![];
    for (i, r) in rs.iter().enumerate() {
        let place = r.region.as_ref().map_or(r.place.as_str(), |_| "");
        let here = (r.region.clone(), place);
        owners
            .entry(here.clone())
            .or_default()
            .insert(r.account.as_ref());
        let doc = docs.entry(here).or_default();
        names.insert(id(i), r.addr.to_string());
        names.insert(native(i), r.addr.to_string());
        let mut raw: Map<String, Value> = r
            .vals
            .as_object()
            .unwrap()
            .iter()
            .filter(|(k, _)| !k.starts_with('+'))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        // Only what it says itself
        for g in r.grown.iter().rev() {
            if let Some(l) = raw.get_mut(&g.list).and_then(Value::as_array_mut) {
                l.truncate(g.at);
                if l.is_empty() {
                    raw.remove(&g.list);
                }
            }
        }
        let raw = Value::Object(raw);
        let secrets = &r.rc["change"]["after_sensitive"];
        let found = limits::check(r.ty, &raw, secrets, &r.defaults).into_iter();
        over.extend(found.chain(calls::check(r.ty, &raw)).map(|h| (i, h)));
        doc.insert(native(i), json!({"Type": r.ty, "Properties": raw}));
        types.insert(r.ty.into());
        info.insert(
            native(i),
            Info {
                i,
                ct: None,
                nth: None,
                src: BTreeMap::new(),
                props: Value::Null,
                miss: vec![],
                unk: vec![],
                blank: BTreeSet::new(),
                opaque: false,
                of: vec![],
            },
        );
        let best = inv.get(r.ty).and_then(|l| {
            // What went into another resource is judged there
            let fits = |c: &&&str| fits(&d.map[**c], r) && !(r.merged && c.contains('@'));
            l.iter().filter(fits).max_by_key(|c| {
                (
                    d.map[**c]["manual"] == json!(true),
                    d.map[**c]["pairs"].as_array().unwrap().len(),
                )
            })
        });
        let Some(ct) = best else {
            if !child.contains_key(r.ty) {
                rep.no_rules.insert(r.raw.into());
            }
            continue;
        };
        // Some of what is one resource here is several in CloudFormation
        let more = beside.get(r.ty).into_iter().flatten().filter(|ct| {
            let mut there = vec![];
            let at = convert::segs(d.map[**ct]["beside"].as_str().unwrap());
            convert::walk(&r.vals, &at, &mut vec![], true, &mut there);
            !there.is_empty()
        });
        let first = parts(&d.map[*ct], &r.vals)
            .into_iter()
            .map(|(vals, nth)| (ct, vals, nth));
        let more = more.map(|ct| (ct, r.vals.clone(), None));
        for (n, (ct, vals, nth)) in first.chain(more).enumerate() {
            let own = if n == 0 {
                id(i)
            } else {
                format!("Tf{i}With{n}")
            };
            names.insert(own.clone(), r.addr.to_string());
            let m = &d.map[*ct];
            let o = convert::to_cfn(m, &vals, &id(i));
            let mut miss = missing(m, &vals, r.cfg);
            miss.retain(|x| !r.defaults.contains(x));
            if !o.unk.is_empty() && n == 0 {
                rep.opaque.push((r.addr.into(), o.unk.clone()))
            }
            let opaque = !o.unk.is_empty() || !r.vague.is_empty();
            miss.extend(o.unk.iter().cloned());
            miss.extend(r.vague.iter().chain(&r.loose).cloned());
            // The same for the separate resources that were brought into this one
            for (key, k) in &r.kids {
                let link = m["children"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|c| c["as"].as_str() == key.strip_prefix('+'))
                    .find_map(|c| c["link"].as_str())
                    .unwrap_or("");
                let mut l = missing_in(m, &rs[*k].vals, rs[*k].cfg, key);
                l.retain(|x| {
                    let own = x.strip_prefix(&format!("{key}."));
                    !own.is_some_and(|o| {
                        link.split('|').any(|l| l == o) || rs[*k].defaults.iter().any(|d| d == o)
                    })
                });
                miss.extend(l)
            }
            types.insert(cfn(ct).to_string());
            let after: Vec<String> = r.after.iter().map(|i| id(*i)).collect();
            doc.insert(
                own.clone(),
                json!({"Type": cfn(ct), "Properties": o.props, "DependsOn": after}),
            );
            info.insert(
                own,
                Info {
                    i,
                    ct: Some(ct.to_string()),
                    nth,
                    src: o.src,
                    props: o.props,
                    miss,
                    unk: o.unk,
                    blank: o.blank,
                    opaque,
                    of: vec![],
                },
            );
        }
    }
    // Some rules look at all the resources of a kind that belong together, which CloudFormation can write as one
    for (ct, g) in &d.groups {
        let [each, list, by] = ["each", "list", "by"].map(|k| g[k].as_str().unwrap());
        for doc in docs.values_mut() {
            let mut of: BTreeMap<String, Vec<String>> = BTreeMap::new();
            for (l, r) in doc.iter().filter(|(_, r)| r["Type"] == each) {
                let v = &r["Properties"][by];
                if !v.is_null() && *v != convert::unknown() {
                    of.entry(v.to_string()).or_default().push(l.clone());
                }
            }
            for l in of.into_values().filter(|l| l.len() > 1) {
                let items: Vec<Value> = l
                    .iter()
                    .map(|l| {
                        let mut p = doc[l]["Properties"].clone();
                        p.as_object_mut().unwrap().remove(by);
                        p
                    })
                    .collect();
                let first = &info[&l[0]];
                let own = format!("Tf{}Group", first.i);
                names.insert(own.clone(), rs[first.i].addr.to_string());
                types.insert(ct.clone());
                let props = json!({by: first.props[by], list: items});
                info.insert(
                    own.clone(),
                    Info {
                        i: first.i,
                        ct: Some(ct.clone()),
                        nth: None,
                        src: BTreeMap::new(),
                        props: props.clone(),
                        miss: vec![],
                        unk: vec![],
                        blank: BTreeSet::new(),
                        opaque: false,
                        of: l,
                    },
                );
                doc.insert(own, json!({"Type": ct, "Properties": props}));
            }
        }
    }
    // Which resource refers to which, and the property if separate resources add to it
    let props: BTreeMap<String, BTreeSet<(String, Option<String>)>> = info
        .iter()
        .filter(|(_, i)| i.ct.is_some())
        .map(|(l, i)| {
            let top = |s: &str| s.split(['.', '[']).next().unwrap_or("").to_string();
            let grown = |p: &str| {
                let mut from = i.src.iter().filter(|(c, _)| top(c) == p);
                from.any(|(_, t)| rs[i.i].grown.iter().any(|g| g.list == top(t)))
            };
            let mut all = BTreeSet::new();
            for (p, v) in i.props.as_object().into_iter().flatten() {
                let mut to = BTreeSet::new();
                refs(v, &mut to);
                let list = grown(p).then(|| p.clone());
                all.extend(to.into_iter().map(|t| (t, list.clone())));
            }
            (l.clone(), all)
        })
        .collect();
    // Load only the rules about types that occur
    let pv = provider_version(dir);
    let touches = |r: &Value| {
        r["types"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t == "*" || types.contains(t.as_str().unwrap()))
    };
    let mut by_service: BTreeMap<&str, String> = BTreeMap::new();
    let tf_types: BTreeSet<&str> = d
        .rules
        .iter()
        .flat_map(|r| r["types"].as_array().unwrap())
        .filter_map(Value::as_str)
        .collect();
    rep.no_rules
        .retain(|t| !tf_types.contains(t.as_str()) && !d.limits.contains_key(t));
    for r in d.rules.iter().filter(|r| touches(r)) {
        let rid = r["id"].as_str().unwrap();
        if exclude.contains(rid) {
            continue;
        }
        if r["on"] != json!(true) {
            rep.unchecked.push(rid.into());
            continue;
        }
        // Leave out rules that the provider itself covers from this version on
        if let (Some(p), Some(s)) = (&pv, d.provider[rid].as_str().and_then(ver))
            && *p >= s
        {
            continue;
        }
        rep.checked += 1;
        let s = by_service
            .entry(r["service"].as_str().unwrap())
            .or_insert_with(|| "package cdk_preflight\n\nimport rego.v1\n\n".into());
        s.push_str(r["rego"].as_str().unwrap());
        s.push('\n');
    }
    // The file and the line of an attribute, and whether a comment there says to leave the rule out
    let place = |r: &plan::Res, at: &[(String, Option<usize>)], leaf: Option<&str>, rule: &str| {
        let Some((f, b)) = tree.resource(&r.mkey, r.raw, r.name) else {
            return Default::default();
        };
        let line = hcl::line(f, b, at, leaf);
        let file = dir
            .join(&f.path)
            .components()
            .skip_while(|c| *c == std::path::Component::CurDir)
            .collect::<std::path::PathBuf>()
            .display()
            .to_string()
            .replace('\\', "/");
        (file, line, hcl::ignored(f, b, line, rule))
    };
    let replaced = |i: usize| rs[i].rc["change"]["actions"] == json!(["delete", "create"]);
    // AWS has already accepted a resource that does not change
    let noop = |i: usize| rs[i].rc["change"]["actions"] == json!(["no-op"]);
    for (here, mut res) in docs {
        // Only when all of it goes to one account
        let mut owner = owners.remove(&here).unwrap_or_default().into_iter();
        let account = owner.next().flatten().filter(|_| owner.next().is_none());
        let region = here.0;
        let here: BTreeSet<String> = res.keys().cloned().collect();
        let mut n = 0;
        for (l, r) in &mut res {
            // The rules cannot see a resource of another region or one that has no counterpart
            let here = (!l.ends_with("Raw")).then_some(&here);
            if let (Some(h), Some(l)) = (here, r["DependsOn"].as_array_mut()) {
                l.retain(|x| x.as_str().is_some_and(|x| h.contains(x)))
            }
            blur(&mut r["Properties"], here, &mut || {
                // Two unknown values may be the same or not, so a finding has to hold with both
                n += usize::from(maybe == Maybe::Absent);
                json!({"Ref": format!("{UNKNOWN}{}", if n == 0 { String::new() } else { n.to_string() })})
            });
        }
        let params: Map<String, Value> = std::iter::once(UNKNOWN.to_string())
            .chain((1..=n).map(|i| format!("{UNKNOWN}{i}")))
            .map(|k| (k, json!({"Type": "String"})))
            .collect();
        let mut custom = d.libs.clone();
        custom.extend(
            by_service
                .iter()
                .map(|(s, c)| (format!("_pf_service_{s}"), c.clone())),
        );
        let known = [
            region.map(|r| format!("deploy_region := {}\n", json!(r))),
            account.map(|a| format!("deploy_account := {}\n", json!(a))),
        ];
        custom.push((
            "_pf_deploy_environment".into(),
            known.into_iter().flatten().fold(
                "package cdk_preflight\n\nimport rego.v1\n\n".into(),
                |s, l| s + &l,
            ),
        ));
        let e = engines.get(custom)?;
        let doc = serde_json::to_vec(&json!({"Resources": res, "Parameters": params}))?;
        let out = validate_bytes_with_path(
            e,
            schemas(),
            &doc,
            ValidateConfig::default(),
            "plan.json".into(),
        )?;
        for x in out
            .diagnostics
            .iter()
            .filter(|x| x.rule_id.starts_with("pf-") || x.rule_id.starts_with("tf-"))
        {
            let Some(inf) = x.entity.as_ref().and_then(|e| info.get(&e.logical_id)) else {
                continue;
            };
            let path = x.property_path.clone().unwrap_or_default();
            let path = path.replace('[', ".").replace(']', "");
            let mut pp = path.strip_prefix("Properties.").unwrap_or("");
            let mut inf = inf;
            // A finding about one of several is about that resource
            let all = &inf.of;
            if !all.is_empty() {
                let mut l = pp.splitn(3, '.').skip(1);
                let n = l.next().and_then(|n| n.parse::<usize>().ok());
                pp = l.next().unwrap_or("");
                inf = &info[all.get(n.unwrap_or(0)).unwrap_or(&all[0])];
            }
            // It does not fit a resource that only makes the same thing
            let skip = inf.ct.as_ref().map(|c| &d.map[c]["skip"]);
            if skip.is_some_and(|l| {
                l.as_array()
                    .is_some_and(|l| l.contains(&json!(x.rule_id.as_str())))
            }) {
                continue;
            }
            // It judges a value that is not known yet
            if x.message.contains(UNKNOWN) {
                continue;
            }
            // A rule may have needed what is not known yet, here or in a resource that this one refers to. Then it says nothing
            if let Some(reads) = d.reads.get(&x.rule_id) {
                let several = reads.iter().filter(|w| w.starts_with("AWS::")).count() > 1;
                let blind = |y: &Info| {
                    (y.opaque || !reads.is_disjoint(&y.blank))
                        && y.ct.as_ref().is_some_and(|t| reads.contains(cfn(t)))
                };
                // The finding is about the resource as a whole, so something may be missing that is only unknown
                let gone = pp.is_empty()
                    && inf.src.iter().any(|(c, t)| {
                        inf.unk.contains(t) && c.split('.').any(|w| reads.contains(w))
                    });
                if gone
                    || !reads.is_disjoint(&inf.blank)
                    || several
                        && near_by(
                            &props,
                            x.entity.as_ref().map_or("", |e| &e.logical_id),
                            reads,
                        )
                        .iter()
                        .filter_map(|l| info.get(*l))
                        .any(blind)
                {
                    continue;
                }
            }
            let near = || {
                let mut to = BTreeSet::new();
                refs(&inf.props, &mut to);
                let l = to.iter().filter_map(|l| info.get(l));
                l.map(|i| &rs[i.i].vals).collect()
            };
            if fine(&x.rule_id, &x.message, &rs[inf.i].vals, &inf.props, near)
                || path == "DependsOn" && waits(plan, &rs[inf.i])
                || elsewhere(&x.rule_id, &rs)
            {
                continue;
            }
            let ps: Vec<&str> = if pp.is_empty() {
                vec![]
            } else {
                pp.split('.').collect()
            };
            let word = |s: &&str| s.parse::<usize>().is_err();
            let mut nums: Vec<usize> = ps.iter().filter_map(|s| s.parse().ok()).collect();
            let mut t = if inf.ct.is_none() {
                pp.to_string()
            } else {
                String::new()
            };
            let mut whole = false;
            for k in (1..=ps.len()).rev() {
                if !t.is_empty() {
                    break;
                }
                let exact = inf.src.get(&ps[..k].join("."));
                if exact.is_some() && !ps[..k].iter().all(word) {
                    // The place is in what it stands for, so only what comes after it counts
                    nums = ps[k..].iter().filter_map(|s| s.parse().ok()).collect();
                }
                let words = || ps[..k].iter().copied().filter(word).collect::<Vec<_>>();
                if let Some(s) = exact.or_else(|| inf.src.get(&words().join("."))) {
                    t = s.clone();
                    whole = k < ps.len()
                }
            }
            if t.is_empty()
                && let Some(h) = ps.first()
                && let Some((_, s)) = inf.src.iter().find(|(c, _)| c.split('.').next() == Some(h))
            {
                t = s.split('.').next().unwrap().into()
            }
            let top = t.split(['.', '[']).next().unwrap_or("").to_string();
            let mut own = inf.i;
            if t.starts_with('+') {
                let k: Vec<usize> = rs[inf.i]
                    .kids
                    .iter()
                    .filter(|k| k.0 == top)
                    .map(|k| k.1)
                    .collect();
                let n = match convert::segs(&t)[0].k {
                    convert::K::At(n) => n,
                    convert::K::List => nums.first().copied().unwrap_or(0),
                    _ => 0,
                };
                if let Some(n) = k.get(n).or(k.first()) {
                    own = *n
                }
                t = t
                    .split_once('.')
                    .map(|x| x.1.to_string())
                    .unwrap_or_default()
            }
            // An item of the list that came from a separate resource
            let n = nums.first().copied();
            if let Some(g) = rs[inf.i]
                .grown
                .iter()
                .find(|g| g.list == top && Some(g.at) == n)
            {
                own = g.kid;
                nums.remove(0);
                let rest = t.split_once('.').map(|x| x.1.to_string());
                t = g.from.clone().or(rest).unwrap_or_default();
            }
            // It says that something is missing, but it is there and only not known until apply
            if inf.unk.contains(&t) {
                continue;
            }
            if noop(own) && noop(inf.i) && all.iter().all(|l| noop(info[l].i)) {
                continue;
            }
            let mut it = nums.iter().copied();
            let mut at: Vec<(String, Option<usize>)> = if t.is_empty() {
                vec![]
            } else {
                convert::segs(&t)
                    .into_iter()
                    .map(|s| {
                        let n = match s.k {
                            convert::K::List => it.next(),
                            convert::K::At(n) => Some(n),
                            _ => None,
                        };
                        (s.n, n)
                    })
                    .collect()
            };
            if let (Some((list, n)), Some(at)) = (&inf.nth, at.first_mut())
                && at.0 == *list
            {
                at.1 = Some(*n);
            }
            let r = &rs[own];
            let leaf = if whole {
                ps.iter().rev().copied().find(|s| word(s))
            } else {
                None
            };
            let (file, line, ignored) = place(r, &at, leaf, &x.rule_id);
            if ignored {
                rep.ignored += 1;
                continue;
            }
            // When an attribute that the mapping lacks is written, a finding that something is missing is not certain
            let mut cur = Some(&inf.props);
            for s in &ps {
                cur = cur.and_then(|c| {
                    if let Ok(n) = s.parse::<usize>() {
                        c.get(n)
                    } else {
                        c.get(*s)
                    }
                })
            }
            let present = inf.ct.is_none()
                || !ps.is_empty()
                    && cur.is_some_and(|c| {
                        (convert::is_fn(c) && *c != convert::unknown())
                            || !(c.is_object() || c.is_array())
                            || ps.len() <= 1
                    });
            let near = inf.miss.iter().any(|m| m.split('.').next() == Some(&top));
            let is_err = matches!(x.severity, Severity::Error | Severity::Fatal);
            let unsure = is_err && !inf.miss.is_empty() && (!present || near);
            let map = inf.ct.as_ref().map(|c| &d.map[c]);
            let tr = |s: &str| {
                map.map(|m| wording(&rename(s, m, &inf.src, &names)))
                    .unwrap_or_else(|| s.to_string())
            };
            // Without create_before_destroy, the old one is already gone when the create fails
            let destroyed = [own, inf.i]
                .into_iter()
                .find(|i| replaced(*i))
                .filter(|_| is_err && !unsure)
                .map(|i| rs[i].addr.to_string());
            rep.findings.push(Finding {
                destroyed,
                error: is_err && !unsure && !warn,
                unsure,
                rule: x.rule_id.clone(),
                address: r.addr.into(),
                file,
                line,
                message: tr(&x.message),
                fix: tr(x.suggested_fix.as_deref().unwrap_or("")),
                url: x.documentation_url.clone().unwrap_or_default(),
            });
        }
    }
    for (i, h) in over {
        let r = &rs[i];
        if noop(i) || exclude.contains(h.rule) {
            continue;
        }
        let (file, line, ignored) = place(r, &h.at, h.leaf.as_deref(), h.rule);
        if ignored {
            rep.ignored += 1;
            continue;
        }
        // A rule says more about it than a number
        let told = |f: &Finding| {
            let same = f.address == r.addr && f.line == line && line > 0;
            same && !limits::RULES.contains(&f.rule.as_str()) && (f.error || !h.sure)
        };
        let call = calls::RULES.contains(&h.rule);
        if !call && rep.findings.iter().any(told) {
            continue;
        }
        let name: Vec<&str> = h.at.iter().map(|a| a.0.as_str()).collect();
        rep.findings.push(Finding {
            destroyed: (h.sure && replaced(i)).then(|| r.addr.into()),
            error: h.sure && !warn,
            unsure: false,
            rule: h.rule.into(),
            address: r.addr.into(),
            file,
            line,
            message: if call {
                h.what
            } else {
                format!("{} {}", name.join("."), h.what)
            },
            fix: String::new(),
            url: String::new(),
        });
    }
    // The same rule may look at a resource by itself and together with others
    let mut seen = BTreeSet::new();
    rep.findings
        .retain(|f| seen.insert((f.rule.clone(), f.address.clone(), f.message.clone())));
    rep.findings.sort_by(|a, b| {
        let key = |f: &Finding| {
            // What would be lost comes first
            let kept = f.destroyed.is_none();
            (
                kept,
                f.file.clone(),
                f.line,
                f.address.clone(),
                f.rule.clone(),
            )
        };
        key(a).cmp(&key(b))
    });
    Ok(rep)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terraform_wording() {
        for (from, to) in [
            (
                "List the queues with Ref (the queue URL), not Fn::GetAtt Queue.Arn",
                "List the queues with id (the queue URL), not the arn attribute",
            ),
            (
                "Use \"integrations/<id>\" (in CDK/CloudFormation: Fn::Join over the Integration's Ref)",
                "Use \"integrations/<id>\"",
            ),
            ("the stack fails with \"x\"", "the apply fails with \"x\""),
            ("the stack deploys to %s", "the configuration deploys to %s"),
            ("the launch template sets it", "the launch template sets it"),
        ] {
            assert_eq!(wording(from), to);
        }
    }

    /// The engine can load all embedded rules, service by service
    #[test]
    fn every_rule_compiles() {
        let d = data();
        let mut by: BTreeMap<&str, String> = BTreeMap::new();
        for r in d.rules.iter().filter(|r| r["on"] == json!(true)) {
            by.entry(r["service"].as_str().unwrap())
                .or_insert_with(|| "package cdk_preflight\n\nimport rego.v1\n\n".into())
                .push_str(r["rego"].as_str().unwrap());
        }
        let libs = d
            .libs
            .iter()
            .map(|(name, content)| (name.clone(), content.clone()));
        let rules = by
            .into_iter()
            .map(|(name, content)| (name.to_string(), content));
        let custom_rules = libs
            .chain(rules)
            .map(|(name, content)| ExternalRuleSource { name, content })
            .collect();
        RegoEngine::new_external_only(EngineConfig {
            custom_rules,
            ..Default::default()
        })
        .unwrap();
    }
}
