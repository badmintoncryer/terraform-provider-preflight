// Runs the rules on the plans of well known modules (tests/corpus/plans.sh), which are almost all fine.
// A rule that stops one of them is likely to be wrong on Terraform, so it goes to mapping/held.yaml and is not used.
// Findings that a person has looked at are in tests/corpus/accepted.txt.
//
//   node scripts/corpus.js <folder with the plans> <tfpf binary>
const fs = require('fs');
const path = require('path');
const { execFile } = require('child_process');
const YAML = require('yaml');
const { ROOT, mapping } = require('./inputs.js');

const LEAST = 95; // fewer plans than this means that the plans themselves are broken
const [dir, bin] = process.argv.slice(2).map((p) => path.resolve(p));
const accepted = new Set(
  fs
    .readFileSync(path.join(ROOT, 'tests', 'corpus', 'accepted.txt'), 'utf8')
    .split('\n')
    .filter((l) => l && l[0] !== '#'),
);

const run = (plan) =>
  new Promise((resolve, reject) =>
    execFile(bin, ['--plan', plan, '--format', 'json'], { cwd: dir, maxBuffer: 1e8 }, (err, out) => {
      if (err && err.code !== 1) reject(new Error(`${plan}: ${err.message}`));
      else
        resolve(
          JSON.parse(out)
            .findings.filter((f) => f.severity === 'error')
            .map((f) => f.rule),
        );
    }),
  );

async function main() {
  const plans = fs
    .readdirSync(dir)
    .filter((f) => f.endsWith('.json'))
    .sort();
  if (plans.length < LEAST) throw new Error(`only ${plans.length} plans, expected at least ${LEAST}`);
  const held = {};
  for (const plan of plans) {
    const name = plan.replace(/\.json$/, '');
    for (const rule of new Set(await run(path.join(dir, plan)))) {
      if (!accepted.has(`${name} ${rule}`)) (held[rule] ??= []).push(name);
    }
  }
  // Not a rule that can be held: one attribute in mapping/api.json has the wrong limit
  if (held['tf-api-limit'])
    throw new Error(`tf-api-limit stops ${held['tf-api-limit'].join(', ')}: see mapping/api.json`);
  const file = mapping('held.yaml');
  const text = fs.readFileSync(file, 'utf8');
  const all = { ...(YAML.parse(text) ?? {}), ...held };
  const head = text
    .split('\n')
    .filter((l) => l[0] === '#')
    .join('\n');
  const body = Object.keys(all).length ? YAML.stringify(all, { sortMapEntries: true }) : '';
  fs.writeFileSync(file, `${head}\n${body}`);
  console.log(`${plans.length} plans, ${Object.keys(held).length} new rules held`);
  for (const [rule, names] of Object.entries(held)) console.log(`  ${rule}: ${names.join(', ')}`);
}
main();
