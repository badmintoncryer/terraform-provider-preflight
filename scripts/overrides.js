// Reads mapping/overrides.yaml into the form that map.js uses
const fs = require('fs');
const YAML = require('yaml');
const { mapping } = require('./inputs.js');

const pair = (p) => {
  if (typeof p === 'string') {
    const i = p.indexOf(' <- ');
    if (i < 0) throw new Error(`overrides.yaml: "${p}" is not "CloudFormation <- Terraform"`);
    return { c: p.slice(0, i), t: p.slice(i + 4) };
  }
  const [tk, ck] = p.as ? p.as.split(' -> ') : [];
  return { c: p.to, t: p.from, ...(ck && { ck, tk }), ...(p.map && { map: p.map }) };
};
const KEYS = ['resource', 'branches', 'attributes', 'merge', 'settings', 'code'];

module.exports = function () {
  const types = {};
  const attrs = {};
  for (const [ct, o] of Object.entries(YAML.parse(fs.readFileSync(mapping('overrides.yaml'), 'utf8')))) {
    const bad = Object.keys(o).find((k) => !KEYS.includes(k));
    if (bad) throw new Error(`overrides.yaml: ${ct}: unknown key ${bad}`);
    if (o.resource !== undefined) types[ct] = o.resource;
    attrs[ct] = {
      ...(o.branches && { sub: o.branches.map(pair) }),
      ...(o.attributes && { pairs: o.attributes.map(pair) }),
      ...(o.merge && { children: o.merge.map(({ resource, ...c }) => ({ t: resource, ...c })) }),
      ...(o.settings && { kv: Object.entries(o.settings).map(([list, keys]) => ({ list, keys })) }),
      ...(o.code && { fn: o.code }),
    };
  }
  return { types, attrs };
};
