"""Puts the provider from the Registry into Terraform projects of other people, the way the README says, and compares plan before and after.

  try.py <projects.json> <shard> <shards> <output.jsonl>

As survey.py: started as a user without rights or credentials, and terraform plan has no network (plan2.sh). Never applies anything.
"""
import glob
import hashlib
import json
import os
import re
import shutil
import sys
import time

import hcl
import survey as S

SNIPPET = '''terraform {
  required_providers {
    preflight = { source = "badmintoncryer/preflight" }
  }
}

data "preflight_check" "this" {}
'''
BAD = {
    'tg': ('health_check.timeout 20 is not smaller', 'resource "aws_lb_target_group" "zz_bad" {\n  name        = "bad"\n  port        = 80\n  protocol    = "HTTP"\n  target_type = "ip"\n  vpc_id      = "vpc-0123456789abcdef0"\n  health_check {\n    interval = 10\n    timeout  = 20\n  }\n}\n'),
    'acm': ('domain_name is 85 characters', 'resource "aws_acm_certificate" "zz_bad" {\n  domain_name       = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb.example.com"\n  validation_method = "DNS"\n}\n'),
    'ecs': ('1024', 'resource "aws_ecs_task_definition" "zz_bad" {\n  family                   = "bad"\n  requires_compatibilities = ["FARGATE"]\n  network_mode             = "awsvpc"\n  cpu                      = 256\n  memory                   = 512\n  container_definitions    = jsonencode([{ name = "a", image = "busybox", cpu = 1024 }])\n}\n'),
}


def write(f, s):
    with open(f, 'w', encoding='utf8') as h:
        h.write(s)


def strip(d):
    """Only takes out what needs the owner's account. Versions, the lock file and the variables stay as they are"""
    for f in S.tf(d):
        s = old = S.read(f)

        def body(k, l, b):
            if k == 'terraform':
                return hcl.drop(b, lambda k, l, _: k in ('backend', 'cloud') or k == '=' and l == ['required_version'])
            if k == 'provider' and l == ['aws']:
                gone = ('profile', 'shared_credentials_file', 'shared_credentials_files', 'shared_config_files', 'access_key', 'secret_key', 'token', 'allowed_account_ids', 'forbidden_account_ids')
                return hcl.drop(b, lambda k, l, _: k in ('assume_role', 'assume_role_with_web_identity', 'endpoints') or k == 'dynamic' and l[:1] == ['assume_role'] or k == '=' and l[0] in gone)

        s = hcl.drop(hcl.replace(s, body), lambda k, l, _: k == 'import')
        if s != old:
            write(f, s)


def plan(w, name='plan.log'):
    t = time.time()
    c, out = S.run([S.HERE + '/plan2.sh', w], w, 260)
    return c, round(time.time() - t, 1), re.sub(r'\x1b\[[0-9;]*m', '', out)


def init(w):
    t = time.time()
    c, out = S.run(['terraform', 'init', '-no-color', '-input=false'], w, 200)
    return c, round(time.time() - t, 1), out


def norm(out):
    """The lines of a plan that do not depend on time or order"""
    ls = [re.sub(r'after \d+s|\[id=[^\]]*\]', '', l).rstrip() for l in out.split('\n')]
    return [l for l in ls if l and not re.search(r'(Reading|Refreshing state|Still reading|Read complete)', l)]


