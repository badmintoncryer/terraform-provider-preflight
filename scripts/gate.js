// Decides which rules also work on Terraform, and writes them to mapping/usable.txt.
// Turns the fail / pass templates into Terraform and back (a round trip through the mapping), then runs the original rule.
// Only rules that fire on fail and stay silent on pass are used.
const fs = require('fs');
const os = require('os');
const path = require('path');
const { fork } = require('child_process');
const engine = require('@aws/cloudformation-validate');
const { rules, ruleDir, mapping, json } = require('./inputs.js');
const { toCfn, toTf } = require('./convert.js');
const { split, gather } = require('./shape.js');
const { groups } = require('./overrides.js')();

// What the engine puts in the place of AWS::AccountId
const ACCOUNT = '123456789012';

/** Every rule of one service, and what its templates lose on the way */
function check(all, service) {
  const map = json(mapping('auto.json'));
  const { libs } = rules();
  // Terraform gives the Region as text, and the engine only knows its own
  const at = (region, file) =>
    JSON.parse(
      fs
        .readFileSync(file, 'utf8')
        .replaceAll('${AWS::Region}', region)
        .replaceAll(/\{\s*"Ref"\s*:\s*"AWS::Region"\s*\}/g, JSON.stringify(region)),
    );
  const roundTrip = (template) => {
    const Resources = {};
    for (const [name, { Type, Properties: p = {}, DependsOn }] of Object.entries(split(template.Resources))) {
      const m = map[Type];
      if (!m) continue;
      const Properties = toCfn(Type, m, toTf(Type, m, p), { self: p[m.self] }).props;
      Resources[name] = { Type, Properties, ...(DependsOn && { DependsOn }) };
    }
    return { ...template, Resources: gather(Resources, groups) };
  };
  // The templates of a rule about accounts take it for granted which one they are deployed to
  const accounts = (r) => {
    if (!/account/.test(r.rego)) return [ACCOUNT];
    const dir = path.join(ruleDir(r), 'templates');
    const text = fs.readdirSync(dir).map((f) => fs.readFileSync(path.join(dir, f), 'utf8'));
    return [...new Set([ACCOUNT, ...text.flatMap((t) => t.match(/\b\d{12}\b/g) ?? [])])];
  };
  const places = Map.groupBy(
    all.filter((r) => r.service === service).flatMap((r) => accounts(r).map((a) => [r, a])),
    ([r, a]) => `${r.fixtureRegion || 'us-east-1'} ${a}`,
  );
  const results = [];
  for (const [place, l] of places) {
    const [region, account] = place.split(' ');
    const rs = l.map(([r]) => r);
    const env = `package cdk_preflight\nimport rego.v1\ndeploy_region := "${region}"\ndeploy_account := "${account}"\n`;
    const load = (some) =>
      new engine.RegoEngine({
        customRules: [
          ...libs.map((l) => ({ name: l.name, content: l.rego })),
          ...some.map((r) => ({ name: r.id, content: r.rego })),
          { name: '_env', content: env },
        ],
      });
    const e = load(rs);
    const fires = (r, file) => {
      const t = new engine.TemplateContent(JSON.stringify(roundTrip(at(region, file))), 't.json');
      let report;
      try {
        report = e.validateTemplate(t);
      } catch {
        // Another rule of the service cannot be evaluated on this template
        const alone = load([r]);
        try {
          report = alone.validateTemplate(t);
        } catch {
          return null; // this one cannot
        } finally {
          alone.free();
        }
      }
      return report.diagnostics.some((d) => d.ruleId === r.id);
    };
    for (const r of rs) {
      const dir = path.join(ruleDir(r), 'templates');
      const fail = path.join(dir, 'fail.template.json');
      const pass = fs.readdirSync(dir).filter((f) => f.startsWith('pass.'));
      // Terraform may be able to write only some of the ways to fail
      const fails = fs.readdirSync(dir).filter((f) => f.startsWith('fail.'));
      const onFail = [fail, ...fails.map((f) => path.join(dir, f))].some((f) => fires(r, f) === true);
      const onPass = pass.some((f) => fires(r, path.join(dir, f)) !== false);
      const template = json(fail);
      results.push({ id: r.id, usable: onFail && !onPass, onFail, onPass, template, converted: roundTrip(template) });
    }
    e.free();
  }
  // One account that works is enough
  const best = new Map();
  for (const r of results) if (!best.get(r.id)?.usable) best.set(r.id, r);
  return [...best.values()];
}

function worker() {
  const all = rules().rules;
  process.on('message', (service) => {
    process.send(
      check(all, service)
        .filter((r) => r.usable)
        .map((r) => r.id),
    );
  });
  process.send([]);
}

async function main() {
  const cfn = rules().rules.filter((r) => r.service !== 'terraform');
  const services = [...Map.groupBy(cfn, (r) => r.service)].sort((a, b) => b[1].length - a[1].length).map(([s]) => s);
  const usable = [];
  await Promise.all(
    Array.from({ length: os.availableParallelism() }, () => {
      const c = fork(__filename, ['worker']);
      c.on('message', (ids) => {
        usable.push(...ids);
        const s = services.shift();
        if (s) c.send(s);
        else c.disconnect();
      });
      return new Promise((ok, ng) =>
        c.on('exit', (code) => (code ? ng(new Error(`worker exited with ${code}`)) : ok())),
      );
    }),
  );
  fs.writeFileSync(mapping('usable.txt'), usable.sort().join('\n') + '\n');
  console.log(
    `${usable.length} of ${cfn.length} rules work on Terraform (${Math.round((usable.length / cfn.length) * 100)}%)`,
  );
}
module.exports = { check };
if (process.argv[2] === 'worker') worker();
else if (require.main === module) main();
