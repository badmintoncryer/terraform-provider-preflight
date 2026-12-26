// スクリプトが読む外の材料。大きいのでリポジトリには入れず、.cache/ に置く。
//   .cache/aws-schema.json   terraform providers schema -json の出力
//   .cache/names_data.hcl    terraform-provider-aws の names/data/names_data.hcl
//   ../aws-preflight-rules   共通ルールのチェックアウト（RULES で変えられる）。先に npm run bundle しておく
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

/** 共通ルールの束 */
const rules = lazy(() => json(path.join(RULES, 'dist', 'rules.json')));
/** ルール 1 つのフォルダ */
const ruleDir = (r) => path.join(RULES, 'rules', r.service, r.id);
/** provider のスキーマ：リソースの型 → スキーマ */
const terraform = lazy(() => {
  const s = Object.entries(json(cache('aws-schema.json')).provider_schemas);
  return s.find(([k]) => k.endsWith('hashicorp/aws'))[1].resource_schemas;
});
const servicePrefixes = () => fs.readFileSync(cache('names_data.hcl'), 'utf8');

/** CloudFormation のスキーマ：型 → { props }。k は値の種類 */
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
        return type(['ref', 'array'].map((k) => t.types.find((x) => x.type === k)).find(Boolean) || t.types[0], seen);
      default:
        return { k: t.type };
    }
  };
  const props = (ps, seen) => Object.fromEntries(Object.entries(ps).map(([k, p]) => [k, type(p.type, seen)]));
  return Object.fromEntries(db.all('resource').map((r) => [r.cloudFormationType, { props: props(r.properties, []) }]));
});

module.exports = { ROOT, cache, mapping, json, rules, ruleDir, terraform, servicePrefixes, cloudformation };
