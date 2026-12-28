//! Shapes that cannot be written one to one in the mapping. The same as F in scripts/convert.js
use crate::convert::{empty, is_fn};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

type Src = BTreeMap<String, String>;

fn has(v: &Value, k: &str) -> bool {
    v.get(k).is_some_and(|x| !empty(x))
}
fn list<'a>(v: &'a Value, k: &str) -> &'a [Value] {
    v.get(k)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
}
/// The values that are there, under their CloudFormation names
fn pick(v: &Value, names: &[(&str, &str)]) -> Value {
    let l = names.iter().filter(|(a, _)| has(v, a));
    l.map(|(a, b)| (b.to_string(), v[*a].clone()))
        .collect::<Map<_, _>>()
        .into()
}
/// Says where each item of a list comes from, in place of what the attributes one by one say
fn from(src: &mut Src, key: &str, items: impl IntoIterator<Item = String>) {
    let under = format!("{key}.");
    src.retain(|k, _| k != key && !k.starts_with(&under));
    for (i, t) in items.into_iter().enumerate() {
        src.insert(format!("{key}.{i}"), t);
    }
}
fn upper(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
}
fn pascal_name(k: &str) -> String {
    k.split('_').map(upper).collect()
}
/// snake_case keys to PascalCase, at every level. With flat, a block that occurs once becomes the object itself
fn pascal(v: &Value, flat: bool) -> Value {
    match v {
        _ if is_fn(v) => v.clone(),
        Value::Array(a) => a.iter().map(|x| pascal(x, flat)).collect(),
        Value::Object(o) => o
            .iter()
            .filter(|(_, x)| !empty(x))
            .map(|(k, x)| {
                let block = x.get(0).filter(|y| flat && y.is_object() && !is_fn(y));
                (pascal_name(k), pascal(block.unwrap_or(x), flat))
            })
            .collect::<Map<_, _>>()
            .into(),
        _ => v.clone(),
    }
}
fn named(k: &str, table: &[(&str, &str)]) -> Option<String> {
    let hit = table.iter().find(|(a, _)| *a == k);
    hit.map(|(_, b)| b.to_string())
}

