"""Values in a plan against the constraints of the AWS API model (length, range, pattern, enum). table.json: resource -> path -> constraint"""
import json,os,re
T=json.load(open(os.path.join(os.path.dirname(os.path.abspath(__file__)),'api_table.json')))
RX={}
def rx(p):
    if p not in RX:
        q=p
        for a,b in ((r'\p{L}',r'^\W\d_'),(r'\p{Z}',r'\s'),(r'\p{S}',r'\W'),(r'\p{N}',r'\d'),(r'\p{P}',r'\W'),(r'\p{M}',''),(r'\p{Alnum}','a-zA-Z0-9'),(r'\p{Print}',r'\x20-\x7e'),(r'\p{Graph}',r'\x21-\x7e'),(r'\p{ASCII}',r'\x00-\x7f')): q=q.replace(a,b) if a!=r'\p{L}' else q.replace(a,r'a-zA-Z\u00c0-\uffff')
        try: RX[p]=None if r'\p' in q or r'\P' in q else re.compile(q)
        except re.error: RX[p]=None
    return RX[p]
def one(v,c):
    if v is None or v=='' : return
    if isinstance(v,bool): return
    if isinstance(v,(int,float)):
        if 'pattern' in c or 'enum' in c: return
        if 'max' in c and v>c['max']: return 'max'
        if 'min' in c and v<c['min'] and v not in(0,-1): return 'min'
    elif isinstance(v,str):
        if 'enum' in c: return None if v in c['enum'] else 'enum'
        if 'max' in c and len(v)>c['max']: return 'max'
        if 'min' in c and len(v)<c['min']: return 'min'
        if 'pattern' in c:
            r=rx(c['pattern'])
            if r and not r.fullmatch(v) : return 'pattern'
def walk(o,p):
    if not p: yield o; return
    if isinstance(o,list):
        for x in o: yield from walk(x,p)
    elif isinstance(o,dict) and p[0] in o: yield from walk(o[p[0]],p[1:])
def check(rc):
    seen=0
    out=[]
    for x in rc:
        a=x['change'].get('after')
        if x['mode']!='managed' or not isinstance(a,dict) or x['change']['actions'] in(['no-op'],['delete'],['read']): continue
        for p,e in T.get(x['type'],{}).items():
            for v in walk(a,p.split('.')):
                if v is None or v=='' or v==[]: continue
                seen+=1
                if isinstance(v,list):
                    c=e['c']
                    if e['size']:
                        if 'max' in c and len(v)>c['max']: out.append((x['address'],x['type'],p,'max',f'{len(v)} items'))
                        continue
                    for y in v:
                        k=one(y,c)
                        if k: out.append((x['address'],x['type'],p,k,y))
                elif isinstance(v,dict): continue
                elif not e['size']:
                    k=one(v,e['c'])
                    if k: out.append((x['address'],x['type'],p,k,v))
    return seen,out
if __name__=='__main__':
    import sys
    n=0
    for f in sys.argv[1:]:
        s,o=check(json.load(open(f)).get('resource_changes',[])); n+=s
        for x in o: print(os.path.basename(f),x[1],x[2],x[3],repr(x[4])[:100],json.dumps(T[x[1]][x[2]]['c'])[:160],T[x[1]][x[2]]['api'])
    print(n,'values')
