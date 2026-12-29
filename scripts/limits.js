// The limits of the AWS API (model/api of the shared rules) for the attributes in mapping/api.json.
//
//   "aws_iam_policy": { "description": "iam:CreatePolicy.Description" }
//
// The left side is the attribute, with the blocks it is in. The right side is the member of the API that it becomes.
//   # at the end    the limit is about the number of items, not about each item
//   ? in front      no value that AWS took or turned down was found for it, so the names may only look alike. It warns
const path = require('path');
const { RULES, mapping, json, terraform } = require('./inputs.js');

const ASCII = { d: '0-9', w: '0-9A-Za-z_', s: '\\t\\n\\x0B\\x0C\\r ' };
/** One character or escape at i: how Rust writes it, whether it is a set such as \d, and where the next one starts */
function atom(p, i, inside) {
  const [c, n] = [p[i], p[i + 1]];
  // Rust gives [, & and ~ a meaning of their own in a class
  if (c !== '\\') return { text: inside && /[[&~-]/.test(c) ? `\\${c}` : c, next: i + 1 };
  if (ASCII[n]) return { text: inside ? ASCII[n] : `[${ASCII[n]}]`, set: true, next: i + 2 };
  if (/[DWS]/.test(n)) return { text: `[^${ASCII[n.toLowerCase()]}]`, set: true, next: i + 2 };
  if (/[pP]/.test(n)) return { text: p.slice(i, p.indexOf('}', i) + 1), set: true, next: p.indexOf('}', i) + 1 };
  if (n === 'u') {
    // Java writes a character beyond U+FFFF as two
    const pair = /^\\u(d[89ab]..)\\u(d[c-f]..)/i.exec(p.slice(i));
    if (!pair) return { text: p.slice(i, i + 6), next: i + 6 };
    const code = String.fromCharCode(parseInt(pair[1], 16), parseInt(pair[2], 16)).codePointAt(0);
    return { text: `\\u{${code.toString(16)}}`, next: i + 12 };
  }
  return {
    text: /[a-zA-Z0-9]/.test(n) ? p.slice(i, i + 2) : `\\x${n.charCodeAt(0).toString(16).padStart(2, '0')}`,
    next: i + 2,
  };
}
/**
 * A pattern of the API as the Rust regex crate reads it, where \d, \w and \s mean ASCII as on AWS.
 * The crate cannot look around, and a long count of a large class is too big for it. Such patterns are left out.
 */
function rust(p) {
  if (/\(\?[=!<]|\\[bBk1-9]/.test(p.replace(/\\\\/g, ''))) return undefined;
  if (/\.\{\d*,\d{4,}\}|\\p\{.*\]\{\d*,\d{3,}\}/i.test(p)) return undefined;
  let out = '';
  for (let i = 0; i < p.length;) {
    if (p[i] !== '[') {
      const a = atom(p, i, false);
      out += a.text;
      i = a.next;
      continue;
    }
    out += '[';
    i += 1;
    if (p[i] === '^') {
      out += '^';
      i += 1;
    }
    while (p[i] !== ']') {
      const a = atom(p, i, true);
      const to = p[a.next] === '-' && p[a.next + 1] !== ']' && !a.set ? atom(p, a.next + 1, true) : undefined;
      out += to && !to.set ? `${a.text}-${to.text}` : a.text;
      i = to && !to.set ? to.next : a.next;
    }
    out += ']';
    i += 1;
  }
  return out;
}

function limits() {
  const services = {};
  const list = [];
  const places = new Map();
  const S = terraform();
  let lost = 0;
  const attributes = {};
  for (const [type, entries] of Object.entries(json(mapping('api.json')))) {
    if (!S[type]) throw new Error(`api.json: no resource ${type}`);
    attributes[type] = Object.entries(entries).flatMap(([at, to]) => {
      const m = /^(\??)([a-z0-9-]+):(\w+)\.([\w.-]+)(#?)$/.exec(to);
      if (!m) throw new Error(`api.json: ${type}.${at}: ${to}`);
      const [, guess, service, operation, names, count] = m;
      const api = (services[service] ??= json(path.join(RULES, 'model', 'api', `${service}.json`)));
      const inner = (i) => {
        let j = i;
        while (api.shapes[j].l !== undefined || api.shapes[j].m) j = api.shapes[j].l ?? api.shapes[j].m[1];
        return j;
      };
      let i = api.operations[operation];
      for (const n of names.split('.')) i = api.shapes[inner(i ?? -1)]?.s?.[n];
      if (i === undefined) throw new Error(`api.json: ${type}.${at}: the API has no ${to}`);
      // The attribute has to be there too
      let b = S[type].block;
      for (const n of at.split('.'))
        b = b?.block_types?.[n]?.block ?? b?.attributes?.[n]?.nested_type ?? b?.attributes?.[n];
      if (!b) throw new Error(`api.json: ${type} has no ${at}`);
      const { min, max, pattern, enum: values } = api.shapes[count ? i : inner(i)];
      const regex = pattern && rust(pattern);
      if (pattern && !regex) lost += 1;
      const limit = count
        ? { items: true, min, max }
        : values
          ? { values }
          : { min, max, pattern: regex, as: regex && pattern.replace(/^\^\(\?:(.*)\)\$$/s, '$1') };
      const key = JSON.stringify(limit);
      if (key === '{}' || key === '{"items":true}') return [];
      if (!places.has(key)) places.set(key, list.push(limit) - 1);
      return [[at, places.get(key), !guess]];
    });
  }
  const n = Object.values(attributes).flat().length;
  console.log(
    `limits of the API on ${n} attributes of ${Object.keys(attributes).length} resources (${lost} patterns that Rust cannot read)`,
  );
  return { list, attributes };
}
module.exports = { limits, rust };
