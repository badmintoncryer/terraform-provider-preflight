"""Runs the rules on public Terraform configurations of other people.

  survey.py <repos.json> <shard> <shards> <tfpf> <output.jsonl>

Nothing of theirs is trusted: the caller starts this as a user without rights or credentials, and terraform plan, which runs their
providers, has no network (plan.sh). Data sources are put off until apply, so external programs do not run. Never applies anything.
"""
import concurrent.futures as cf
import glob
import hashlib
import base64
import io
import json
import tarfile
import os
import random
import re
import shutil
import subprocess
import sys
import threading
import time

import hcl

HERE = os.path.dirname(os.path.abspath(__file__))
HOME = os.environ['HOME']
BASE = os.environ.get('SURVEY_BASE', 'https://github.com/')
KEEP = ('aws_iam_policy_document', 'aws_caller_identity', 'aws_region', 'aws_partition', 'aws_availability_zones', 'aws_default_tags', 'aws_arn', 'aws_service_principal')
LIMITS = {'aws-samples/serverless-patterns': 150, 'aws-ia/terraform-aws-eks-blueprints': 30}
ENV = dict(PATH=os.environ['PATH'], HOME=HOME, TF_PLUGIN_CACHE_DIR=HOME + '/cache', TF_PLUGIN_CACHE_MAY_BREAK_DEPENDENCY_LOCK_FILE='1', TF_INPUT='0', CHECKPOINT_DISABLE='1',
           GIT_TERMINAL_PROMPT='0', GIT_SSH_COMMAND='false', GIT_LFS_SKIP_SMUDGE='1', AWS_EC2_METADATA_DISABLED='true')
for k in ('TF_CLI_CONFIG_FILE',):
    if k in os.environ:
        ENV[k] = os.environ[k]
init_lock = threading.Lock()


def run(cmd, cwd, timeout):
    p = subprocess.Popen(cmd, cwd=cwd, env=ENV, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL, start_new_session=True)
    try:
        out, _ = p.communicate(timeout=timeout)
        return p.returncode, out.decode('utf8', 'replace')
    except subprocess.TimeoutExpired:
        subprocess.run(['pkill', '-KILL', '-s', str(p.pid)])
        p.kill()
        return 124, 'timeout'


def read(f):
    try:
        with open(f, encoding='utf8') as h:
            return h.read()
    except (OSError, UnicodeDecodeError):
        return ''


def tf(d):
    return sorted(glob.glob(glob.escape(d) + '/*.tf'))


def roots(repo):
    """Folders that somebody would run terraform in"""
    called, found = set(), []
    for d, ds, fs in os.walk(repo):
        ds[:] = [x for x in ds if x not in ('.git', '.terraform', 'node_modules', '.github')]
        if not any(f.endswith('.tf') for f in fs):
            continue
        text = '\n'.join(read(f) for f in tf(d))
        for s in re.findall(r'source\s*=\s*"(\.\.?/[^"]*)"', text):
            called.add(os.path.normpath(os.path.join(d, s.split('?')[0])))
        if not re.search(r'(?m)^\s*(resource\s+"aws_|module\s+")', text):
            continue
        rel = os.path.relpath(d, repo)
        if re.search(r'(?m)^\s*provider\s+"aws"', text) or re.search(r'(^|/)examples?/', rel + '/') or re.search(r'(?m)^\s*(backend|cloud)\s+"?', text):
            found.append(d)
    found = [d for d in found if os.path.normpath(d) not in called or re.search(r'(^|/)examples?/', os.path.relpath(d, repo))]
    return sorted(found)


TYPES = re.compile(r'"aws_(s3_object|s3_bucket_object|s3_object_copy|dynamodb_table_item|cognito_user|spot_instance_request|spot_fleet_request|iam_account_password_policy|iam_user_ssh_key|kms_grant|kms_ciphertext|acm_certificate|autoscaling_group|ssm_activation|account_alternate_contact|codecommit_approval_rule_template|ami|ami_copy|ami_from_instance|launch_template|instance)"')


