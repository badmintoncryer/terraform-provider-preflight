// 実行ファイルに入る Rust の部品のライセンスを 1 つのファイルにまとめる。配布物に同梱する。
//   node scripts/licenses.js <target> <出力先>
const { execFileSync } = require('child_process');
const fs = require('fs');
const path = require('path');

const [target, out] = process.argv.slice(2);
const cargo = (...args) => execFileSync('cargo', args, { encoding: 'utf8', maxBuffer: 1 << 28 });
// ビルドのときだけ使う部品は実行ファイルに入らないので数えない
const used = new Set(cargo('tree', '--locked', '--target', target, '--edges', 'normal', '--prefix', 'none', '--format', '{p}')
  .split('\n').map((l) => l.split(' ').slice(0, 2).join(' ')).filter(Boolean));
const { packages, workspace_members: own } = JSON.parse(cargo('metadata', '--locked', '--format-version', '1', '--filter-platform', target));

const texts = new Map(); // 本文 -> 使っている部品
const missing = [];
for (const p of packages.filter((p) => used.has(`${p.name} v${p.version}`) && !own.includes(p.id))) {
  const dir = path.dirname(p.manifest_path);
  const files = fs.readdirSync(dir).filter((f) => /^(licen[cs]e|copying|notice|unlicense)/i.test(f) && fs.statSync(path.join(dir, f)).isFile());
  const name = `${p.name} ${p.version} (${p.license ?? 'see below'}) ${p.repository ?? ''}`.trim();
  if (files.length === 0) missing.push(name);
  for (const f of files) {
    const text = fs.readFileSync(path.join(dir, f), 'utf8').replace(/\r\n/g, '\n').trim();
    texts.set(text, [...(texts.get(text) ?? []), name]);
  }
}
const line = '='.repeat(78);
const parts = [...texts].map(([text, names]) => `${line}\n${[...new Set(names)].sort().join('\n')}\n${line}\n\n${text}\n`);
if (missing.length) parts.push(`${line}\nThese ship no license file; the license is the one they declare:\n${missing.sort().join('\n')}\n${line}\n`);
fs.writeFileSync(out, `tfplan-preflight includes the following third-party software.\n\n${parts.join('\n')}`);
console.log(`${used.size - own.length} crates, ${texts.size} license texts, ${missing.length} without a license file`);
missing.forEach((m) => console.log('  ' + m));
