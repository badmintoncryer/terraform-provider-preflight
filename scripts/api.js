// Packs model/api and model/integrations.json of the shared rules into data/api.bin, which is embedded in the binary.
// The first line says where each service starts and how long it is, so that a check unpacks only those that it needs.
const fs = require('fs');
const path = require('path');
const zlib = require('zlib');
const { ROOT, RULES, json } = require('./inputs.js');
const { rust } = require('./limits.js');

const model = path.join(RULES, 'model');
const parts = { '': json(path.join(model, 'integrations.json')) };
let lost = 0;
for (const f of fs.readdirSync(path.join(model, 'api')).sort()) {
  const { operations, shapes } = json(path.join(model, 'api', f));
  for (const s of shapes) {
    if (!s.pattern) continue;
    const regex = rust(s.pattern);
    // The message shows the pattern as the API has it
    if (regex && regex !== s.pattern) s.as = s.pattern;
    s.pattern = regex;
    if (!regex) lost += 1;
  }
  parts[path.basename(f, '.json')] = { operations, shapes };
}
const blobs = Object.values(parts).map((p) => zlib.gzipSync(JSON.stringify(p), { level: 9 }));
let at = 0;
const index = Object.fromEntries(Object.keys(parts).map((name, i) => [name, [at, (at += blobs[i].length)]]));
const out = path.join(ROOT, 'data', 'api.bin');
fs.writeFileSync(out, Buffer.concat([Buffer.from(`${JSON.stringify(index)}\n`), ...blobs]));
console.log(`the API of ${blobs.length - 1} services, ${fs.statSync(out).size} bytes (${lost} patterns that Rust cannot read)`);
