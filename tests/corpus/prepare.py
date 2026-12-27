"""Makes the examples of the modules use the local copies of each other. prepare.py <folder with the modules>"""
import glob
import re
import sys

root = sys.argv[1]
for f in glob.glob(root + '/**/*.tf', recursive=True):
    s = open(f).read()

    def local(m):
        t = m.group(0)
        g = re.search(r'source\s*=\s*"terraform-aws-modules/([^/"]+)/aws(//[^"]+)?"', t)
        if not g:
            return t
        t = t.replace(g.group(0), f'source = "{root}/terraform-aws-{g.group(1)}{(g.group(2) or "")[1:]}"')
        return re.sub(r'\n\s*version\s*=\s*"[^"]*"', '', t, count=1)

    n = re.sub(r'\nmodule "[^"]+" \{\n(?:.*\n)*?\}', local, s)
    if n != s:
        open(f, 'w').write(n)
# The Lambda module runs this script during plan. Nothing is packaged here
open(root + '/terraform-aws-lambda/package.py', 'w').write('''import json, sys
json.load(sys.stdin)
print(json.dumps({"filename": "builds/x.zip", "build_plan": "{}", "build_plan_filename": "builds/x.plan.json", "timestamp": "0", "was_missing": "false"}))
''')
