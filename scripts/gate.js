// Decides which rules also work on Terraform, and writes them to mapping/usable.txt.
// Turns the fail / pass templates into Terraform and back (a round trip through the mapping), then runs the original rule.
// Only rules that fire on fail and stay silent on pass are used.
const fs = require('fs');
const os = require('os');
const path = require('path');
const { fork } = require('child_process');
const engine = require('@aws/cloudformation-validate');
const { rules, ruleDir, mapping } = require('./inputs.js');
const { toCfn, toTf } = require('./convert.js');

function worker() {
  const map = require('../mapping/auto.json');
  const { libs, rules: all } = rules();
  const roundTrip = (template) => {
    const Resources = {};
    for (const [name, r] of Object.entries(template.Resources || {})) {
      const m = map[r.Type];
      if (m)
        Resources[name] = { Type: r.Type, Properties: toCfn(r.Type, m, toTf(r.Type, m, r.Properties || {})).props };
    }
    return { ...template, Resources };
  };
  process.on('message', (service) => {
    const regions = Map.groupBy(
      all.filter((r) => r.service === service),
      (r) => r.fixtureRegion || 'us-east-1',
    );
    const usable = [];
    for (const [region, rs] of regions) {
      const env = `package cdk_preflight\nimport rego.v1\ndeploy_region := "${region}"\ndeploy_account := "111122223333"\n`;
      const e = new engine.RegoEngine({
        customRules: [
          ...libs.map((l) => ({ name: l.name, content: l.rego })),
          ...rs.map((r) => ({ name: r.id, content: r.rego })),
          { name: '_env', content: env },
        ],
      });
      const fires = (r, file) => {
        const t = roundTrip(JSON.parse(fs.readFileSync(file, 'utf8')));
        const report = e.validateTemplate(new engine.TemplateContent(JSON.stringify(t), 't.json'));
        return report.diagnostics.some((d) => d.ruleId === r.id);
      };
      for (const r of rs) {
        const dir = path.join(ruleDir(r), 'templates');
        const pass = fs.readdirSync(dir).filter((f) => f.startsWith('pass.'));
        if (fires(r, path.join(dir, 'fail.template.json')) && !pass.some((f) => fires(r, path.join(dir, f)))) {
          usable.push(r.id);
        }
      }
      e.free();
    }
    process.send(usable);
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
if (process.argv[2] === 'worker') worker();
else main();