def about(d, seen):
    """Whether the folder, or a module next to it that it calls, holds a resource that the new rules read"""
    d = os.path.normpath(d)
    if d in seen:
        return False
    seen.add(d)
    text = '\n'.join(read(f) for f in tf(d))
    rare = [t for t in TYPES.findall(text) if t not in ('acm_certificate', 'autoscaling_group', 'launch_template', 'instance')]
    return bool(rare) or 'certificate_body' in text or 'suspended_processes' in text or 'spot_options' in text or any(
        about(os.path.join(d, s.split('?')[0]), seen) for s in re.findall(r'source\s*=\s*"(\.\.?/[^"]*)"', text))


def major(text):
    m = re.search(r'aws\s*=\s*\{[^}]*?version\s*=\s*"([^"]*)"', text, re.S) or re.search(r'(?m)^\s*aws\s*=\s*"([^"]*)"', text)
    if not m:
        return 6
    n = [int(x) for x in re.findall(r'(?<![.\d])(\d+)(?:\.\d+)*', m[1])]
    if not n:
        return 6
    if re.match(r'\s*>=?', m[1]) and len(n) == 1:
        return 6 if n[0] >= 5 else max(n[0], 5)
    return min(max(n[0], 3), 6)


def value(name, typ, region):
    typ = re.sub(r'\s+', '', typ or '')
    if re.search(r'region', name) and typ in ('', 'string'):
        return f'"{region}"'
    if typ == 'bool':
        return 'true'
    if typ == 'number':
        return '2' if re.search(r'count|num|size|replica|capacity|instances|az', name) else 'jsondecode(terraform_data.u.id)'
    if typ in ('', 'string', 'any'):
        return 'terraform_data.u.id'
    if re.match(r'(list|set)\((string|any)\)', typ):
        return '[terraform_data.u.id, "${terraform_data.u.id}-b"]' if typ.startswith('list') else '["a", "b"]'
    if re.match(r'map\((string|any)\)', typ):
        return '{ a = terraform_data.u.id }'
    return 'jsondecode(terraform_data.u.id)'


def edit_repo(d):
    """Takes out what needs the owner's account: the backend, profiles, roles, and exact versions"""
    for f in tf(d):
        s = old = read(f)

        def body(k, l, b):
            if k == 'terraform':
                b = hcl.drop(b, lambda k, l, _: k in ('backend', 'cloud') or k == '=' and l == ['required_version'])
                b = hcl.replace(b, lambda k, l, x: re.sub(r'(\baws\s*=\s*\{[^}]*?)version\s*=\s*"[^"]*"\s*,?', r'\1', re.sub(r'(?m)^(\s*aws\s*=\s*)"[^"]*"', r'\1{ source = "hashicorp/aws" }', x), flags=re.S) if k == 'required_providers' else None)
                return b
            if k == 'provider' and l == ['aws']:
                gone = ('profile', 'shared_credentials_file', 'shared_credentials_files', 'shared_config_files', 'access_key', 'secret_key', 'token', 'allowed_account_ids', 'forbidden_account_ids', 'version')
                return hcl.drop(b, lambda k, l, _: k in ('assume_role', 'assume_role_with_web_identity', 'endpoints') or k == 'dynamic' and l[:1] == ['assume_role'] or k == '=' and l[0] in gone)

        s = hcl.replace(s, body)
        s = hcl.drop(s, lambda k, l, _: k == 'import')
        s = s.replace('path.root', 'path.module').replace('path.cwd', 'path.module')
        if s != old:
            open(f, 'w').write(s)


def edit_data(d):
    """Puts data sources off until apply. Then nothing is read, and what depends on them is simply not known"""
    mark = d + '/zz_survey_defer.tf'
    if os.path.exists(mark):
        return
    n = 0
    for f in tf(d):
        s = read(f)

        def body(k, l, b):
            nonlocal n
            if k == 'data' and l and l[0] not in KEEP:
                n += 1
                return '\n  depends_on = [terraform_data.zz_survey_defer]\n' + hcl.drop(b, lambda k, l, _: k == '=' and l == ['depends_on']) + '\n'

        t = hcl.replace(s, body)
        if t != s:
            open(f, 'w').write(t)
    open(mark, 'w').write('resource "terraform_data" "zz_survey_defer" {}\n' if n else '')


