// Says what a rule does on Terraform, as a Markdown table. For people who write the shared rules.
// Needs the rules bundle (RULES) and npm ci, but not .cache/.
//
//   node scripts/explain.js <rule id> ...
const fs = require('fs');
const YAML = require('yaml');
const { rules, mapping, json } = require('./inputs.js');
const { check } = require('./gate.js');

const map = json(mapping('auto.json'));
const yaml = (f) => YAML.parse(fs.readFileSync(mapping(f), 'utf8')) ?? {};
const { off, on } = yaml('exceptions.yaml');
const held = yaml('held.yaml');
const provider = json(mapping('provider.json'));
const all = rules().rules;

/** Property paths of a value. Items of a list count as one */
const paths = (v, at = '') =>
  Array.isArray(v)
    ? v.flatMap((x) => paths(x, `${at}[]`))
    : v && typeof v === 'object' && !Object.keys(v).some((k) => k === 'Ref' || k.startsWith('Fn::'))
      ? Object.entries(v).flatMap(([k, x]) => paths(x, at ? `${at}.${k}` : k))
      : [at];

function lost({ template, converted }) {
  const out = new Set();
  for (const [name, r] of Object.entries(template.Resources ?? {})) {
    if (!map[r.Type]) out.add(`${r.Type} (whole resource)`);
    else {
      const have = new Set(paths(converted.Resources[name].Properties));
      // A JSON document may come back as one string
      const kept = (p) => have.has(p) || [...have].some((h) => p.startsWith(`${h}.`) || p.startsWith(`${h}[`));
      for (const p of paths(r.Properties ?? {})) if (p && !kept(p)) out.add(`${r.Type} ${p}`);
    }
  }
  return [...out];
}

function verdict(r, result) {
  const seen = r.resourceTypes.filter((t) => t.startsWith('AWS::')).map((t) => `${t} → ${map[t]?.tf ?? 'nothing'}`);
  if (r.service === 'terraform') return ['works', 'written for Terraform'];
  if (off[r.id]) return ['off', off[r.id]];
  if (held[r.id]) return ['held', `stops ${held[r.id].join(', ')} of terraform-aws-modules`];
  if (on[r.id]) return ['works', on[r.id]];
  if (result.usable) {
    const since = provider[r.id];
    return [
      'works',
      since ? `skipped with hashicorp/aws ${since} or later, which has the same check` : seen.join('<br>'),
    ];
  }
  const why = result.onPass ? 'also fires on a pass template' : 'does not fire on the fail template';
  const l = lost(result);
  const names = l.length
    ? l.map((p) => `\`${p}\``).join('<br>')
    : 'nothing is lost, so the value itself changes on the way';
  return ['**does not work**', `${why}. Lost on the way to Terraform and back:<br>${names}`];
}

const ids = process.argv.slice(2);
console.log('| Rule | On Terraform | |\n| --- | --- | --- |');
const results = new Map();
for (const id of ids) {
  const r = all.find((x) => x.id === id);
  if (!r) throw new Error(`no such rule: ${id}`);
  if (r.service !== 'terraform' && !results.has(id)) {
    for (const x of check(
      all.filter((y) => y.service === r.service),
      r.service,
    ))
      results.set(x.id, x);
  }
  console.log(`| ${id} | ${verdict(r, results.get(id)).join(' | ')} |`);
}
