# unimp.py REV OUTDIR LIST : drop unused imports; names ending '!' become cfg(test)
import re,sys,subprocess,os
REV,OUT,LST=sys.argv[1:4]
B='crates/gameplay/dispatch/src/gameplay_transport/'
def show(p):
    r=subprocess.run(['git','show',REV+':'+p],capture_output=True,text=True); return r.stdout if r.returncode==0 else None
ST=re.compile(r'(?m)^(?P<at>(?:[ \t]*#\[[^\n]*\]\n)*)(?P<in>[ \t]*)(?P<vis>pub(?:\([^)]*\))? )?use (?P<b>[^;]+);[ \t]*\n')
def parse(s,i,base):
    # item list until '}' or end
    items=[]
    while True:
        while i<len(s) and s[i] in ' \n\t,': i+=1
        if i>=len(s) or s[i]=='}': return items,i
        st=i
        while i<len(s) and s[i] not in ',{}': i+=1
        if i<len(s) and s[i]=='{':
            pre=s[st:i].strip(); sub,i=parse(s,i+1,base); i+=1
            items.append([pre,sub,base+st])
        else: items.append([re.sub(r'\s+',' ',s[st:i].strip()),None,base+st])
def pr(items):
    return ', '.join(p if s is None else (p+'{'+pr(s)+'}') for p,s,_ in items)
def simp(items):
    o=[]
    for p,s,x in items:
        if s is not None:
            s=simp(s)
            if not s: continue
            if len(s)==1:
                q,t,_=s[0]
                if q=='self' : o.append([p[:-2],None,x]); continue
                if not q.startswith('self as'):
                    o.append([p+q,t,x]); continue
        o.append([p,s,x])
    return o

D='0123456789abcdefghijklmnopqrstuvwxyz'
def b36(n):
    s=''
    while True:
        s=D[n%36]+s;n//=36
        if not n:return s
def files():
    return sorted(x[len(B):] for x in subprocess.check_output(['git','ls-tree','-r','--name-only',REV,B],text=True).splitlines() if x.endswith('.rs'))
def leaves(s):
    o=[]
    def w(it):
        for q,sub,x in it:
            if sub is None:o.append((s.count('\n',0,x)+1,q))
            else:w(sub)
    for m in ST.finditer(s):w(parse(m['b'],0,m.start('b'))[0])
    return o
if OUT=='enc':
    fs=files();r=[]
    for l in open(LST):
        f=l.split(' ')[0];lv=leaves(show(B+f));c=[]
        for m in re.finditer(r' (\d+):(.*?)(?= \d+:|$)',l.rstrip('\n')):
            for t in m[2].split(','):
                k=(int(m[1]),re.sub(r'\s+',' ',t.rstrip('!').strip()))
                if k in lv:c.append(b36(lv.index(k))+('!' if t.endswith('!') else ''))
                else:print('MISS',f,k)
        r.append(b36(fs.index(f))+':'+','.join(c))
    print(' '.join(r));sys.exit()
if LST.endswith('.enc'):
    fs=files();o=[]
    for e in open(LST).read().split():
        a,c=e.split(':');f=fs[int(a,36)];lv=leaves(show(B+f));g=[]
        for x in c.split(','):
            n,q=lv[int(x.rstrip('!'),36)];g.append('%d:%s%s'%(n,q,'!' if x.endswith('!') else ''))
        o.append(f+' '+' '.join(g))
    LST=LST[:-4]+'.dec';open(LST,'w').write('\n'.join(o)+'\n')
miss=0; n=0
for l in open(LST):
    f=l.split(' ')[0]; 
    want={}
    for m in re.finditer(r' (\d+):(.*?)(?= \d+:|$)',l.rstrip('\n')):
        for t in m[2].split(','):
            want[(int(m[1]),re.sub(r'\s+',' ',t.rstrip('!').strip()))]=t.endswith('!')
    p=B+f if not f.startswith('crates/') else f
    s=show(p)
    if s is None: print('NOFILE',f); continue
    done=set()
    def rep(m):
        b=m['b']
        if '//' in b or '/*' in b: return m[0]
        items,_=parse(b,0,m.start('b'))
        keep_t=False
        def filt(it,mode):
            r=[]
            for q,sub,x in it:
                if sub is not None: r.append([q,filt(sub,mode),x]); continue
                k=(s.count('\n',0,x)+1,q)
                hit=k in want
                if hit: done.add(k)
                if mode=='keep' and not hit: r.append([q,None,x])
                if mode=='test' and hit and want[k]: r.append([q,None,x])
            return r
        a=simp(filt(items,'keep')); t=simp(filt(items,'test'))
        if a and pr(a)==pr(simp(items)) : return m[0]
        o=''
        v=m['vis'] or ''
        if a: o+=m['at']+m['in']+v+'use '+pr(a)+';\n'
        if t: o+=m['at']+m['in']+'#[cfg(test)]\n'+m['in']+v+'use '+pr(t)+';\n'
        return o
    r=ST.sub(rep,s)
    for k in want:
        if k not in done: print('MISS',f,k); miss+=1
    n+=len(done)
    if r!=s:
        q=OUT+'/'+p; os.makedirs(os.path.dirname(q),exist_ok=True); open(q,'w').write(r)
print('done',n,'miss',miss)
