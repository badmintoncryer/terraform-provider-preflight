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
  return {
    c: p.to,
    t: p.from,
    ...(ck && { ck, tk }),
    ...(p.map && { map: p.map }),
    ...(p.names && { names: p.names }),
    ...(p.value !== undefined && { value: p.value }),
    ...(p.not && { neg: true }),
  };
};
const KEYS = [
  'resource',
  'branches',
  'attributes',
  'merge',
  'settings',
  'code',
  'keyed',
  'when',
  'beside',
  'self',
  'gather',
  'drop',
<<<<<<< HEAD
=======
  'only',
  'spread',
  'skip',
>>>>>>> origin/names
];

module.exports = function () {
  const types = {};
  const attrs = {};
  const groups = {};
<<<<<<< HEAD
=======
  const same = {};
>>>>>>> origin/names
  for (const [ct, o] of Object.entries(YAML.parse(fs.readFileSync(mapping('overrides.yaml'), 'utf8')))) {
    // Another name of the same resource, such as aws_alb
    if (ct.startsWith('aws_')) {
      same[ct] = o.same;
      continue;
    }
    const bad = Object.keys(o).find((k) => !KEYS.includes(k));
    if (bad) throw new Error(`overrides.yaml: ${ct}: unknown key ${bad}`);
    if (o.gather) {
      groups[ct] = o.gather;
      continue;
    }
    if (o.resource !== undefined) types[ct] = o.resource;
    attrs[ct] = {
      ...(o.branches && { sub: o.branches.map(pair) }),
      ...(o.attributes && { pairs: o.attributes.map(pair) }),
      ...(o.merge && { children: o.merge.map(({ resource, ...c }) => ({ t: resource, ...c })) }),
      ...(o.settings && { kv: Object.entries(o.settings).map(([list, keys]) => ({ list, keys })) }),
      ...(o.code && { fn: o.code }),
      ...(o.keyed && { keyed: o.keyed.map(pair) }),
      ...(o.when && { when: o.when }),
      ...(o.beside && { beside: o.beside }),
      ...(o.self && { self: o.self }),
      ...(o.drop && { drop: o.drop }),
<<<<<<< HEAD
    };
  }
  return { types, attrs, groups };
=======
      ...(o.only && { only: o.only }),
      ...(o.spread && { spread: o.spread }),
      ...(o.skip && { skip: Object.keys(o.skip) }),
    };
  }
  return { types, attrs, groups, same };
>>>>>>> origin/names
};
