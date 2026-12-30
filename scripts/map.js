// Builds the attribute mapping mapping/auto.json from the CloudFormation and Terraform schemas.
// Splits names into words, then matches in this order: exact, same set of words, without the type name, without filler words.
// Whatever is ambiguous stays unmatched. What is missing is written by hand in mapping/overrides.yaml.
const fs = require('fs');
const { rules, terraform, servicePrefixes, cloudformation, mapping } = require('./inputs.js');
const cfn = cloudformation();
const tf = terraform();
const nd = servicePrefixes();
const ov = require('./overrides.js')();
const want = [
  ...new Set([
    ...rules().rules.flatMap((r) => r.resourceTypes),
    ...Object.keys(rules().extra ?? {}),
    ...Object.keys(ov.types).filter((t) => ov.types[t]),
  ]),
].filter((t) => t.startsWith('AWS::') && !t.includes('@'));
const norm = (s) => s.toLowerCase().replace(/[^a-z0-9]/g, '');
const camel = (s) =>
  s
    .replace(/([GMKT])iB/g, '$1ib') // GiB is one word
    .replace(/([a-z0-9])([A-Z])/g, '$1_$2')
    .replace(/([A-Z]+)([A-Z][a-z])/g, '$1_$2')
    .toLowerCase()
    .split(/[_\W]+/)
    .filter(Boolean);
const SYN = {
  config: 'configuration',
  configurations: 'configuration',
  db: 'db',
  sg: 'securitygroup',
  params: 'parameter',
  desc: 'description',
  conf: 'configuration',
  identifier: 'id',
  msec: 'millis',
  millisecond: 'millis',
  num: 'number',
  enable: 'enabled',
  lb: 'loadbalancer',
};
const sing = (t) =>
  SYN[t] ||
  (t.length > 3 && /ies$/.test(t)
    ? t.slice(0, -3) + 'y'
    : t.length > 3 && /(ss|us|is)$/.test(t)
      ? t
      : t.length > 3 && /(sses|xes|ches)$/.test(t)
        ? t.slice(0, -2)
        : t.length > 3 && /s$/.test(t)
          ? t.slice(0, -1)
          : t);
