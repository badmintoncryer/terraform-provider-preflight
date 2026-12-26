// Finds the rules that the provider's own checks (terraform validate) already cover, and writes them to mapping/provider.json.
// Turns the fail / pass templates of a rule into Terraform. If an error occurs only on fail, the provider covers the rule.
// The value is the first provider version confirmed to have the check. The rule is not run from that version on.
//
//   node scripts/provider.js <a folder where terraform init was run>
const fs = require('fs');
const os = require('os');
const path = require('path');
const { execFile } = require('child_process');
const C = require('./convert.js');
const { rules, ruleDir, terraform, mapping, json } = require('./inputs.js');
const M = json(mapping('auto.json'));
const S = terraform();

const PS = {
  'AWS::Region': 'us-east-1',
  'AWS::AccountId': '123456789012',
  'AWS::Partition': 'aws',
  'AWS::URLSuffix': 'amazonaws.com',
  'AWS::StackName': 's',
  'AWS::StackId': 's',
  'AWS::NoValue': null,
};
/** Turns one template into { type: { name: body } }. Names get the prefix pre, to tell later which example an error is about */
function toConfig(t, pre) {
  const R = t.Resources || {},
    P = t.Parameters || {};
  const nm = (k) => pre + k.replace(/[^A-Za-z0-9_]/g, '');
  const out = {};
  const ref = (k, attr) => {
    const r = R[k],
      m = r && M[r.Type];
    if (!m) return '${var.unk}';
    const a = S[m.tf].block.attributes;
    const pick = attr && (attr === 'Arn' || /Arn$/.test(attr)) && a.arn ? 'arn' : 'id';
    return a[pick] ? `\${${m.tf}.${nm(k)}.${pick}}` : '${var.unk}';
  };
  const ev = (v) => {
    if (Array.isArray(v)) return v.map(ev);
    if (!C.isObj(v)) return v;
    const k = Object.keys(v)[0];
    if (C.isFn(v)) {
      const x = v[k];
      if (k === 'Ref') {
        if (x in PS) return PS[x];
        if (P[x]) return P[x].Default ?? '${var.unk}';
        return ref(x);
      }
      if (k === 'Fn::GetAtt') {
        const [a, b] = Array.isArray(x) ? x : String(x).split('.');
        return ref(a, b);
      }
      if (k === 'Fn::Sub') {
        const [s, mm] = Array.isArray(x) ? x : [x, {}];
        return String(s).replace(/\$\{([^}!]+)\}/g, (_, n) =>
          mm && n in mm
            ? ev(mm[n])
            : n in PS
              ? PS[n]
              : n.includes('.')
                ? ref(...n.split('.'))
                : P[n]
                  ? (P[n].Default ?? '${var.unk}')
                  : ref(n),
        );
      }
      if (k === 'Fn::Join' && Array.isArray(x[1])) return x[1].map(ev).join(x[0]);
      if (k === 'Fn::Base64') return typeof ev(x) === 'string' ? Buffer.from(ev(x)).toString('base64') : '${var.unk}';
      return '${var.unk}';
    }
    return Object.fromEntries(Object.entries(v).map(([a, b]) => [a, ev(b)]));
  };
  const kids = [];
  for (const [k, r] of Object.entries(R)) {
    const m = M[r.Type];
    if (!m) continue;
    let v = C.toTf(r.Type, m, ev(JSON.parse(JSON.stringify(r.Properties || {}))));
    const fix = (o, b) => {
      for (const a of Object.keys(o)) {
        if (a[0] === '+') continue;
        const x = o[a],
          at = (b.attributes || {})[a],
          bl = (b.block_types || {})[a];
        if (x === undefined || x === null) {
          delete o[a];
          continue;
        }
        if (at) {
          if (x && x.__json !== undefined) o[a] = JSON.stringify(x.__json);
          else if (at.type === 'string' && typeof x === 'object') o[a] = JSON.stringify(x);
        } else if (bl) {
          (Array.isArray(x) ? x : [x]).forEach((y) => C.isObj(y) && fix(y, bl.block));
          if (Array.isArray(x)) o[a] = x.filter(Boolean);
        } else delete o[a];
      }
      return o;
    };
    for (const ch of m.children || []) {
      const kv = v['+' + ch.as];
      delete v['+' + ch.as];
      (kv || []).forEach((c, i) => {
        if (c)
          kids.push([
            ch.t,
            nm(k) + '_' + ch.as + i,
            { ...fix(c, S[ch.t].block), [ch.link]: `\${${m.tf}.${nm(k)}.id}` },
          ]);
      });
    }
    (out[m.tf] = out[m.tf] || {})[nm(k)] = fix(v, S[m.tf].block);
  }
  for (const [t, n, b] of kids) (out[t] = out[t] || {})[n] = b;
  return out;
}

