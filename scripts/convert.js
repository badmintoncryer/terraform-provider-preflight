// Converts between Terraform values and CloudFormation properties, following the mapping.
// toCfn does the same as src/convert.rs. toTf exists for gate.js
const { cloudformation } = require('./inputs.js');
const segs = (p) =>
  p.split('.').map((s) => {
    const m = s.match(/^(.*?)(?:\[(\d*)\])?$/);
    return { n: m[1], l: m[2] === '', one: !!m[2], at: Number(m[2] || 0) };
  });
const isObj = (v) => v && typeof v === 'object' && !Array.isArray(v);
const isFn = (v) => isObj(v) && Object.keys(v).length === 1 && /^(Ref|Fn::.*)$/.test(Object.keys(v)[0]);
const empty = (v) =>
  v === null || v === undefined || v === '' || (Array.isArray(v) && !v.length) || (isObj(v) && !Object.keys(v).length);
function* walk(v, ss, idx = [], keepEmpty = false) {
  if (!ss.length) {
    if (keepEmpty || !empty(v)) yield [idx, v];
    return;
  }
  if (!isObj(v) || isFn(v)) return;
  const [s, ...r] = ss;
  let x = v[s.n];
  if (x === null || x === undefined) return;
  if (s.l) {
    if (!Array.isArray(x)) {
      return;
    }
    for (let i = 0; i < x.length; i++) yield* walk(x[i], r, [...idx, i], keepEmpty);
  } else if (s.one) {
    if (Array.isArray(x)) x = x[s.at];
    if (x !== undefined && x !== null) yield* walk(x, r, idx, keepEmpty);
  } else yield* walk(x, r, idx, keepEmpty);
}
function set(o, ss, idx, val) {
  let c = o,
    k = 0;
  for (let i = 0; i < ss.length; i++) {
    const s = ss[i],
      last = i === ss.length - 1;
    if (last && !s.l && !s.one) {
      c[s.n] = val;
      return;
    }
    if (s.l || s.one) {
      c[s.n] = c[s.n] || [];
      const j = s.one ? s.at : idx[k++];
      if (last) {
        c[s.n][j] = val;
        return;
      }
      c[s.n][j] = c[s.n][j] || {};
      c = c[s.n][j];
    } else {
      c[s.n] = c[s.n] || {};
      c = c[s.n];
    }
  }
}
function typeAt(ct, p) {
  let t = { k: 'obj', props: cloudformation()[ct].props };
  for (const s of segs(p)) {
    if (!t || !t.props) return null;
    t = t.props[s.n];
    if (s.l && t && t.k === 'list') t = t.el;
  }
  return t;
}
const up = (s) => s[0].toUpperCase() + s.slice(1),
  low = (s) => s[0].toLowerCase() + s.slice(1);
// Changes the keys inside a JSON string to PascalCase / camelCase, as the CloudFormation type wants them
function recase(v, t, dir) {
  if (!t || isFn(v)) return v;
  if (t.k === 'list' && Array.isArray(v)) return v.map((x) => recase(x, t.el, dir));
  if (t.k === 'obj' && isObj(v)) {
    const o = {};
    const by = {};
    for (const k of Object.keys(t.props || {})) by[k.toLowerCase()] = k;
    for (const k in v) {
      const c = by[k.toLowerCase()];
      o[dir > 0 ? c || up(k) : low(k)] = recase(v[k], c && t.props[c], dir);
    }
    return o;
  }
  return v;
}