const nt = (a) => a.map(sing).map((t) => SYN[t] || t);
const DROP = new Set([
  'seconds',
  'second',
  'in',
  'minutes',
  'minute',
  'configuration',
  'list',
  'count',
  'of',
  'the',
  'setting',
  'spec',
  'specification',
  'option',
  'property',
  'value',
  'arn',
  'id',
  'name',
  'enabled',
  'type',
]);
// Prefixes of the Terraform types, per service
const svc = [];
for (const m of nd.matchAll(/^service "([^"]+)" \{([\s\S]*?)^\}/gm)) {
  const b = m[2];
  const g = (k) => (b.match(new RegExp('^\\s*' + k + '\\s*=\\s*"((?:[^"\\\\]|\\\\.)*)"', 'm')) || [])[1];
  const al = (b.match(/aliases\s*=\s*\[([^\]]*)\]/) || [, ''])[1].match(/"([^"]+)"/g) || [];
  const keys = new Set(
    [
      m[1],
      g('v2_package'),
      g('id'),
      g('arn_namespace'),
      g('provider_package_correct'),
      g('provider_name_upper'),
      ...al.map((x) => x.slice(1, -1)),
    ]
      .filter(Boolean)
      .map(norm),
  );
  const act = (g('actual') || '').replace(/\\\\/g, '\\');
  const cor = g('correct');
  svc.push({ n: m[1], keys, re: new RegExp('^(?:' + (act || cor || 'zzz') + ')'), cor });
}
const tfTypes = Object.keys(tf);
// The list of leaves. p is the path, k the kind of value. A branch that may match a JSON string is also listed whole, as "whole:"
function cleaves(props, pre = [], d = 0) {
  const o = [];
  if (d > 7) return o;
  for (const [k, v] of Object.entries(props)) {
    const walk = (t, p) => {
      if (t.k === 'obj') o.push(...cleaves(t.props, p, d + 1));
      else if (t.k === 'list') {
        const q = [...p.slice(0, -1), { ...p[p.length - 1], l: true }];
        if (t.el.k === 'obj') o.push(...cleaves(t.el.props, q, d + 1));
        else o.push({ p: q.map((s, i) => (i === q.length - 1 ? { ...s, l: false } : s)), k: 'slist' });
      } else o.push({ p, k: t.k, doc: t.doc });
    };
    if (k === 'Tags') o.push({ p: [...pre, { n: k }], k: ['map', 'json'].includes(v.k) ? 'map' : 'tags' });
    else walk(v, [...pre, { n: k }]);
    if (['obj', 'list', 'json', 'map'].includes(v.k) && !(v.k === 'list' && v.el.k !== 'obj'))
      o.push({ p: [...pre, { n: k }], k: 'whole:' + v.k });
  }
  return o;
}
function tleaves(b, pre = []) {
  const o = [];
  for (const [k, a] of Object.entries(b.attributes || {})) {
    if (!a.optional && !a.required) continue;
    if (k === 'id' && !pre.length && a.computed) continue; // what Terraform makes up, not a setting
    if (a.nested_type) {
      const l = ['list', 'set'].includes(a.nested_type.nesting_mode);
      o.push(...tleaves(a.nested_type, [...pre, { n: k, l }]));
      continue;
    }
    const ty = a.type;
    if (Array.isArray(ty) && (ty[0] === 'list' || ty[0] === 'set') && Array.isArray(ty[1]) && ty[1][0] === 'object') {
      for (const kk of Object.keys(ty[1][1]))
        o.push({
          p: [...pre, { n: k, l: true }, { n: kk }],
          k: typeof ty[1][1][kk] === 'string' ? ty[1][1][kk] : ty[1][1][kk][0],
        });
      continue;
    }
    o.push({ p: [...pre, { n: k }], k: typeof ty === 'string' ? ty : ty[0] });
  }
  for (const [k, x] of Object.entries(b.block_types || {})) {
    const l = ['list', 'set'].includes(x.nesting_mode);
    if (k === 'timeouts') continue;
    o.push(...tleaves(x.block, [...pre, { n: k, l, one: l && x.max_items === 1 }]));
  }
  return o;
}
const toks = (p) => nt(p.flatMap((s) => camel(s.n)));
const key = (a) => [...new Set(a)].sort().join(' ');
const lv = (p) => p.filter((s) => s.l && !s.one).length;
const pstr = (p) => p.map((s) => s.n + (s.l ? (s.one ? '[0]' : '[]') : '')).join('.');
function childLeaves(o) {
  return ((o && o.children) || [])
    .filter((c) => c.as)
    .flatMap((c) => tleaves(tf[c.t].block, [{ n: '+' + c.as, l: !c.one }]));
}
function matchAttrs(ct, tt, o = {}) {
  let cl = cleaves(cfn[ct].props),
    tl = [...tleaves(tf[tt].block), ...childLeaves(o)];
  const rt = new Set(nt(camel(ct.split('::')[2])).concat(nt(camel(tt.replace('aws_', '')))));
  const pre = [];
  for (const s of o.sub || []) {
    const P = (x) => (x ? x.split('.').map((q) => q.replace(/\[.*$/, '')) : []);
    const cp = P(s.c),
      tp = P(s.t);
    const under = (l, p) => l.p.length > p.length && p.every((n, i) => l.p[i].n === n);
    const c1 = cl.filter((l) => under(l, cp)),
      t1 = tl.filter((l) => under(l, tp) && !(tp.length === 0 && l.p[0].n[0] === '+'));
    const cut = (l, p) => ({ ...l, p: l.p.slice(p.length) });
    const m = match(
      c1.map((l) => cut(l, cp)),
      t1.map((l) => cut(l, tp)),
      new Set([...rt, ...nt(cp.flatMap(camel)), ...nt(tp.flatMap(camel))]),
    );
    pre.push(
      ...m.map((x) => ({
        ...x,
        c: (s.c ? s.c + '.' : '') + x.c,
        t: (s.t ? s.t + '.' : '') + x.t,
        how: 'sub-' + x.how,
      })),
    );
    cl = cl.filter((l) => !under(l, cp) && !(l.p.length === cp.length && cp.every((n, i) => l.p[i].n === n)));
    if (tp.length) tl = tl.filter((l) => !under(l, tp));
  }
  return {
    pairs: [
      ...pre,
      ...match(
        cl,
        tl.filter((l) => l.p[0].n[0] !== '+'),
        rt,
      ),
    ],
    cn: cl.length,
  };
}
function match(cl, tl, rt) {
  const out = [];
  const used = new Set();
  const lvls = [
    ['exact', (a) => a.join(' ')],
    ['tokens', (a) => key(a)],
    ['stripped', (a) => key(a.filter((t) => !rt.has(t)))],
    ['loose', (a) => key(a.filter((t) => !rt.has(t) && !DROP.has(t)))],
  ];
  const WD = (a) => key(a.filter((t) => !['document', 'string', 'body'].includes(t)));
  lvls.splice(2, 0, ['wdoc', WD]);
  const compatible = (c, t) => {
    const cj = c.k.startsWith('whole:'),
      ts = t.k === 'string';
    if (cj) {
      if (c.k === 'whole:map' || c.k === 'whole:json') return (ts || t.k === 'map') && lv(c.p) === lv(t.p);
      return ts && lv(c.p) === lv(t.p);
    }
    if (c.k === 'tags') return t.k === 'map';
    if (c.k === 'slist') return ['list', 'set', 'string'].includes(t.k) && lv(c.p) === lv(t.p);
    if (['list', 'set', 'map'].includes(t.k)) return c.k === t.k;
    return lv(c.p) === lv(t.p);
  };
  // Framework blocks have no max_items, so when the depth does not match they are taken as a list of one
  const relax = (c, t) => {
    const d = lv(t.p) - lv(c.p);
    if (d <= 0) return null;
    let n = d;
    const p = t.p.map((s) => s);
    for (let i = 0; i < p.length && n > 0; i++)
      if (p[i].l && !p[i].one) {
        const has = c.p.some((s) => s.l && nt(camel(s.n)).some((x) => nt(camel(p[i].n)).includes(x)));
        if (!has) {
          p[i] = { ...p[i], one: true };
          n--;
        }
      }
    return n === 0 ? { ...t, p } : null;
  };
  for (const [name, f] of lvls) {
    const idx = {};
    for (const t of tl) {
      const s = pstr(t.p);
      if (used.has('t' + s)) continue;
      const k = f(toks(t.p));
      if (k) (idx[k] = idx[k] || []).push(t);
    }
    const cidx = {};
    for (const c of cl) {
      const s = pstr(c.p);
      if (used.has('c' + s + c.k.startsWith('whole:'))) continue;
      const k = f(toks(c.p));
      if (k) (cidx[k] = cidx[k] || []).push(c);
    }
    for (const k in cidx) {
      let cs = cidx[k],
        ts = idx[k] || [];
      if (!ts.length) continue;
      for (const c of cs) {
        if (c.k.startsWith('whole:') && !['exact', 'tokens', 'wdoc'].includes(name)) continue;
        if (name === 'wdoc' && !c.k.startsWith('whole:')) continue;
        let cand = ts.filter((t) => compatible(c, t));
        if (!cand.length) cand = ts.map((t) => relax(c, t)).filter((t) => t && compatible(c, t));
        if (cand.length !== 1) {
          if (name === 'exact' && cand.length > 1) cand = [cand[0]];
          else continue;
        }
        if (name !== 'exact' && cs.filter((x) => x !== c && compatible(x, cand[0])).length) continue;
        const t = cand[0];
        const ts_ = pstr(t.p);
        if (used.has('t' + ts_.replace(/\[0\]/g, '[]'))) continue;
        if (out.some((o) => o.c === pstr(c.p) && !c.k.startsWith('whole:'))) continue;
        out.push({
          c: pstr(c.p),
          t: ts_,
          ck: c.k,
          tk: t.k,
          ...(c.k === 'string' && c.doc && { doc: true }),
          how: name,
        });
        used.add('c' + pstr(c.p) + c.k.startsWith('whole:'));
        used.add('t' + pstr(tl.find((x) => x.p.map((s) => s.n).join('.') === t.p.map((s) => s.n).join('.')).p));
        used.add('t' + ts_);
      }
    }
  }
  return out;
}
const types = {};
for (const ct of want) {
  if (ov.types[ct] !== undefined) {
    if (ov.types[ct]) types[ct] = { t: ov.types[ct], how: 'manual' };
    continue;
  }
  if (!cfn[ct]) continue;
  const [, S, N] = ct.split('::');
  const ss = svc.filter((s) => s.keys.has(norm(S)));
  const c2 = nt(camel(N));
  let best = [];
  for (const t of tfTypes) {
    const s = ss.find((s) => s.re.test(t));
    if (!s) continue;
    let r = t.replace('aws_', '');
    const st = nt(r.split('_'));
    const sTok = new Set([...nt(camel(S)), ...nt(s.n.split('_')), ...nt((s.cor || '').replace('aws_', '').split('_'))]);
    const a = new Set(st.filter((x) => !sTok.has(x))),
      b = new Set(c2.filter((x) => !sTok.has(x)));
    const st2 = new Set(st),
      c3 = new Set([...c2]);
    const j = (x, y) => {
      const i = [...x].filter((z) => y.has(z)).length;
      return x.size + y.size ? i / (x.size + y.size - i) : 1;
    };
    const js =
      norm(r) === norm(N) || norm(r) === norm(S + N) || norm(r) === norm(s.n + N) ? 2 : Math.max(j(a, b), j(st2, c3));
    if (js < 0.5) continue;
    const m = matchAttrs(ct, t);
    const cov = m.pairs.length / Math.max(4, Math.min(m.cn, Object.keys(tf[t].block.attributes).length));
    best.push({ t, js, cov, score: js + Math.min(1, cov) });
  }
  best.sort((x, y) => y.score - x.score);
  if (best[0])
    types[ct] = {
      t: best[0].t,
      how: 'auto',
      js: best[0].js,
      cov: +best[0].cov.toFixed(2),
      alt: best.slice(1, 3).map((x) => x.t),
    };
}
// Other resources that make the same thing as the first one, such as aws_rds_cluster_instance beside aws_db_instance.
// They take over what is written by hand for the first one, as far as they have the attributes
for (const key of Object.keys(ov.attrs).filter((k) => k.includes('@'))) {
  const [ct, t] = key.split('@');
  if (!cfn[ct] || !tf[t]) throw new Error(`overrides.yaml: ${key}: no such type`);
  const own = ov.attrs[key];
  const first = ov.attrs[ct] || {};
  const plain = (l) => l.p.map((s) => s.n).join('.');
  const there = new Set(tleaves(tf[t].block).flatMap((l) => l.p.map((_, i) => plain({ p: l.p.slice(0, i + 1) }))));
  const has = (p) => p.t === '' || there.has(p.t.replace(/\[\d*\]/g, ''));
  const mine = new Set((own.pairs || []).map((p) => p.c));
  const gone = (p) => (own.drop || []).some((d) => p.c === d || p.c.startsWith(`${d}.`));
  ov.attrs[key] = {
    when: first.when,
    ...own,
    sub: [...(own.sub || []), ...(first.sub || []).filter(has)],
    pairs: [...(first.pairs || []).filter((p) => has(p) && !mine.has(p.c) && !gone(p)), ...(own.pairs || [])],
    drop: [...(first.drop || []), ...(own.drop || [])],
  };
  types[key] = { t, how: 'manual' };
}
const map = {};
for (const ct of Object.keys(types).sort((a, b) => a.includes('@') - b.includes('@'))) {
  const o = ov.attrs[ct] || {};
  const m = matchAttrs(ct.split('@')[0], types[ct].t, o);
  const drop = new Set([...(o.drop || []), ...(o.pairs || []).map((p) => p.c)]);
  const dt = new Set((o.pairs || []).map((p) => p.t));
  map[ct] = {
    tf: types[ct].t,
    how: types[ct].how,
    pairs: [
      ...m.pairs.filter((p) => !drop.has(p.c) && !dt.has(p.t)),
      ...(o.pairs || []).map((p) => ({ ...p, how: 'manual' })),
    ],
    kv: o.kv,
    children: o.children,
    fn: o.fn,
    keyed: o.keyed,
    when: o.when,
    beside: o.beside,
    self: o.self,
    only: o.only,
    spread: o.spread,
    skip: o.skip,
  };
}
// One mapping per line, to keep diffs readable
const lines = Object.entries(map).map(([ct, { pairs, ...m }]) => {
  const body = pairs.map((p) => `   ${JSON.stringify(p)}`).join(',\n');
  return ` ${JSON.stringify(ct)}: ${JSON.stringify(m).slice(0, -1)},"pairs":[\n${body}\n ]}`;
});
fs.writeFileSync(mapping('auto.json'), `{\n${lines.join(',\n')}\n}\n`);
const miss = want.filter((t) => !types[t]);
console.log(
  `${want.length} CloudFormation types: ${want.length - miss.length} mapped, ${miss.length} without a Terraform resource`,
);
if (process.argv[2] === '--types') {
  for (const [ct, t] of Object.entries(types)) {
    console.log(ct.padEnd(53), t.t.padEnd(46), t.how, t.cov ?? '', (t.alt || []).join(' '));
  }
  console.log('unmapped:', miss.join(' '));
}
