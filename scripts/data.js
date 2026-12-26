// ルールの束、対応表、使えるルールの一覧を、実行ファイルに埋め込む data/data.json.gz にまとめる
const fs = require('fs');
const path = require('path');
const zlib = require('zlib');
const YAML = require('yaml');
const { ROOT, rules, mapping, json, terraform } = require('./inputs.js');
const { typeAt } = require('./convert.js');

const bundle = rules();
const { off, on } = YAML.parse(fs.readFileSync(mapping('exceptions.yaml'), 'utf8'));
const usable = new Set(fs.readFileSync(mapping('usable.txt'), 'utf8').split('\n').filter(Boolean));
const known = new Set(bundle.rules.map((r) => r.id));
for (const id of [...Object.keys(off), ...Object.keys(on)]) {
  if (!known.has(id)) throw new Error(`exceptions.yaml: no such rule ${id}`);
}
for (const id of Object.keys(off)) usable.delete(id);
for (const id of Object.keys(on)) usable.add(id);
for (const r of bundle.rules) if (r.service === 'terraform') usable.add(r.id);

/** JSON 文字列の中のキーを CloudFormation の書き方に直すための、名前の木 */
const names = (t, depth = 0) => {
  if (!t || depth > 9) return null;
  if (t.k === 'list') return { l: names(t.el, depth + 1) };
  if (t.k !== 'obj') return null;
  return { o: Object.fromEntries(Object.entries(t.props || {}).map(([k, v]) => [k, names(v, depth + 1)])) };
};
const map = {};
for (const [ct, m] of Object.entries(json(mapping('auto.json')))) {
  map[ct] = {
    tf: m.tf,
    manual: m.how === 'manual',
    kv: m.kv,
    children: m.children,
    fn: m.fn,
    pairs: m.pairs.map(({ how, ...p }) => ({
      ...p,
      ty: /^whole:(obj|list|map)$/.test(p.ck || '') && p.tk === 'string' ? names(typeAt(ct, p.c)) : undefined,
    })),
  };
}
/** provider や AWS が値を決めることのある属性。plan で不明でも、書かれているとは限らない */
const computed = (b, at = '') => [
  ...Object.entries(b.attributes ?? {}).filter(([, a]) => a.computed).map(([k]) => at + k),
  // ブロックは、provider が決めることがあるかをスキーマが教えてくれないので、すべて入れておく。属性と区別するため最後に . を付ける
  ...Object.entries(b.block_types ?? {}).flatMap(([k, x]) => [`${at}${k}.`, ...computed(x.block, `${at}${k}.`)]),
];
const body = (rego) => rego.replace(/^(?:package|import)\s.*\n/gm, '');

/**
 * ほかのルールのファイルで定義した補助の関数を使うルールがある。実行時は関係するルールだけを読み込むので、
 * 使う関数の定義を写して、1 つだけでも動くようにする（同じ定義が 2 つあっても Rego では問題ない）。
 */
const chunks = (rego) => body(rego).split(/\n(?=[^\s})#])/).map((c) => [c.match(/^\s*(?:default\s+)?(_pf_\w+)/)?.[1], c]).filter(([n]) => n);
const helpers = new Map(); // 名前 -> 定義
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
      if (!helpers.has(n)) continue; // 文字列の中の名前など
      out += `\n${helpers.get(n).join('\n')}\n`;
      borrowed += 1;
      more = true;
    }
  }
  return out;
};
const data = {
  rulesVersion: bundle.version,
  libs: bundle.libs.map((l) => [l.name, l.rego]),
  rules: bundle.rules.map((r) => ({
    id: r.id,
    service: r.service,
    types: r.resourceTypes,
    on: usable.has(r.id),
    rego: usable.has(r.id) ? alone(r.rego) : undefined,
  })),
  provider: json(mapping('provider.json')),
  computed: Object.fromEntries(Object.entries(terraform()).map(([t, s]) => [t, computed(s.block)]).filter(([, l]) => l.length)),
  map,
};
const out = path.join(ROOT, 'data', 'data.json.gz');
fs.writeFileSync(out, zlib.gzipSync(JSON.stringify(data), { level: 9 }));
console.log(`${borrowed} helpers copied between rules`);
console.log(`${usable.size} of ${bundle.rules.length} rules, ${fs.statSync(out).size} bytes`);
