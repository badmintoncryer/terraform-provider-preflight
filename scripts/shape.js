// CloudFormation and Terraform split some things into resources differently
const isRef = (v) => v && typeof v === 'object' && typeof v.Ref === 'string';

/** The resources of a template, split the way Terraform users write them */
function split(resources) {
  const out = {};
  for (const [name, r] of Object.entries(resources || {})) {
    const p = r.Properties || {};
    if (r.Type === 'AWS::Route53::RecordSetGroup' && Array.isArray(p.RecordSets)) {
      // Terraform has one resource for each record
      const HostedZoneId = p.HostedZoneId ?? 'Z00000000000000000000';
      p.RecordSets.forEach((s, i) => {
        out[`${name}${i}`] = { Type: 'AWS::Route53::RecordSet', Properties: { HostedZoneId, ...s } };
      });
    } else if (r.Type === 'AWS::ApplicationAutoScaling::ScalingPolicy' && isRef(p.ScalingTargetId)) {
      // The policy itself says what it scales
      const { ScalingTargetId, ...rest } = p;
      const { ServiceNamespace, ScalableDimension, ResourceId } = resources[ScalingTargetId.Ref]?.Properties ?? {};
      out[name] = { ...r, Properties: { ...rest, ServiceNamespace, ScalableDimension, ResourceId } };
    } else out[name] = r;
  }
  return out;
}

/** Adds the resource that CloudFormation has for several of Terraform, where some rules look at all of them. As in src/check.rs */
function gather(resources, groups) {
  for (const [type, { each, list, by }] of Object.entries(groups)) {
    const of = Map.groupBy(
      Object.values(resources).filter((r) => r.Type === each && r.Properties[by] !== undefined),
      (r) => JSON.stringify(r.Properties[by]),
    );
    let n = 0;
    for (const l of of.values()) {
      if (l.length < 2) continue;
      const items = l.map(({ Properties: { [by]: _, ...rest } }) => rest);
      resources[`Gathered${n++}`] = { Type: type, Properties: { [by]: l[0].Properties[by], [list]: items } };
    }
  }
  return resources;
}
module.exports = { split, gather };
