// Lists what an intake changed, as Markdown. Exits with 1 when it lost so many rules that something else must be wrong.
//
//   node scripts/changes.js            compares mapping/ with the last commit
const fs = require('fs');
const YAML = require('yaml');
const { execFileSync } = require('child_process');
const { ROOT, rules, mapping } = require('./inputs.js');

const MOST = 20; // rules that may stop working at once while they still exist
const old = (f) => {
  try {
    return execFileSync('git', ['show', `HEAD:mapping/${f}`], { cwd: ROOT, encoding: 'utf8', stdio: 'pipe' });
  } catch {
    return '';
  }
};
const list = (s) => new Set(s.split('\n').filter(Boolean));
const held = (s) => new Set(Object.keys(YAML.parse(s) ?? {}));
const minus = (a, b) => [...a].filter((x) => !b.has(x));
const read = (f) => fs.readFileSync(mapping(f), 'utf8');

const known = new Set(rules().rules.map((r) => r.id));
const [before, after] = [list(old('usable.txt')), list(read('usable.txt'))];
const newlyHeld = minus(held(read('held.yaml')), held(old('held.yaml')));
const gone = minus(before, after);
const broken = gone.filter((id) => known.has(id));
const show = (title, ids) =>
  ids.length && console.log(`${title}: ${ids.length}\n${ids.map((id) => `- ${id}`).join('\n')}\n`);
show(
  'New on Terraform',
  minus(after, before).filter((id) => !newlyHeld.includes(id)),
);
show('Held, because they stopped an example of terraform-aws-modules', newlyHeld);
show('No longer work on Terraform', broken);
show(
  'Removed from the shared rules',
  gone.filter((id) => !known.has(id)),
);
if (broken.length > MOST) throw new Error(`${broken.length} rules stopped working at once. Nothing is taken in`);