const pascalName = (k) => k.split('_').map(up).join('');
const snakeName = (k) => k.replace(/([a-z])(?=[A-Z])/g, '$1_').toLowerCase();
/** snake_case keys to PascalCase, at every level. With flat, a block that occurs once becomes the object itself */
const pascal = (v, flat) => {
  if (Array.isArray(v)) return v.map((x) => pascal(x, flat));
  if (!isObj(v) || isFn(v)) return v;
  return Object.fromEntries(
    Object.entries(v).flatMap(([k, x]) => {
      if (empty(x)) return [];
      const one = flat && Array.isArray(x) && isObj(x[0]) && !isFn(x[0]);
      return [[pascalName(k), pascal(one ? x[0] : x, flat)]];
    }),
  );
};
const snake = (v, flat) => {
  if (Array.isArray(v)) return v.map((x) => snake(x, flat));
  if (!isObj(v) || isFn(v)) return v;
  return Object.fromEntries(
    Object.entries(v).map(([k, x]) => [snakeName(k), flat && isObj(x) && !isFn(x) ? [snake(x, flat)] : snake(x, flat)]),
  );
};
const NOTIFICATIONS = [
  ['queue', 'QueueConfigurations', 'Queue', 'queue_arn'],
  ['topic', 'TopicConfigurations', 'Topic', 'topic_arn'],
  ['lambda_function', 'LambdaConfigurations', 'Function', 'lambda_function_arn'],
];
const STRATEGIES = {
  SEMANTIC: 'SemanticMemoryStrategy',
  SUMMARIZATION: 'SummaryMemoryStrategy',
  USER_PREFERENCE: 'UserPreferenceMemoryStrategy',
  EPISODIC: 'EpisodicMemoryStrategy',
  CUSTOM: 'CustomMemoryStrategy',
};
const OVERRIDES = {
  SEMANTIC_OVERRIDE: 'SemanticOverride',
  SUMMARY_OVERRIDE: 'SummaryOverride',
  USER_PREFERENCE_OVERRIDE: 'UserPreferenceOverride',
  EPISODIC_OVERRIDE: 'EpisodicOverride',
  SELF_MANAGED: 'SelfManagedConfiguration',
};
const ACTIONS = {
  cloudwatch_alarm: 'CloudwatchAlarm',
  cloudwatch_logs: 'CloudwatchLogs',
  cloudwatch_metric: 'CloudwatchMetric',
  dynamodb: 'DynamoDB',
  dynamodbv2: 'DynamoDBv2',
  elasticsearch: 'Elasticsearch',
  firehose: 'Firehose',
  http: 'Http',
  iot_analytics: 'IotAnalytics',
  iot_events: 'IotEvents',
  kafka: 'Kafka',
  kinesis: 'Kinesis',
  lambda: 'Lambda',
  republish: 'Republish',
  s3: 'S3',
  sns: 'Sns',
  sqs: 'Sqs',
  step_functions: 'StepFunctions',
  timestream: 'Timestream',
};
const SETTINGS = [
  ['cache_data_encrypted', 'CacheDataEncrypted'],
  ['cache_ttl_in_seconds', 'CacheTtlInSeconds'],
  ['caching_enabled', 'CachingEnabled'],
  ['data_trace_enabled', 'DataTraceEnabled'],
  ['logging_level', 'LoggingLevel'],
  ['metrics_enabled', 'MetricsEnabled'],
  ['throttling_burst_limit', 'ThrottlingBurstLimit'],
  ['throttling_rate_limit', 'ThrottlingRateLimit'],
];

const WAF_LISTS = {
  text_transformation: 'TextTransformations',
  pre_parse_text_transformation: 'PreParseTextTransformations',
  custom_key: 'CustomKeys',
  rule_action_override: 'RuleActionOverrides',
  insert_header: 'InsertHeaders',
  response_header: 'ResponseHeaders',
  managed_rule_group_configs: 'ManagedRuleGroupConfigs',
  exempt_uri_regular_expression: 'ExemptUriRegularExpressions',
};
const WAF_NAMES = {
  ip_set_reference_statement: 'IPSetReferenceStatement',
  ip_set_forwarded_ip_config: 'IPSetForwardedIPConfig',
  forwarded_ip_config: 'ForwardedIPConfig',
  forwarded_ip: 'ForwardedIP',
  http_method: 'HTTPMethod',
  ip: 'IP',
  asn: 'ASN',
  ja3_fingerprint: 'JA3Fingerprint',
  ja4_fingerprint: 'JA4Fingerprint',
  aws_managed_rules_acfp_rule_set: 'AWSManagedRulesACFPRuleSet',
  aws_managed_rules_atp_rule_set: 'AWSManagedRulesATPRuleSet',
  aws_managed_rules_bot_control_rule_set: 'AWSManagedRulesBotControlRuleSet',
  aws_managed_rules_anti_ddos_rule_set: 'AWSManagedRulesAntiDDoSRuleSet',
};
/** The value of a statement block of WAF, or of anything inside it */
function statement(v, group = false) {
  const o = {};
  for (const [k, x] of Object.entries(v)) {
    if (empty(x) || x === false) continue;
    if (!Array.isArray(x) || !isObj(x[0]) || isFn(x[0])) {
      o[WAF_NAMES[k] ?? pascalName(k)] = x;
      continue;
    }
    const inner = (y) => (isObj(y) ? statement(y, k === 'and_statement' || k === 'or_statement') : y);
    if (k === 'statement' && group) o.Statements = x.map(inner);
    else if (WAF_LISTS[k]) o[WAF_LISTS[k]] = x.map(inner);
    else o[WAF_NAMES[k] ?? pascalName(k)] = inner(x[0]);
  }
  return o;
}
function statementBack(v) {
  const lists = Object.fromEntries(Object.entries(WAF_LISTS).map(([a, b]) => [b, a]));
  const names = Object.fromEntries(Object.entries(WAF_NAMES).map(([a, b]) => [b, a]));
  return Object.fromEntries(
    Object.entries(v).map(([k, x]) => {
      const n = k === 'Statements' ? 'statement' : (lists[k] ?? names[k] ?? snakeName(k));
      if (Array.isArray(x)) return [n, x.map((y) => (isObj(y) && !isFn(y) ? statementBack(y) : y))];
      return [n, isObj(x) && !isFn(x) ? [statementBack(x)] : x];
    }),
  );
}