def wrapper(repo, d, w, v, region):
    text = '\n'.join(read(f) for f in tf(d))
    given = {}
    files = [f for f in glob.glob(glob.escape(d) + '/*') if re.search(r'\.tfvars(\.|$)|tfvars\.(example|sample)', f)]
    files.sort(key=lambda f: (not f.endswith('/terraform.tfvars'), '.auto.' not in f, f))
    if files:
        given = hcl.attrs(read(files[0]))
    args, filled = [], []
    for k, l, _, a, b, _ in hcl.items(text):
        if k != 'variable' or not l:
            continue
        at = hcl.attrs(text[a:b])
        if l[0] in given:
            args.append(f'  {l[0]} = {given[l[0]]}')
        elif 'default' not in at:
            filled.append(l[0])
            args.append(f'  {l[0]} = {value(l[0], at.get("type"), region)}')
    os.makedirs(w)
    open(w + '/main.tf', 'w').write(f'''terraform {{
  required_providers {{
    aws = {{
      source  = "hashicorp/aws"
      version = "~> {v}.0"
    }}
  }}
}}
provider "aws" {{ region = "{region}" }}
resource "terraform_data" "u" {{}}
module "m" {{
  source = "{os.path.relpath(d, w)}/"
''' + '\n'.join(args) + '\n}\n')
    return v, bool(files), filled


def first_error(out):
    m = re.findall(r'Error: ([^\n]*)', out)
    return [x[:160] for x in m[:4]]


def one(repo, name, d, i, v, region):
    w = f'{repo}/zz_survey_{i}'
    r = dict(repo=name, dir=os.path.relpath(d, repo), stage='init')
    t0 = time.time()
    r['aws'], r['tfvars'], r['filled'] = wrapper(repo, d, w, v, region)
    with init_lock:
        c, out = run(['terraform', 'init', '-no-color'], w, 150)
    r['t_init'] = round(time.time() - t0, 1)
    if c:
        r['error'] = first_error(out) or [out[-200:]]
        return r
    mods = json.loads(read(w + '/.terraform/modules/modules.json') or '{"Modules":[]}')['Modules']
    for m in mods:
        if m['Dir'] != '.':
            edit_data(os.path.normpath(os.path.join(w, m['Dir'])))
    r['stage'] = 'plan'
    made = 0
    for _ in range(3):
        c, out = run([HERE + '/plan.sh', w], w, 240)
        lost = set(re.findall(r'(?:no file exists at|open|stat|could not find file|unable to read file) "?([^\s":]+\.(?:zip|jar|js|py|json|txt|sh|yaml|yml|pub|pem|tpl|tftpl))"?', out))
        if not c or not lost:
            break
        for f in lost:
            f = os.path.normpath(os.path.join(w, f))
            if f.startswith(repo + '/') and not os.path.exists(f):
                os.makedirs(os.path.dirname(f), exist_ok=True)
                open(f, 'w').write('{}' if f.endswith('.json') else 'placeholder')
                made += 1
    r['made'] = made
    r['error'] = first_error(out) if c else []
    r['t_plan'] = round(time.time() - t0 - r['t_init'], 1)
    if not os.path.exists(w + '/plan.json') or os.path.getsize(w + '/plan.json') < 50:
        r['error'] = r['error'] or [out[-200:]]
        return r
    plan = json.loads(read(w + '/plan.json'))
    rc = {x['address']: x for x in plan.get('resource_changes', []) if x['mode'] == 'managed' and x['type'].startswith('aws_')}
    r.update(stage='checked', errored=bool(plan.get('errored')), resources=len(rc), types=sorted({x['type'] for x in rc.values()}))
    # The version before the survey, to count what it got wrong
    run(['sh', '-c', f'"{TFPF}-old" -C . --plan plan.json --format json > old.json 2> /dev/null'], w, 120)
    try:
        r['old'] = json.loads(read(w + '/old.json'))['findings']
    except ValueError:
        r['old'] = None
    t = time.time()
    c, _ = run(['sh', '-c', f'"{TFPF}" -C . --plan plan.json --format json > out.json 2> err.txt'], w, 120)
    r['t_check'], r['exit'] = round(time.time() - t, 2), c
    try:
        o = json.loads(read(w + '/out.json'))
    except ValueError:
        r['crash'] = read(w + '/err.txt')[-600:]
        r['pack'] = pack(repo, w, mods)
        return r
    r['rules'] = o['rulesChecked']
    r['findings'] = []
    for f in o['findings']:
        x = rc.get(f['address'], {}).get('change', {})
        src = read(os.path.join(w, f['file'])) if f['file'] else ''
        ls = src.split('\n')
        at = max(f['line'] - 1, 0)
        top = next((j for j in range(at, -1, -1) if re.match(r'(resource|module)\s', ls[j])), at) if src else 0
        r['findings'].append(dict(sev=f['severity'], unsure=f['unsure'], rule=f['rule'], address=f['address'], file=os.path.relpath(os.path.join(w, f['file']), repo) if f['file'] else '', line=f['line'],
                                  message=f['message'], after=json.dumps(x.get('after'))[:2500], unknown=json.dumps(x.get('after_unknown'))[:1500], src='\n'.join(ls[top:top + 70])[:3500] if src else ''))
    if r['findings'] or r['old']:
        r['pack'] = pack(repo, w, mods)
    return r


