// Packs the rule bundle, the mapping and the list of usable rules into data/data.json.gz, which is embedded in the binary
const fs = require('fs');
const path = require('path');
const zlib = require('zlib');
const YAML = require('yaml');
const { ROOT, rules, mapping, json, terraform } = require('./inputs.js');
const { typeAt } = require('./convert.js');
<<<<<<< HEAD
const { groups } = require('./overrides.js')();
=======
const { groups, same } = require('./overrides.js')();
>>>>>>> origin/names

const bundle = rules();
const { off, on } = YAML.parse(fs.readFileSync(mapping('exceptions.yaml'), 'utf8'));
const usable = new Set(fs.readFileSync(mapping('usable.txt'), 'utf8').split('\n').filter(Boolean));
const held = Object.keys(YAML.parse(fs.readFileSync(mapping('held.yaml'), 'utf8')) ?? {});
const known = new Set(bundle.rules.map((r) => r.id));
for (const id of [...Object.keys(off), ...Object.keys(on)]) {
  if (!known.has(id)) throw new Error(`exceptions.yaml: no such rule ${id}`);
}
for (const id of Object.keys(off)) usable.delete(id);
for (const id of Object.keys(on)) usable.add(id);
for (const r of bundle.rules) if (r.service === 'terraform') usable.add(r.id);
for (const id of held) usable.delete(id);

/** A tree of names, for changing the keys inside a JSON string to the CloudFormation spelling */
const names = (t, depth = 0) => {
  if (!t || depth > 9) return null;
  if (t.k === 'list') return { l: names(t.el, depth + 1) };
  if (t.k !== 'obj') return null;
  return { o: Object.fromEntries(Object.entries(t.props || {}).map(([k, v]) => [k, names(v, depth + 1)])) };
};
// Rules that fire on a good example of a resource that only makes the same thing as another
const others = json(mapping('others.json'));
const map = {};
for (const [ct, m] of Object.entries(json(mapping('auto.json')))) {
  map[ct] = {
    tf: m.tf,
    manual: m.how === 'manual',
    kv: m.kv,
    children: m.children,
    fn: m.fn,
    keyed: m.keyed,
    when: m.when,
    beside: m.beside,
    self: m.self,
<<<<<<< HEAD
=======
    only: m.only,
    spread: m.spread,
    skip: [...new Set([...(m.skip ?? []), ...(others[ct] ?? [])])],
>>>>>>> origin/names
    pairs: m.pairs.map(({ how, ...p }) => ({
      ...p,
      ty:
        /^whole:(obj|list|map)$/.test(p.ck || '') && p.tk === 'string'
          ? names(typeAt(ct.split('@')[0], p.c))
          : undefined,
    })),
  };
}
/** Attributes whose value the provider or AWS may decide. Unknown in the plan does not mean that they were written */
const computed = (b, at = '') => [
  ...Object.entries(b.attributes ?? {})
    .filter(([, a]) => a.computed)
    .map(([k]) => at + k),
  // The schema does not say whether the provider may decide a block, so all blocks are listed. A trailing . tells them from attributes
  ...Object.entries(b.block_types ?? {}).flatMap(([k, x]) => [`${at}${k}.`, ...computed(x.block, `${at}${k}.`)]),
];
const body = (rego) => rego.replace(/^(?:package|import)\s.*\n/gm, '');

/**
 * Some rules use helper functions that are defined in the file of another rule. Only the relevant rules are loaded at run time,
 * so the definitions are copied to make each rule work alone (Rego allows the same definition twice).
 */
const chunks = (rego) =>
  body(rego)
    .split(/\n(?=[^\s})#])/)
    .map((c) => [c.match(/^\s*(?:default\s+)?(_pf_\w+)/)?.[1], c])
    .filter(([n]) => n);
const helpers = new Map(); // name -> definition
for (const r of bundle.rules) for (const [n, c] of chunks(r.rego)) helpers.set(n, [...(helpers.get(n) ?? []), c]);
const shared = new Set(bundle.libs.flatMap((l) => chunks(l.rego).map(([n]) => n)));
let borrowed = 0;
const alone = (rego) => {
  let out = body(rego);
  const have = new Set(chunks(rego).map(([n]) => n));
  for (let more = true; more;) {
    more = false;
    for (const [n] of out.replace(/#.*$/gm, '').matchAll(/\b_pf_\w+/g)) {
      if (have.has(n) || shared.has(n)) continue;
      have.add(n);
      if (!helpers.has(n)) continue; // a name inside a string, for example
      out += `\n${helpers.get(n).join('\n')}\n`;
      borrowed += 1;
      more = true;
    }
  }
  return out;
};
/** What a rule looks at, through helpers as well: CloudFormation types and the names of properties */
const every = new Map([...helpers]);
for (const l of bundle.libs) for (const [n, c] of chunks(l.rego)) every.set(n, [...(every.get(n) ?? []), c]);
const reads = (rego) => {
  const words = new Set();
  const seen = new Set();
  const look = (text) => {
    const code = text.replace(/#.*$/gm, '');
    for (const [, t] of code.matchAll(/"([\w.:%[\]]+)"/g))
      for (const w of t.startsWith('AWS::') ? [t] : t.split('.')) if (/^[A-Za-z][\w:]+$/.test(w)) words.add(w);
    for (const [, w] of code.matchAll(/\.([A-Z]\w+)/g)) words.add(w);
    for (const [n] of code.matchAll(/\b_pf_\w+/g)) {
      if (seen.has(n)) continue;
      seen.add(n);
      for (const c of every.get(n) ?? []) look(c);
    }
  };
  look(body(rego));
  return [...words].filter((w) => !w.startsWith('pf_')).sort();
};
const data = {
  rulesVersion: bundle.version,
  libs: bundle.libs.map((l) => [l.name, l.rego]),
  rules: bundle.rules.map((r) => ({
    id: r.id,
    service: r.service,
    types: r.resourceTypes,
    on: usable.has(r.id),
    reads: usable.has(r.id) ? reads(r.rego) : undefined,
    rego: usable.has(r.id) ? alone(r.rego) : undefined,
  })),
  provider: json(mapping('provider.json')),
  computed: Object.fromEntries(
    Object.entries(terraform())
      .map(([t, s]) => [t, computed(s.block)])
      .filter(([, l]) => l.length),
  ),
  map,
<<<<<<< HEAD
=======
  same,
>>>>>>> origin/names
  groups,
};
const out = path.join(ROOT, 'data', 'data.json.gz');
fs.writeFileSync(out, zlib.gzipSync(JSON.stringify(data), { level: 9 }));
console.log(`${borrowed} helpers copied between rules`);
console.log(`${usable.size} of ${bundle.rules.length} rules, ${fs.statSync(out).size} bytes`);