// Errors that come only from the conversion. They are not the provider's checks of values, so they do not count
const CONVERSION =
  /Missing required argument|Unsupported (argument|block)|Insufficient .* blocks|resolve:ssm|Reference to undeclared|Too many .* blocks|Incorrect attribute value type|Invalid reference|No declaration/;

function validate(dir) {
  return new Promise((resolve, reject) => {
    const bin = process.env.TF_BIN || 'terraform';
    // The exit code is 1 when there are errors, so only look at whether the JSON can be read
    execFile(bin, ['validate', '-json'], { cwd: dir, maxBuffer: 3e8 }, (err, out) => {
      try {
        resolve(JSON.parse(out).diagnostics);
      } catch {
        reject(err);
      }
    });
  });
}

/** Runs everything through one validate, and returns for each rule the errors that occur only on fail */
async function check(batch, init) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'provider-check-'));
  fs.symlinkSync(path.join(init, '.terraform'), path.join(dir, '.terraform'));
  fs.copyFileSync(path.join(init, '.terraform.lock.hcl'), path.join(dir, '.terraform.lock.hcl'));
  const resource = {};
  batch.forEach((r, i) => {
    for (const [tag, kind] of [
      ['f', 'fail'],
      ['p', 'pass'],
    ]) {
      const config = toConfig(json(path.join(ruleDir(r), 'templates', `${kind}.template.json`)), `${tag}${i}_`);
      for (const t in config) Object.assign((resource[t] ??= {}), config[t]);
    }
  });
  const main = { provider: { aws: { region: 'us-east-1' } }, variable: { unk: { type: 'any' } }, resource };
  fs.writeFileSync(path.join(dir, 'main.tf.json'), JSON.stringify(main));
  const errors = {};
  for (const d of await validate(dir)) {
    const tag = `${d.snippet?.context ?? ''} ${d.address ?? ''}`.match(/\b([fp]\d+)_/)?.[1];
    if (d.severity !== 'error' || !tag) continue;
    const text = `${d.summary} | ${(d.detail || '').slice(0, 200)}`.replace(/\b[fp]\d+_\w*/g, 'X');
    (errors[tag] ??= []).push(text);
  }
  fs.rmSync(dir, { recursive: true });
  return batch
    .map((r, i) => [r.id, (errors[`f${i}`] || []).filter((m) => !(errors[`p${i}`] || []).includes(m))])
    .filter(([, only]) => only.some((m) => !CONVERSION.test(m)))
    .map(([id]) => id);
}

async function main() {
  if (!process.argv[2]) throw new Error('usage: node scripts/provider.js <initialized directory>');
  const init = path.resolve(process.argv[2]);
  const lock = fs.readFileSync(path.join(init, '.terraform.lock.hcl'), 'utf8');
  const version = lock.match(/hashicorp\/aws" \{[^}]*?version\s*=\s*"([^"]+)"/)[1];
  const usable = new Set(fs.readFileSync(mapping('usable.txt'), 'utf8').split('\n'));
  const list = rules().rules.filter((r) => usable.has(r.id));
  const batches = [];
  for (let i = 0; i < list.length; i += 60) batches.push(list.slice(i, i + 60));
  const caught = new Set();
  await Promise.all(
    Array.from({ length: os.availableParallelism() }, async () => {
      for (let b; (b = batches.pop());) for (const id of await check(b, init)) caught.add(id);
    }),
  );
  const before = json(mapping('provider.json'));
  const after = Object.fromEntries([...caught].sort().map((id) => [id, before[id] ?? version]));
  fs.writeFileSync(mapping('provider.json'), JSON.stringify(after, null, 1) + '\n');
  const added = Object.keys(after).filter((id) => !before[id]);
  const gone = Object.keys(before).filter((id) => !after[id]);
  console.log(`hashicorp/aws ${version} rejects ${caught.size} of ${list.length} (+${added.length} -${gone.length})`);
  for (const id of gone) console.log(`  no longer rejected: ${id} (since ${before[id]})`);
}
main();
