// Outside material that the scripts read. Too large for the repository, so it goes in .cache/.
//   .cache/aws-schema.json   the output of terraform providers schema -json
//   .cache/names_data.hcl    names/data/names_data.hcl of terraform-provider-aws
//   ../aws-preflight-rules   a checkout of the shared rules (RULES changes the path). Run npm run bundle there first
const fs = require('fs');
const path = require('path');

const ROOT = path.join(__dirname, '..');
const RULES = path.resolve(process.env.RULES || path.join(ROOT, '..', 'aws-preflight-rules'));
const cache = (f) => path.join(ROOT, '.cache', f);
const mapping = (f) => path.join(ROOT, 'mapping', f);
const json = (f) => JSON.parse(fs.readFileSync(f, 'utf8'));
const lazy = (f) => {
  let v;
  return () => (v ??= f());
};

/** The bundle of shared rules */
const rules = lazy(() => json(path.join(RULES, 'dist', 'rules.json')));
/** The folder of one rule */
const ruleDir = (r) => path.join(RULES, 'rules', r.service, r.id);
/** The provider schema: resource type -> schema */
const terraform = lazy(() => {
  const s = Object.entries(json(cache('aws-schema.json')).provider_schemas);
  return s.find(([k]) => k.endsWith('hashicorp/aws'))[1].resource_schemas;
});
const servicePrefixes = () => fs.readFileSync(cache('names_data.hcl'), 'utf8');

/** The names that rules use: type -> { props }. The CloudFormation schema, and what it lacks. k is the kind of value */
const cloudformation = lazy(() => {
  const db = require('@aws-cdk/aws-service-spec').loadAwsServiceSpecSync();
  const type = (t, seen) => {
    switch (t.type) {
      case 'array':
        return { k: 'list', el: type(t.element, seen) };
      case 'map':
        return { k: 'map', el: type(t.element, seen) };
      case 'ref': {
        const def = db.get('typeDefinition', t.reference.$ref);
        if (seen.includes(def.$id)) return { k: 'rec' };
        return { k: 'obj', props: props(def.properties, [...seen, def.$id]) };
      }
      case 'tag':
        return { k: 'obj', props: { Key: { k: 'string' }, Value: { k: 'string' } } };
      case 'union':
        return {
          ...type(['ref', 'array'].map((k) => t.types.find((x) => x.type === k)).find(Boolean) || t.types[0], seen),
          // Text or a document. A rule looks into the document
          ...(t.types.some((x) => x.type === 'json') && { doc: true }),
        };
      default:
        return { k: t.type };
    }
  };
  const props = (ps, seen) => Object.fromEntries(Object.entries(ps).map(([k, p]) => [k, type(p.type, seen)]));
  const types = Object.fromEntries(
    db.all('resource').map((r) => [r.cloudFormationType, { props: props(r.properties, []) }]),
  );
  // Names from the AWS API, for what CloudFormation does not have (model/extra.yaml of the shared rules)
  for (const [t, x] of Object.entries(rules().extra ?? {})) types[t] = { props: { ...x.props, ...types[t]?.props } };
  return types;
});

module.exports = { ROOT, RULES, cache, mapping, json, rules, ruleDir, terraform, servicePrefixes, cloudformation };