def pack(repo, w, mods):
    """What the tool read, to try a fix without another survey: [directory, .tar.xz]"""
    ds = {w} | {os.path.normpath(os.path.join(w, m['Dir'])) for m in mods}
    fs = {f for d in ds for f in glob.glob(glob.escape(d) + '/*.tf')} | {w + x for x in ('/plan.json', '/.terraform.lock.hcl', '/.terraform/modules/modules.json')}
    b = io.BytesIO()
    with tarfile.open(fileobj=b, mode='w:xz') as t:
        for f in sorted(fs):
            if os.path.isfile(f) and not os.path.islink(f) and f.startswith(repo + '/'):
                t.add(f, os.path.relpath(f, repo))
    b = b.getvalue()
    return [os.path.relpath(w, repo), base64.b64encode(b).decode() if len(b) < 600000 else '']


def survey(name, info):
    work = f'{HOME}/work/' + hashlib.sha1(name.encode()).hexdigest()[:12]
    c, out = run(['git', 'clone', '-q', '--depth=1', '--no-tags', BASE + name, work], HOME, 180)
    if c:
        return [dict(repo=name, stage='clone', error=[out[-150:]])]
    try:
        rs = [d for d in roots(work) if about(d, set())]
        n = LIMITS.get(name, 6)
        pick = sorted(random.Random(name).sample(rs, n)) if len(rs) > n else rs
        res = [dict(repo=name, stage='repo', roots=len(rs), kind=info['kind'])]
        if not pick:
            return res
        majors = {d: major('\n'.join(read(f) for f in tf(d))) for d in pick}
        regions = re.findall(r'\b(?:us|eu|ap|sa|ca|af|me)-(?:gov-)?(?:north|south|east|west|central|northeast|northwest|southeast|southwest)-[1-9]\b', '\n'.join(read(f) for d in pick for f in tf(d) + glob.glob(glob.escape(d) + '/*.tfvars')))
        region = max(sorted(set(regions)), key=regions.count) if regions else 'us-east-1'
        for d, _, fs in os.walk(work):
            if any(f.endswith('.tf') for f in fs):
                edit_repo(d)
        for i, d in enumerate(pick):
            try:
                res.append(dict(one(work, name, d, i, majors[d], region), kind=info['kind']))
            except Exception as e:
                res.append(dict(repo=name, dir=os.path.relpath(d, work), stage='script', error=[repr(e)[:300]], kind=info['kind']))
        return res
    finally:
        shutil.rmtree(work, ignore_errors=True)


if __name__ == '__main__':
    repos, shard, shards, TFPF, out = json.load(open(sys.argv[1])), int(sys.argv[2]), int(sys.argv[3]), os.path.abspath(sys.argv[4]), sys.argv[5]
    end = time.time() + float(os.environ.get('SURVEY_MINUTES', '300')) * 60
    os.makedirs(HOME + '/cache', exist_ok=True)
    os.makedirs(HOME + '/work', exist_ok=True)
    repos = {n: v for n, v in repos.items() if int(hashlib.sha1(n.encode()).hexdigest(), 16) % int(os.environ.get('SAMPLE') or 1) == 0}
    mine = sorted(repos, key=lambda n: hashlib.sha1(n.encode()).hexdigest())[shard::shards]
    done = 0
    with cf.ThreadPoolExecutor(3) as pool, open(out, 'w') as h:
        def job(n):
            return survey(n, repos[n]) if time.time() < end else []
        for rs in pool.map(job, mine):
            done += 1
            for r in rs:
                h.write(json.dumps(r) + '\n')
            h.flush()
            print(f'{done}/{len(mine)}', flush=True)