// Small functions only for the shapes that cannot be written one to one
const F = {
  ddb: {
    c(v, p) {
      const ks = (o) =>
        [
          ['hash_key', 'HASH'],
          ['range_key', 'RANGE'],
        ]
          .filter(([k]) => o[k] !== undefined && o[k] !== null && o[k] !== '')
          .map(([k, t]) => ({ AttributeName: o[k], KeyType: t }));
      if (v.hash_key) p.KeySchema = ks(v);
      for (const [a, b] of [
        ['global_secondary_index', 'GlobalSecondaryIndexes'],
        ['local_secondary_index', 'LocalSecondaryIndexes'],
      ])
        if ((v[a] || []).length)
          p[b] = v[a].map((g, i) => {
            const o = {
              ...((p[b] || [])[i] || {}),
              IndexName: g.name,
              KeySchema:
                g.key_schema && g.key_schema.length
                  ? g.key_schema.map((k) => ({ AttributeName: k.attribute_name, KeyType: k.key_type }))
                  : ks(a[0] === 'l' ? { hash_key: v.hash_key, range_key: g.range_key } : g),
              Projection: {
                ProjectionType: g.projection_type,
                ...(g.non_key_attributes && g.non_key_attributes.length
                  ? { NonKeyAttributes: g.non_key_attributes }
                  : {}),
              },
            };
            if (g.read_capacity || g.write_capacity)
              o.ProvisionedThroughput = { ReadCapacityUnits: g.read_capacity, WriteCapacityUnits: g.write_capacity };
            return o;
          });
    },
    t(p, o) {
      const k = (l, t) => (Array.isArray(l) ? l : []).find((x) => x.KeyType === t)?.AttributeName;
      o.hash_key = k(p.KeySchema, 'HASH');
      o.range_key = k(p.KeySchema, 'RANGE');
      for (const [a, b] of [
        ['global_secondary_index', 'GlobalSecondaryIndexes'],
        ['local_secondary_index', 'LocalSecondaryIndexes'],
      ])
        if (Array.isArray(p[b]))
          o[a] = p[b].map((g) => ({
            name: g.IndexName,
            key_schema: (g.KeySchema || []).map((x) => ({ attribute_name: x.AttributeName, key_type: x.KeyType })),
            projection_type: g.Projection?.ProjectionType,
            non_key_attributes: g.Projection?.NonKeyAttributes,
            read_capacity: g.ProvisionedThroughput?.ReadCapacityUnits,
            write_capacity: g.ProvisionedThroughput?.WriteCapacityUnits,
          }));
    },
  },
  firehose: {
    c(v, p) {
      p.DeliveryStreamType ??= p.KinesisStreamSourceConfiguration
        ? 'KinesisStreamAsSource'
        : p.MSKSourceConfiguration
          ? 'MSKAsSource'
          : 'DirectPut';
    },
    t() {},
  },
  lbcond: {
    c(v, p) {
      const D = {
        host_header: ['host-header', 'HostHeaderConfig'],
        path_pattern: ['path-pattern', 'PathPatternConfig'],
        http_request_method: ['http-request-method', 'HttpRequestMethodConfig'],
        source_ip: ['source-ip', 'SourceIpConfig'],
        http_header: ['http-header', 'HttpHeaderConfig'],
        query_string: ['query-string', 'QueryStringConfig'],
      };
      if ((v.condition || []).length)
        p.Conditions = v.condition.map((c) => {
          for (const k in D) {
            const x = c[k];
            if (!x || !x.length) continue;
            if (k === 'query_string')
              return {
                Field: D[k][0],
                [D[k][1]]: { Values: x.map((q) => ({ ...(q.key ? { Key: q.key } : {}), Value: q.value })) },
              };
            const y = x[0],
              o = {};
            if (y.values && y.values.length) o.Values = y.values;
            if (y.regex_values && y.regex_values.length) o.RegexValues = y.regex_values;
            if (y.http_header_name) o.HttpHeaderName = y.http_header_name;
            return { Field: D[k][0], [D[k][1]]: o };
          }
          return {};
        });
    },
    t(p, o) {
      const D = {
        'host-header': ['host_header', 'HostHeaderConfig'],
        'path-pattern': ['path_pattern', 'PathPatternConfig'],
        'http-request-method': ['http_request_method', 'HttpRequestMethodConfig'],
        'source-ip': ['source_ip', 'SourceIpConfig'],
        'http-header': ['http_header', 'HttpHeaderConfig'],
        'query-string': ['query_string', 'QueryStringConfig'],
      };
      if (Array.isArray(p.Conditions))
        o.condition = p.Conditions.map((c) => {
          const d = D[c.Field];
          if (!d) return {};
          const x = c[d[1]] || { Values: c.Values, RegexValues: c.RegexValues };
          if (d[0] === 'query_string')
            return {
              query_string: (Array.isArray(x.Values) ? x.Values : []).map((q) => ({ key: q.Key, value: q.Value })),
            };
          return { [d[0]]: [{ values: x.Values, regex_values: x.RegexValues, http_header_name: x.HttpHeaderName }] };
        });
    },
  },
  // One item for each event, as CloudFormation has it
  s3notif: {
    c(v, p) {
      const n = v['+notif']?.[0];
      for (const [t, list, to, arn] of NOTIFICATIONS) {
        const l = (n?.[t] || []).flatMap((q) => {
          const Rules = [
            ['prefix', q.filter_prefix],
            ['suffix', q.filter_suffix],
          ].flatMap(([Name, Value]) => (empty(Value) ? [] : [{ Name, Value }]));
          return (Array.isArray(q.events) ? q.events : []).map((Event) => ({
            Event,
            ...(empty(q[arn]) ? {} : { [to]: q[arn] }),
            ...(Rules.length ? { Filter: { S3Key: { Rules } } } : {}),
          }));
        });
        if (l.length) (p.NotificationConfiguration ??= {})[list] = l;
      }
    },
    t(p, o) {
      for (const [t, list, to, arn] of NOTIFICATIONS) {
        const l = p.NotificationConfiguration?.[list];
        if (!Array.isArray(l)) continue;
        const f = (q, n) => q.Filter?.S3Key?.Rules?.find((r) => r.Name === n)?.Value;
        ((o['+notif'] ??= [{}])[0] ??= {})[t] = l.map((q) => ({
          [arn]: q[to],
          events: [q.Event],
          filter_prefix: f(q, 'prefix'),
          filter_suffix: f(q, 'suffix'),
        }));
      }
    },
  },
  // Keys and types of the columns are in separate blocks
  keyspaces: {
    c(v, p) {
      // The mode and the units are in one block here
      const mode = p.BillingMode;
      if (mode?.ProvisionedThroughput && !Object.keys(mode.ProvisionedThroughput).length)
        delete mode.ProvisionedThroughput;
      const s = v.schema_definition?.[0];
      if (!Array.isArray(s?.column)) return;
      const names = (l) => (l || []).map((x) => x.name);
      const [part, clus] = [names(s.partition_key), names(s.clustering_key)];
      const col = (name) => {
        const c = s.column.find((x) => x.name === name);
        return { ColumnName: name, ...(c && !empty(c.type) ? { ColumnType: c.type } : {}) };
      };
      if (part.length) p.PartitionKeyColumns = part.map(col);
      if (clus.length)
        p.ClusteringKeyColumns = s.clustering_key.map((k) => ({
          Column: col(k.name),
          ...(empty(k.order_by) ? {} : { OrderBy: k.order_by }),
        }));
      // A name that comes twice is a key and a regular column at once
      const seen = [];
      const rest = s.column.filter(({ name }) => {
        const key = (part.includes(name) || clus.includes(name)) && !seen.includes(name);
        seen.push(name);
        return !key;
      });
      if (rest.length)
        p.RegularColumns = rest.map((c) => ({ ColumnName: c.name, ...(empty(c.type) ? {} : { ColumnType: c.type }) }));
    },
    t(p, o) {
      const l = (x) => (Array.isArray(x) ? x : []);
      const col = (c) => ({ name: c.ColumnName, type: c.ColumnType });
      o.schema_definition = [
        {
          column: [
            ...l(p.PartitionKeyColumns).map(col),
            ...l(p.ClusteringKeyColumns).map((c) => col(c.Column || {})),
            ...l(p.RegularColumns).map(col),
          ],
          partition_key: l(p.PartitionKeyColumns).map((c) => ({ name: c.ColumnName })),
          clustering_key: l(p.ClusteringKeyColumns).map((c) => ({ name: c.Column?.ColumnName, order_by: c.OrderBy })),
        },
      ];
    },
  },
  // The kind of a strategy is an attribute, and in CloudFormation the name of a block
  memory: {
    c(v, p) {
      const l = (v['+strategy'] || []).flatMap((s) => {
        const kind = STRATEGIES[s.type];
        if (!kind) return [];
        const o = {};
        for (const [t, c] of [
          ['name', 'Name'],
          ['description', 'Description'],
          ['namespaces', 'Namespaces'],
        ])
          if (!empty(s[t])) o[c] = s[t];
        const schema = (s.memory_record_schema?.[0]?.metadata_schema || []).map((m) => pascal(m, true));
        if (schema.length) o.MemoryRecordSchema = { MetadataSchema: schema };
        const conf = s.configuration?.[0];
        const over = OVERRIDES[conf?.type];
        if (over) {
          const x = {};
          for (const [t, c] of [
            ['extraction', 'Extraction'],
            ['consolidation', 'Consolidation'],
          ])
            if (conf[t]?.[0]) x[c] = pascal(conf[t][0], true);
          o.Configuration = { [over]: x };
        }
        return [{ [kind]: o }];
      });
      if (l.length) p.MemoryStrategies = l;
    },
    t(p, o) {
      const back = (m, x) => Object.keys(m).find((k) => m[k] === x);
      if (!Array.isArray(p.MemoryStrategies)) return;
      o['+strategy'] = p.MemoryStrategies.map((s) => {
        const [k, x] = Object.entries(s)[0] ?? [];
        const [ck, conf] = Object.entries(x?.Configuration ?? {})[0] ?? [];
        return {
          type: back(STRATEGIES, k),
          name: x?.Name,
          description: x?.Description,
          namespaces: x?.Namespaces,
          memory_record_schema: x?.MemoryRecordSchema && [
            { metadata_schema: snake(x.MemoryRecordSchema.MetadataSchema || [], true) },
          ],
          configuration: conf && [
            {
              type: back(OVERRIDES, ck),
              extraction: conf.Extraction && [snake(conf.Extraction, true)],
              consolidation: conf.Consolidation && [snake(conf.Consolidation, true)],
            },
          ],
        };
      });
    },
  },
  // A statement holds others, to any depth
  waf: {
    c(v, p) {
      (Array.isArray(v.rule) ? v.rule : []).forEach((r, i) => {
        const s = r?.statement?.[0];
        if (isObj(s) && isObj(p.Rules?.[i])) p.Rules[i].Statement = statement(s);
      });
    },
    t(p, o) {
      (Array.isArray(p.Rules) ? p.Rules : []).forEach((r, i) => {
        if (isObj(r?.Statement)) ((o.rule ??= [])[i] ??= {}).statement = [statementBack(r.Statement)];
      });
    },
  },
  // CloudFormation lists the factors, and each is a block here
  mfas: {
    c(v, p) {
      const l = [
        ...(v.software_token_mfa_configuration?.[0]?.enabled === true ? ['SOFTWARE_TOKEN_MFA'] : []),
        ...(v.email_mfa_configuration?.[0] ? ['EMAIL_OTP'] : []),
      ];
      if (l.length) p.EnabledMfas = [...(p.SmsConfiguration ? ['SMS_MFA'] : []), ...l];
    },
    t(p, o) {
      const l = Array.isArray(p.EnabledMfas) ? p.EnabledMfas : [];
      if (l.includes('SOFTWARE_TOKEN_MFA')) o.software_token_mfa_configuration = [{ enabled: true }];
      if (l.includes('EMAIL_OTP')) o.email_mfa_configuration ??= [{}];
    },
  },
  // The provider sends the matcher as a gRPC code when the protocol version says so
  tg: {
    c(v, p) {
      if (v.protocol_version === 'GRPC' && p.Matcher?.HttpCode !== undefined)
        p.Matcher = { GrpcCode: p.Matcher.HttpCode };
    },
    t(p, o) {
      if (p.Matcher?.GrpcCode !== undefined && p.ProtocolVersion === 'GRPC')
        ((o.health_check ??= [{}])[0] ??= {}).matcher = p.Matcher.GrpcCode;
    },
  },
  budget: {
    c(v, p) {
      (v.notification || []).forEach((n, i) => {
        const subs = [
          ['subscriber_email_addresses', 'EMAIL'],
          ['subscriber_sns_topic_arns', 'SNS'],
        ].flatMap(([t, SubscriptionType]) =>
          (Array.isArray(n[t]) ? n[t] : []).map((Address) => ({ SubscriptionType, Address })),
        );
        if (subs.length && p.NotificationsWithSubscribers?.[i]) p.NotificationsWithSubscribers[i].Subscribers = subs;
      });
    },
    t(p, o) {
      (Array.isArray(p.NotificationsWithSubscribers) ? p.NotificationsWithSubscribers : []).forEach((n, i) => {
        const of = (t) =>
          (Array.isArray(n.Subscribers) ? n.Subscribers : [])
            .filter((s) => s.SubscriptionType === t)
            .map((s) => s.Address);
        const x = ((o.notification ??= [])[i] ??= {});
        x.subscriber_email_addresses = of('EMAIL');
        x.subscriber_sns_topic_arns = of('SNS');
      });
    },
  },
  // One rule for each source, as the provider sends them
  sg: {
    c(v, p) {
      for (const [t, list, dir] of [
        ['ingress', 'SecurityGroupIngress', 'Source'],
        ['egress', 'SecurityGroupEgress', 'Destination'],
      ]) {
        const l = (Array.isArray(v[t]) ? v[t] : []).flatMap((r) => {
          const base = {};
          for (const [a, b] of [
            ['protocol', 'IpProtocol'],
            ['from_port', 'FromPort'],
            ['to_port', 'ToPort'],
            ['description', 'Description'],
          ])
            if (!empty(r[a])) base[b] = r[a];
          if (base.IpProtocol === '-1') {
            delete base.FromPort;
            delete base.ToPort;
          }
          const each = [
            ['cidr_blocks', 'CidrIp'],
            ['ipv6_cidr_blocks', 'CidrIpv6'],
            ['prefix_list_ids', `${dir}PrefixListId`],
            ['security_groups', `${dir}SecurityGroupId`],
          ].flatMap(([a, b]) => (Array.isArray(r[a]) ? r[a] : []).map((x) => ({ ...base, [b]: x })));
          return each;
        });
        if (l.length) p[list] = l;
        else delete p[list];
      }
    },
    t(p, o) {
      for (const [t, list, dir] of [
        ['ingress', 'SecurityGroupIngress', 'Source'],
        ['egress', 'SecurityGroupEgress', 'Destination'],
      ])
        if (Array.isArray(p[list]))
          o[t] = p[list].map((r) => ({
            protocol: r.IpProtocol,
            from_port: r.FromPort,
            to_port: r.ToPort,
            description: r.Description,
            cidr_blocks: r.CidrIp === undefined ? [] : [r.CidrIp],
            ipv6_cidr_blocks: r.CidrIpv6 === undefined ? [] : [r.CidrIpv6],
            prefix_list_ids: r[`${dir}PrefixListId`] === undefined ? [] : [r[`${dir}PrefixListId`]],
            security_groups: r[`${dir}SecurityGroupId`] === undefined ? [] : [r[`${dir}SecurityGroupId`]],
          }));
    },
  },
  // The kind of an action is the name of its block
  iotrule: {
    c(v, p) {
      const of = (x) =>
        Object.entries(ACTIONS).flatMap(([t, c]) =>
          (Array.isArray(x?.[t]) ? x[t] : []).filter(isObj).map((a) => ({ [c]: pascal(a) })),
        );
      const l = of(v);
      if (l.length) (p.TopicRulePayload ??= {}).Actions = l;
      const [e] = of(v.error_action?.[0]);
      if (e) (p.TopicRulePayload ??= {}).ErrorAction = e;
    },
    t(p, o) {
      const put = (to, a) => {
        const [c, x] = Object.entries(a ?? {})[0] ?? [];
        const t = Object.keys(ACTIONS).find((k) => ACTIONS[k] === c);
        if (t && isObj(x)) (to[t] ??= []).push(snake(x));
      };
      const l = p.TopicRulePayload?.Actions;
      for (const a of Array.isArray(l) ? l : []) put(o, a);
      if (p.TopicRulePayload?.ErrorAction) put((o.error_action = [{}])[0], p.TopicRulePayload.ErrorAction);
    },
  },
  // The path and the method are one text
  apigwstage: {
    c(v, p) {
      const l = (v['+set'] || []).flatMap((s) => {
        if (typeof s.method_path !== 'string' || !s.method_path.includes('/')) return [];
        const i = s.method_path.lastIndexOf('/');
        const o = { ResourcePath: `/${s.method_path.slice(0, i)}`, HttpMethod: s.method_path.slice(i + 1) };
        const x = s.settings?.[0] || {};
        for (const [a, b] of SETTINGS) if (!empty(x[a])) o[b] = x[a];
        return [o];
      });
      if (l.length) p.MethodSettings = l;
    },
    t(p, o) {
      if (Array.isArray(p.MethodSettings))
        o['+set'] = p.MethodSettings.map((s) => ({
          method_path: `${String(s.ResourcePath).replace(/^\//, '')}/${s.HttpMethod}`,
          settings: [Object.fromEntries(SETTINGS.filter(([, b]) => s[b] !== undefined).map(([a, b]) => [a, s[b]]))],
        }));
    },
  },
  // The Region of the table itself is one of the replicas in CloudFormation, and only the others are in Terraform
  globaltable: {
    c(v, p) {
      const l = Array.isArray(v.replica) ? v.replica.filter(isObj) : [];
      const own = { Region: { Ref: 'AWS::Region' } };
      if (v.server_side_encryption?.[0]?.kms_key_arn)
        own.SSESpecification = { KMSMasterKeyId: v.server_side_encryption[0].kms_key_arn };
      p.Replicas = [
        own,
        ...l.map((r) => ({
          ...(empty(r.region_name) ? {} : { Region: r.region_name }),
          ...(empty(r.kms_key_arn) ? {} : { SSESpecification: { KMSMasterKeyId: r.kms_key_arn } }),
        })),
      ];
      const strong = l.find((r) => !empty(r.consistency_mode));
      if (strong) p.MultiRegionConsistency = strong.consistency_mode;
      if ((v.local_secondary_index || []).length)
        p.LocalSecondaryIndexes = v.local_secondary_index.map((x) => ({ IndexName: x.name }));
    },
    t(p, o) {
      const l = Array.isArray(p.Replicas) ? p.Replicas : [];
      const [own, ...rest] = l;
      if (own?.SSESpecification?.KMSMasterKeyId)
        o.server_side_encryption = [{ kms_key_arn: own.SSESpecification.KMSMasterKeyId }];
      o.replica = rest.map((r) => ({
        region_name: r.Region,
        kms_key_arn: r.SSESpecification?.KMSMasterKeyId,
        consistency_mode: p.MultiRegionConsistency,
      }));
      if (Array.isArray(p.LocalSecondaryIndexes))
        o.local_secondary_index = p.LocalSecondaryIndexes.map((x) => ({ name: x.IndexName }));
    },
  },
};
function toCfn(ct, m, vals, opt = {}) {
  const props = {},
    src = {};
  for (const [c, v] of Object.entries(m.when || {})) set(props, segs(c), [], v);
  if (m.self) set(props, segs(m.self), [], opt.self ?? { Ref: 'Self' });
  for (const p of m.pairs) {
    const cs = segs(p.c),
      ts = segs(p.t);
    if (p.value !== undefined) continue;
    for (let [idx, v] of walk(vals, ts)) {
      if (opt.skip && opt.skip(p.t, idx, v)) continue;
      if (p.ck === 'tags' && isObj(v) && !isFn(v)) {
        const [k, x] = p.names || ['Key', 'Value'];
        v = Object.entries(v).map(([a, b]) => ({ [k]: a, [x]: b }));
      } else if (p.ck === 'count') {
        if (!Array.isArray(v)) continue;
        v = v.length;
      } else if (
        (p.ck && (p.ck.startsWith('whole:') || p.ck === 'json') && p.tk === 'string' && isFn(v)) ||
        (v && v.Ref === 'TfUnknown' && (p.ck === 'json' || p.ck === 'map' || p.doc))
      ) {
        (opt.unk = opt.unk || []).push(p.t);
        continue;
      } else if (p.ck && p.ck.startsWith('whole:') && isObj(v) && v.__json !== undefined)
        v = p.ck === 'whole:json' ? v.__json : recase(v.__json, typeAt(ct, p.c), 1);
      else if (p.ck && p.ck.startsWith('whole:') && typeof v === 'string') {
        try {
          v = JSON.parse(v);
        } catch {
          if (p.ck !== 'whole:json') continue;
        }
        if (p.ck !== 'whole:json') v = recase(v, typeAt(ct, p.c), 1);
      } else if (p.ck === 'slist' && p.tk === 'string' && !isFn(v)) v = [v];
      else if (p.tk === 'string' && p.ck === 'boolean' && (v === 'true' || v === 'false')) v = v === 'true';
      else if (p.tk === 'string' && ['integer', 'number'].includes(p.ck) && /^[-+]?\d+$/.test(v)) v = Number(v);
      else if (p.map) v = v in p.map ? p.map[v] : v;
      else if (p.neg && typeof v === 'boolean') v = !v;
      set(props, cs, idx, v);
      src[cs.map((s, i) => s.n).join('.')] = p.t;
    }
  }
  // What is a block of its own in Terraform says something by being there, even when it is empty
  for (const p of m.pairs.filter((p) => p.value !== undefined))
    for (const [idx] of walk(vals, segs(p.t), [], true)) {
      const cs = segs(p.c);
      if (![...walk(props, cs, [], true)].some(([i]) => String(i) === String(idx)))
        set(props, cs, idx, structuredClone(p.value));
    }
  // An empty block still counts as written
  for (const p of m.pairs) {
    const cs = segs(p.c),
      ts = segs(p.t);
    if (
      p.value !== undefined ||
      cs.length < 2 ||
      ts.length < 2 ||
      p.t[0] === '+' ||
      !ts[ts.length - 2].one ||
      cs[cs.length - 2].l
    )
      continue;
    for (const [idx] of walk(vals, ts.slice(0, -1), [], true)) {
      let c = props,
        k = 0,
        ok = true;
      const q = cs.slice(0, -1);
      q.forEach((s, i) => {
        if (!ok) return;
        if (s.l) {
          c = c[s.n] && c[s.n][idx[k++]];
          if (!c) ok = false;
        } else if (i === q.length - 1) {
          if (c[s.n] === undefined) c[s.n] = {};
        } else {
          c = c[s.n];
          if (!isObj(c)) ok = false;
        }
      });
    }
  }
  for (const kv of m.kv || []) {
    const a = [];
    for (const [k, t] of Object.entries(kv.keys)) {
      for (const [, v] of walk(vals, segs(t))) {
        if (opt.skip && opt.skip(t, [], v)) continue;
        a.push({ Key: k, Value: isFn(v) ? v : String(v) });
        src[kv.list + '.' + (a.length - 1)] = t;
      }
    }
    if (a.length) props[kv.list] = (props[kv.list] || []).concat(a);
  }
  if (m.fn) F[m.fn].c(vals, props);
  for (const k of m.keyed || [])
    for (const [at, o, n] of parents(props, k.c)) {
      if (!Array.isArray(o[n])) continue;
      const here = [...walk(vals, segs(k.t))].filter(([idx]) => String(idx.slice(0, -1)) === String(at));
      const keys = Object.fromEntries(here.map(([idx, v]) => [idx[idx.length - 1], v]));
      o[n] = Object.fromEntries(
        o[n].flatMap((x, i) => (typeof keys[i] === 'string' && x !== undefined && x !== null ? [[keys[i], x]] : [])),
      );
    }
  const clean = (o) => {
    if (Array.isArray(o)) {
      const a = o.filter((x) => x !== undefined && x !== null);
      a.forEach(clean);
      return a;
    }
    if (isObj(o)) for (const k in o) o[k] = clean(o[k]);
    return o;
  };
  return { props: clean(props), src };
}
/** The objects that hold the last part of a path, with their indexes and the name of that part */
function parents(props, path) {
  const ss = segs(path);
  const { n } = ss.pop();
  return [...walk(props, ss, [], true)].filter(([, o]) => isObj(o)).map(([idx, o]) => [idx, o, n]);
}
function toTf(ct, m, props) {
  const o = {};
  if (m.keyed) props = structuredClone(props);
  for (const k of m.keyed || [])
    for (const [at, x, n] of parents(props, k.c)) {
      if (!isObj(x[n]) || isFn(x[n])) continue;
      Object.keys(x[n]).forEach((key, i) => set(o, segs(k.t), [...at, i], key));
      x[n] = Object.values(x[n]);
    }
  for (const p of m.pairs) {
    const cs = segs(p.c),
      ts = segs(p.t);
    if (p.value !== undefined) {
      const want = JSON.stringify(p.value);
      for (const [idx, v] of walk(props, cs, [], true))
        if (isObj(p.value) ? isObj(v) && !Object.keys(v).length : JSON.stringify(v) === want)
          if (![...walk(o, ts, [], true)].some(([i]) => String(i) === String(idx))) set(o, ts, idx, {});
      continue;
    }
    for (let [idx, v] of walk(props, cs, [], true)) {
      if (p.ck === 'tags') {
        if (!Array.isArray(v)) continue;
        const [k, w] = p.names || ['Key', 'Value'];
        v = Object.fromEntries(v.map((x) => [isFn(x[k]) ? 'k' : x[k], x[w]]));
      } else if (p.ck === 'count') {
        continue;
      } else if (p.ck && p.ck.startsWith('whole:') && p.tk === 'string') {
        if (isFn(v)) continue;
        if (typeof v !== 'string') {
          const r = p.ck === 'whole:json' ? v : recase(v, typeAt(ct, p.c), -1);
          v = { __json: r };
        }
      } else if (p.ck === 'slist' && p.tk === 'string') {
        if (Array.isArray(v)) v = v[0];
      } else if (p.map) {
        const e = Object.entries(p.map).find((e) => e[1] === v);
        if (e) v = e[0];
      } else if (p.neg && typeof v === 'boolean') v = !v;
      if (v === undefined) continue;
      set(o, ts, idx, v);
    }
  }
  // Of several attributes that stand for a constant each, keep the one that says what is there
  for (const p of m.pairs)
    if (typeof p.value === 'string' && !(p.c + p.t).includes('.') && props[p.c] !== p.value) delete o[p.t];
  for (const kv of m.kv || [])
    for (const a of props[kv.list] || []) if (kv.keys[a.Key]) set(o, segs(kv.keys[a.Key]), [], a.Value);
  if (m.fn) F[m.fn].t(props, o);
  return o;
}
module.exports = { segs, walk, set, toCfn, toTf, typeAt, isFn, isObj, recase, empty };
