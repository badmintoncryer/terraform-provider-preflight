// convert.js（gate.js が使う）と src/convert.rs（道具が使う）が同じ結果を出すかを見るための例を作る。
//   node scripts/parity.js && cargo test --release parity -- --ignored
const fs = require('fs');
const path = require('path');
const { ROOT, rules, ruleDir, mapping, json } = require('./inputs.js');
const { toCfn, toTf } = require('./convert.js');

const map = json(mapping('auto.json'));
const usable = new Set(fs.readFileSync(mapping('usable.txt'), 'utf8').split('\n'));
const cases = [];
// 手元の都合の印（まだ文字列にしていない JSON）を、plan と同じ文字列に直す
const plain = (v) =>
  JSON.parse(JSON.stringify(v, (_, x) => (x && x.__json !== undefined ? JSON.stringify(x.__json) : x)));
for (const r of rules().rules) {
  if (!usable.has(r.id)) continue;
  const dir = path.join(ruleDir(r), 'templates');
  for (const f of ['fail.template.json', 'pass.template.json']) {
    for (const x of Object.values(json(path.join(dir, f)).Resources)) {
      if (!map[x.Type]) continue;
      const values = plain(toTf(x.Type, map[x.Type], x.Properties || {}));
      const props = toCfn(x.Type, map[x.Type], JSON.parse(JSON.stringify(values))).props;
      cases.push({ rule: r.id, type: x.Type, values, props });
    }
  }
}
fs.mkdirSync(path.join(ROOT, '.cache'), { recursive: true });
fs.writeFileSync(path.join(ROOT, '.cache', 'parity.json'), JSON.stringify(cases));
console.log(`${cases.length} cases`);
