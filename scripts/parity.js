// Writes the examples that show whether convert.js (used by gate.js) and src/convert.rs (used by the tool) give the same result.
//   node scripts/parity.js && cargo test --release parity -- --ignored
const fs = require('fs');
const path = require('path');
const { ROOT, rules, ruleDir, mapping, json } = require('./inputs.js');
const { toCfn, toTf } = require('./convert.js');

const map = json(mapping('auto.json'));
const usable = new Set(fs.readFileSync(mapping('usable.txt'), 'utf8').split('\n'));
const others = Object.keys(map).filter((t) => t.includes('@'));
const cases = [];
// Turns our own marker (JSON that is not a string yet) into a string, as it is in a plan
const plain = (v) =>
  JSON.parse(JSON.stringify(v, (_, x) => (x && x.__json !== undefined ? JSON.stringify(x.__json) : x)));
for (const r of rules().rules) {
  if (!usable.has(r.id)) continue;
  const dir = path.join(ruleDir(r), 'templates');
  for (const f of ['fail.template.json', 'pass.template.json']) {
    for (const x of Object.values(json(path.join(dir, f)).Resources)) {
      if (!map[x.Type]) continue;
      for (const type of [x.Type, ...others.filter((t) => t.startsWith(`${x.Type}@`))]) {
        const values = plain(toTf(x.Type, map[type], x.Properties || {}));
        const props = toCfn(x.Type, map[type], JSON.parse(JSON.stringify(values))).props;
        cases.push({ rule: r.id, type, values, props });
      }
    }
  }
}
fs.mkdirSync(path.join(ROOT, '.cache'), { recursive: true });
fs.writeFileSync(path.join(ROOT, '.cache', 'parity.json'), JSON.stringify(cases));
console.log(`${cases.length} cases`);
