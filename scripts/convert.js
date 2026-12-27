// Converts between Terraform values and CloudFormation properties, following the mapping.
// toCfn does the same as src/convert.rs. toTf exists for gate.js
const { cloudformation } = require('./inputs.js');
const segs = (p) =>
  p.split('.').map((s) => {
    const m = s.match(/^(.*?)(\[\]|\[0\])?$/);
    return { n: m[1], l: m[2] === '[]', one: m[2] === '[0]' };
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
    if (Array.isArray(x)) x = x[0];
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
      const j = s.one ? 0 : idx[k++];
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
};
function toCfn(ct, m, vals, opt = {}) {
  const props = {},
    src = {};
  for (const p of m.pairs) {
    const cs = segs(p.c),
      ts = segs(p.t);
    for (let [idx, v] of walk(vals, ts)) {
      if (opt.skip && opt.skip(p.t, idx, v)) continue;
      if (p.ck === 'tags' && isObj(v) && !isFn(v)) v = Object.entries(v).map(([Key, Value]) => ({ Key, Value }));
      else if (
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
      else if (p.map) v = p.map[v] ?? v;
      else if (p.scale && typeof v === 'number') v = v * p.scale;
      else if (p.neg && typeof v === 'boolean') v = !v;
      set(props, cs, idx, v);
      src[cs.map((s, i) => s.n).join('.')] = p.t;
    }
  }
  // An empty block still counts as written
  for (const p of m.pairs) {
    const cs = segs(p.c),
      ts = segs(p.t);
    if (cs.length < 2 || ts.length < 2 || p.t[0] === '+' || !ts[ts.length - 2].one || cs[cs.length - 2].l) continue;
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
function toTf(ct, m, props) {
  const o = {};
  const done = new Set();
  for (const p of m.pairs) {
    const cs = segs(p.c),
      ts = segs(p.t);
    for (let [idx, v] of walk(props, cs, [], true)) {
      if (p.ck === 'tags') {
        if (!Array.isArray(v)) continue;
        v = Object.fromEntries(v.map((x) => [isFn(x.Key) ? 'k' : x.Key, x.Value]));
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
      } else if (p.scale) v = Number(v) / p.scale;
      else if (p.neg && typeof v === 'boolean') v = !v;
      if (v === undefined) continue;
      set(o, ts, idx, v);
    }
  }
  for (const kv of m.kv || [])
    for (const a of props[kv.list] || []) if (kv.keys[a.Key]) set(o, segs(kv.keys[a.Key]), [], a.Value);
  if (m.fn) F[m.fn].t(props, o);
  return o;
}
module.exports = { segs, walk, set, toCfn, toTf, typeAt, isFn, isObj, recase, empty };