def one(repo, name, d):
    w = os.path.join(repo, d)
    r = dict(repo=name, dir=d)
    text = '\n'.join(S.read(f) for f in S.tf(w))
    files = [f for f in glob.glob(glob.escape(w) + '/*') if re.search(r'\.tfvars(\.|$)|tfvars\.(example|sample)', f)]
    files.sort(key=lambda f: (not f.endswith('/terraform.tfvars'), '.auto.' not in f, f))
    if files and not files[0].endswith('/terraform.tfvars') and '.auto.' not in files[0]:
        shutil.copy(files[0], w + '/zz_try.auto.tfvars')
    r['lock'] = os.path.exists(w + '/.terraform.lock.hcl')
    c, r['t_init0'], out = init(w)
    if c:
        return dict(r, stage='init', error=out[-600:])
    mods = json.loads(S.read(w + '/.terraform/modules/modules.json') or '{"Modules":[]}')['Modules']
    for m in {os.path.normpath(os.path.join(w, m['Dir'])) for m in mods} | {w}:
        S.edit_data(m)
    c, _, out = plan(w)
    if c:
        return dict(r, stage='plan', error=S.first_error(out) or out[-400:])
    c, r['t0'], base = plan(w)
    c, t, base = plan(w)
    r['t0'] = min(r['t0'], t)
    r['summary0'] = re.findall(r'(?m)^Plan: .*|^No changes.*', base)
    r['resources'] = len(re.findall(r'(?m)^  # ', base))
    r['aws'] = re.findall(r'hashicorp/aws" \{\s*version\s*=\s*"([^"]*)"', S.read(w + '/.terraform.lock.hcl'))

    # The README's snippet as it is, in a file of its own
    write(w + '/preflight.tf', SNIPPET)
    c, r['t_init'], out = init(w)
    r['paste'] = c
    if c:
        r['paste_error'] = out[-900:]
        for f in S.tf(w):
            s = S.read(f)
            if f.endswith('/preflight.tf') or 'required_providers' not in s:
                continue
            n = hcl.replace(s, lambda k, l, b: hcl.replace(b, lambda k, l, x: '\n    preflight = { source = "badmintoncryer/preflight" }' + x if k == 'required_providers' else None) if k == 'terraform' else None)
            if n != s:
                write(f, n)
                break
        write(w + '/preflight.tf', 'data "preflight_check" "this" {}\n')
        c, r['t_init'], out = init(w)
        if c:
            return dict(r, stage='init2', error=out[-900:])
    r['installed'] = re.findall(r'Installed badmintoncryer/preflight.*', out)
    c, r['t1'], after = plan(w)
    if not c:
        c, t, after = plan(w)
        r['t1'] = min(r['t1'], t)
    r['exit'] = c
    a, b = norm(base), norm(after)
    r['new_lines'] = [l for l in b if l not in set(a)][:60]
    r['lost_lines'] = [l for l in a if l not in set(b)][:60] if not c else []
    r['summary1'] = re.findall(r'(?m)^Plan: .*|^No changes.*', after)
    r['check'] = re.findall(r'.*preflight_check.*', after)[:6]
    if c:
        r['out'] = after[-6000:]
    kind = sorted(BAD)[int(hashlib.sha1((name + d).encode()).hexdigest(), 16) % 3]
    r['bad'] = kind
    write(w + '/zz_bad.tf', BAD[kind][1])
    x, r['t_bad'], out = plan(w)
    r['bad_exit'], r['bad_found'], r['bad_out'] = x, BAD[kind][0] in out, out[-2500:]
    # The same mistake without the check, to know that it is the check that finds it
    os.rename(w + '/preflight.tf', w + '/preflight.off')
    r['bad_exit0'], _, out = plan(w)
    if r['bad_exit0']:
        r['bad_error0'] = S.first_error(out)
    return dict(r, stage='done')


if __name__ == '__main__':
    todo, shard, shards = json.load(open(sys.argv[1])), int(sys.argv[2]), int(sys.argv[3])
    os.makedirs(S.HOME + '/cache', exist_ok=True)
    os.makedirs(S.HOME + '/work', exist_ok=True)
    with open(sys.argv[4], 'w') as h:
        for i, (name, d) in enumerate(todo[shard::shards]):
            work = f'{S.HOME}/work/' + hashlib.sha1((name + d).encode()).hexdigest()[:12]
            c, out = S.run(['git', 'clone', '-q', '--depth=1', '--no-tags', S.BASE + name, work], S.HOME, 180)
            try:
                if c:
                    r = dict(repo=name, dir=d, stage='clone', error=out[-150:])
                else:
                    for x, _, fs in os.walk(work):
                        if any(f.endswith('.tf') for f in fs):
                            strip(x)
                    r = one(work, name, d)
            except Exception as e:
                r = dict(repo=name, dir=d, stage='script', error=repr(e)[:300])
            h.write(json.dumps(r) + '\n')
            h.flush()
            print(i + 1, r['stage'] if '-v' not in sys.argv else r, flush=True)
            if '-k' not in sys.argv:
                shutil.rmtree(work, ignore_errors=True)