pub fn special(name: &str, v: &Value, p: &mut Value, src: &mut Src) {
    match name {
        "ddb" => ddb(v, p),
        "firehose" => firehose(p),
        "lbcond" => lbcond(v, p),
        "s3notif" => s3notif(v, p, src),
        "keyspaces" => keyspaces(v, p, src),
        "memory" => memory(v, p, src),
        "tg" => {
            // The provider sends the matcher as a gRPC code when the protocol version says so
            if v["protocol_version"] == "GRPC" && !p["Matcher"]["HttpCode"].is_null() {
                p["Matcher"] = json!({"GrpcCode": p["Matcher"]["HttpCode"]})
            }
        }
        "budget" => budget(v, p),
        "sg" => sg(v, p, src),
        "iotrule" => iotrule(v, p, src),
        "apigwstage" => apigwstage(v, p, src),
        "globaltable" => globaltable(v, p, src),
        "waf" => {
            for (i, r) in list(v, "rule").iter().enumerate() {
                let s = &r["statement"][0];
                if s.is_object() && p["Rules"][i].is_object() {
                    p["Rules"][i]["Statement"] = statement(s, false)
                }
            }
        }
        "mfas" => {
            let on = |k: &str, f: &str| !v[k][0].is_null() && (f.is_empty() || v[k][0][f] == true);
            let mut l = vec![];
            if on("software_token_mfa_configuration", "enabled") {
                l.push("SOFTWARE_TOKEN_MFA")
            }
            if on("email_mfa_configuration", "") {
                l.push("EMAIL_OTP")
            }
            if !l.is_empty() {
                if p.get("SmsConfiguration").is_some() {
                    l.insert(0, "SMS_MFA")
                }
                p["EnabledMfas"] = json!(l);
                src.insert("EnabledMfas".into(), "mfa_configuration".into());
            }
        }
        _ => {}
    }
}
fn ddb(v: &Value, p: &mut Value) {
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
fn firehose(p: &mut Value) {
    if p.get("DeliveryStreamType").is_none() {
        p["DeliveryStreamType"] = json!(if p.get("KinesisStreamSourceConfiguration").is_some() {
            "KinesisStreamAsSource"
        } else if p.get("MSKSourceConfiguration").is_some() {
            "MSKAsSource"
        } else {
            "DirectPut"
        })
    }
}
fn lbcond(v: &Value, p: &mut Value) {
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
                        let Some(x) = c.get(t).and_then(Value::as_array).filter(|x| !x.is_empty())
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
fn s3notif(v: &Value, p: &mut Value, src: &mut Src) {
    for (t, to, target, arn) in [
        ("queue", "QueueConfigurations", "Queue", "queue_arn"),
        ("topic", "TopicConfigurations", "Topic", "topic_arn"),
        (
            "lambda_function",
            "LambdaConfigurations",
            "Function",
            "lambda_function_arn",
        ),
    ] {
        let (mut l, mut at) = (vec![], vec![]);
        for (i, q) in list(&v["+notif"][0], t).iter().enumerate() {
            let rules: Vec<Value> = [("prefix", "filter_prefix"), ("suffix", "filter_suffix")]
                .into_iter()
                .filter(|(_, a)| has(q, a))
                .map(|(n, a)| json!({"Name": n, "Value": q[a]}))
                .collect();
            // One item for each event, as CloudFormation has it
            for e in list(q, "events") {
                let mut o = pick(q, &[(arn, target)]);
                o["Event"] = e.clone();
                if !rules.is_empty() {
                    o["Filter"] = json!({"S3Key": {"Rules": rules}})
                }
                l.push(o);
                at.push(format!("+notif[0].{t}[{i}]"));
            }
        }
        if !l.is_empty() {
            p["NotificationConfiguration"][to] = l.into();
            from(src, &format!("NotificationConfiguration.{to}"), at);
        }
    }
}
/// Keys and types of the columns are in separate blocks
fn keyspaces(v: &Value, p: &mut Value, src: &mut Src) {
    // The mode and the units are in one block here
    if let Some(mode) = p.get_mut("BillingMode").and_then(Value::as_object_mut)
        && mode.get("ProvisionedThroughput") == Some(&json!({}))
    {
        mode.remove("ProvisionedThroughput");
    }
    let s = &v["schema_definition"][0];
    if !s["column"].is_array() {
        return;
    }
    let columns = list(s, "column");
    let names = |k: &str| list(s, k).iter().map(|x| x["name"].clone());
    let (part, clus): (Vec<_>, Vec<_>) = (
        names("partition_key").collect(),
        names("clustering_key").collect(),
    );
    let col = |name: &Value| {
        let mut o = json!({"ColumnName": name});
        let c = columns.iter().find(|c| c["name"] == *name);
        if let Some(t) = c.map(|c| &c["type"]).filter(|t| !empty(t)) {
            o["ColumnType"] = t.clone()
        }
        o
    };
    let at = |k: &str, n: usize| {
        (0..n)
            .map(move |i| format!("schema_definition[0].{k}[{i}]"))
            .collect::<Vec<_>>()
    };
    if !part.is_empty() {
        p["PartitionKeyColumns"] = part.iter().map(col).collect();
        from(src, "PartitionKeyColumns", at("partition_key", part.len()));
    }
    if !clus.is_empty() {
        let l = list(s, "clustering_key").iter().map(|k| {
            let mut o = pick(k, &[("order_by", "OrderBy")]);
            o["Column"] = col(&k["name"]);
            o
        });
        p["ClusteringKeyColumns"] = l.collect();
        from(
            src,
            "ClusteringKeyColumns",
            at("clustering_key", clus.len()),
        );
    }
    // A name that comes twice is a key and a regular column at once
    let (mut seen, mut rest, mut from_) = (vec![], vec![], vec![]);
    for (i, c) in columns.iter().enumerate() {
        let n = &c["name"];
        if !(part.contains(n) || clus.contains(n)) || seen.contains(&n) {
            let mut o = pick(c, &[("type", "ColumnType")]);
            o["ColumnName"] = n.clone();
            rest.push(o);
            from_.push(format!("schema_definition[0].column[{i}]"));
        }
        seen.push(n);
    }
    if !rest.is_empty() {
        p["RegularColumns"] = rest.into();
        from(src, "RegularColumns", from_);
    }
}
/// The kind of a strategy is an attribute, and in CloudFormation the name of a block
fn memory(v: &Value, p: &mut Value, src: &mut Src) {
    let (mut l, mut at) = (vec![], vec![]);
    for (i, s) in list(v, "+strategy").iter().enumerate() {
        let Some(kind) = named(
            s["type"].as_str().unwrap_or(""),
            &[
                ("SEMANTIC", "SemanticMemoryStrategy"),
                ("SUMMARIZATION", "SummaryMemoryStrategy"),
                ("USER_PREFERENCE", "UserPreferenceMemoryStrategy"),
                ("EPISODIC", "EpisodicMemoryStrategy"),
                ("CUSTOM", "CustomMemoryStrategy"),
            ],
        ) else {
            continue;
        };
        let mut o = pick(
            s,
            &[
                ("name", "Name"),
                ("description", "Description"),
                ("namespaces", "Namespaces"),
            ],
        );
        let schema = list(&s["memory_record_schema"][0], "metadata_schema");
        if !schema.is_empty() {
            let l: Value = schema.iter().map(|m| pascal(m, true)).collect();
            o["MemoryRecordSchema"] = json!({"MetadataSchema": l});
        }
        let conf = &s["configuration"][0];
        if let Some(over) = named(
            conf["type"].as_str().unwrap_or(""),
            &[
                ("SEMANTIC_OVERRIDE", "SemanticOverride"),
                ("SUMMARY_OVERRIDE", "SummaryOverride"),
                ("USER_PREFERENCE_OVERRIDE", "UserPreferenceOverride"),
                ("EPISODIC_OVERRIDE", "EpisodicOverride"),
                ("SELF_MANAGED", "SelfManagedConfiguration"),
            ],
        ) {
            let mut x = json!({});
            for (t, c) in [
                ("extraction", "Extraction"),
                ("consolidation", "Consolidation"),
            ] {
                if conf[t][0].is_object() {
                    x[c] = pascal(&conf[t][0], true)
                }
            }
            o["Configuration"] = json!({over: x});
        }
        l.push(json!({kind: o}));
        at.push(format!("+strategy[{i}]"));
    }
    if !l.is_empty() {
        p["MemoryStrategies"] = l.into();
        from(src, "MemoryStrategies", at);
    }
}
fn budget(v: &Value, p: &mut Value) {
    for (i, n) in list(v, "notification").iter().enumerate() {
        let subs: Vec<Value> = [
            ("subscriber_email_addresses", "EMAIL"),
            ("subscriber_sns_topic_arns", "SNS"),
        ]
        .into_iter()
        .flat_map(|(t, k)| {
            let l = list(n, t).iter();
            l.map(move |a| json!({"SubscriptionType": k, "Address": a}))
        })
        .collect();
        if !subs.is_empty() && p["NotificationsWithSubscribers"][i].is_object() {
            p["NotificationsWithSubscribers"][i]["Subscribers"] = subs.into()
        }
    }
}
/// One rule for each source, as the provider sends them
fn sg(v: &Value, p: &mut Value, src: &mut Src) {
    for (t, to, dir) in [
        ("ingress", "SecurityGroupIngress", "Source"),
        ("egress", "SecurityGroupEgress", "Destination"),
    ] {
        let (mut l, mut at) = (vec![], vec![]);
        for (i, r) in list(v, t).iter().enumerate() {
            let mut base = pick(
                r,
                &[
                    ("protocol", "IpProtocol"),
                    ("from_port", "FromPort"),
                    ("to_port", "ToPort"),
                    ("description", "Description"),
                ],
            );
            if base["IpProtocol"] == "-1" {
                let b = base.as_object_mut().unwrap();
                b.remove("FromPort");
                b.remove("ToPort");
            }
            for (a, b) in [
                ("cidr_blocks", "CidrIp".to_string()),
                ("ipv6_cidr_blocks", "CidrIpv6".into()),
                ("prefix_list_ids", format!("{dir}PrefixListId")),
                ("security_groups", format!("{dir}SecurityGroupId")),
            ] {
                for x in list(r, a) {
                    let mut o = base.clone();
                    o[&b] = x.clone();
                    l.push(o);
                    at.push(format!("{t}[{i}]"));
                }
            }
        }
        from(src, to, at);
        if l.is_empty() {
            p.as_object_mut().unwrap().remove(to);
        } else {
            p[to] = l.into();
        }
    }
}
pub const ACTIONS: [(&str, &str); 19] = [
    ("cloudwatch_alarm", "CloudwatchAlarm"),
    ("cloudwatch_logs", "CloudwatchLogs"),
    ("cloudwatch_metric", "CloudwatchMetric"),
    ("dynamodb", "DynamoDB"),
    ("dynamodbv2", "DynamoDBv2"),
    ("elasticsearch", "Elasticsearch"),
    ("firehose", "Firehose"),
    ("http", "Http"),
    ("iot_analytics", "IotAnalytics"),
    ("iot_events", "IotEvents"),
    ("kafka", "Kafka"),
    ("kinesis", "Kinesis"),
    ("lambda", "Lambda"),
    ("republish", "Republish"),
    ("s3", "S3"),
    ("sns", "Sns"),
    ("sqs", "Sqs"),
    ("step_functions", "StepFunctions"),
    ("timestream", "Timestream"),
];
/// The kind of an action is the name of its block
fn iotrule(v: &Value, p: &mut Value, src: &mut Src) {
    let of = |x: &Value| -> Vec<(Value, String)> {
        let kinds = ACTIONS.iter().flat_map(|(t, c)| {
            let l = list(x, t).iter().enumerate();
            l.filter(|(_, a)| a.is_object())
                .map(|(i, a)| (json!({*c: pascal(a, false)}), format!("{t}[{i}]")))
                .collect::<Vec<_>>()
        });
        kinds.collect()
    };
    let (l, at): (Vec<_>, Vec<_>) = of(v).into_iter().unzip();
    if !l.is_empty() {
        p["TopicRulePayload"]["Actions"] = l.into();
        from(src, "TopicRulePayload.Actions", at);
    }
    if let Some((e, t)) = of(&v["error_action"][0]).into_iter().next() {
        p["TopicRulePayload"]["ErrorAction"] = e;
        src.insert(
            "TopicRulePayload.ErrorAction".into(),
            format!("error_action[0].{t}"),
        );
    }
}
/// The path and the method are one text
fn apigwstage(v: &Value, p: &mut Value, src: &mut Src) {
    let (mut l, mut at) = (vec![], vec![]);
    for (i, s) in list(v, "+set").iter().enumerate() {
        let Some((path, method)) = s["method_path"].as_str().and_then(|m| m.rsplit_once('/'))
        else {
            continue;
        };
        let mut o = pick(
            &s["settings"][0],
            &[
                ("cache_data_encrypted", "CacheDataEncrypted"),
                ("cache_ttl_in_seconds", "CacheTtlInSeconds"),
                ("caching_enabled", "CachingEnabled"),
                ("data_trace_enabled", "DataTraceEnabled"),
                ("logging_level", "LoggingLevel"),
                ("metrics_enabled", "MetricsEnabled"),
                ("throttling_burst_limit", "ThrottlingBurstLimit"),
                ("throttling_rate_limit", "ThrottlingRateLimit"),
            ],
        );
        o["ResourcePath"] = json!(format!("/{path}"));
        o["HttpMethod"] = json!(method);
        l.push(o);
        at.push(format!("+set[{i}]"));
    }
    if !l.is_empty() {
        p["MethodSettings"] = l.into();
        from(src, "MethodSettings", at);
    }
}
/// The Region of the table itself is one of the replicas in CloudFormation, and only the others are in Terraform
fn globaltable(v: &Value, p: &mut Value, src: &mut Src) {
    let key = |k: &Value| json!({"KMSMasterKeyId": k});
    let mut own = json!({"Region": {"Ref": "AWS::Region"}});
    let sse = &v["server_side_encryption"][0];
    if has(sse, "kms_key_arn") {
        own["SSESpecification"] = key(&sse["kms_key_arn"])
    }
    let l: Vec<&Value> = list(v, "replica")
        .iter()
        .filter(|r| r.is_object())
        .collect();
    let others = l.iter().map(|r| {
        let mut o = pick(r, &[("region_name", "Region")]);
        if has(r, "kms_key_arn") {
            o["SSESpecification"] = key(&r["kms_key_arn"])
        }
        o
    });
    p["Replicas"] = std::iter::once(own).chain(others).collect();
    let at = (0..l.len()).map(|i| format!("replica[{i}]"));
    from(
        src,
        "Replicas",
        std::iter::once("replica[0]".into()).chain(at),
    );
    if let Some(r) = l.iter().find(|r| has(r, "consistency_mode")) {
        p["MultiRegionConsistency"] = r["consistency_mode"].clone();
        src.insert(
            "MultiRegionConsistency".into(),
            "replica[].consistency_mode".into(),
        );
    }
    let l = list(v, "local_secondary_index");
    if !l.is_empty() {
        let l = l.iter().map(|x| json!({"IndexName": x["name"]}));
        p["LocalSecondaryIndexes"] = l.collect();
        src.insert(
            "LocalSecondaryIndexes".into(),
            "local_secondary_index[]".into(),
        );
    }
}
/// The value of a statement block of WAF, or of anything inside it. A statement holds others, to any depth
fn statement(v: &Value, group: bool) -> Value {
    const LISTS: [(&str, &str); 8] = [
        ("text_transformation", "TextTransformations"),
        (
            "pre_parse_text_transformation",
            "PreParseTextTransformations",
        ),
        ("custom_key", "CustomKeys"),
        ("rule_action_override", "RuleActionOverrides"),
        ("insert_header", "InsertHeaders"),
        ("response_header", "ResponseHeaders"),
        ("managed_rule_group_configs", "ManagedRuleGroupConfigs"),
        (
            "exempt_uri_regular_expression",
            "ExemptUriRegularExpressions",
        ),
    ];
    const NAMES: [(&str, &str); 13] = [
        ("ip_set_reference_statement", "IPSetReferenceStatement"),
        ("ip_set_forwarded_ip_config", "IPSetForwardedIPConfig"),
        ("forwarded_ip_config", "ForwardedIPConfig"),
        ("forwarded_ip", "ForwardedIP"),
        ("http_method", "HTTPMethod"),
        ("ip", "IP"),
        ("asn", "ASN"),
        ("ja3_fingerprint", "JA3Fingerprint"),
        ("ja4_fingerprint", "JA4Fingerprint"),
        (
            "aws_managed_rules_acfp_rule_set",
            "AWSManagedRulesACFPRuleSet",
        ),
        (
            "aws_managed_rules_atp_rule_set",
            "AWSManagedRulesATPRuleSet",
        ),
        (
            "aws_managed_rules_bot_control_rule_set",
            "AWSManagedRulesBotControlRuleSet",
        ),
        (
            "aws_managed_rules_anti_ddos_rule_set",
            "AWSManagedRulesAntiDDoSRuleSet",
        ),
    ];
    let mut o = Map::new();
    for (k, x) in v.as_object().into_iter().flatten() {
        if empty(x) || *x == json!(false) {
            continue;
        }
        let name = || named(k, &NAMES).unwrap_or_else(|| pascal_name(k));
        let blocks = list(v, k);
        if !blocks.first().is_some_and(|b| b.is_object() && !is_fn(b)) {
            o.insert(name(), x.clone());
            continue;
        }
        let inner = |y: &Value| {
            if y.is_object() {
                statement(y, k == "and_statement" || k == "or_statement")
            } else {
                y.clone()
            }
        };
        if k == "statement" && group {
            o.insert("Statements".into(), blocks.iter().map(inner).collect());
        } else if let Some(n) = named(k, &LISTS) {
            o.insert(n, blocks.iter().map(inner).collect());
        } else {
            o.insert(name(), inner(&blocks[0]));
        }
    }
    o.into()
}
