#!/usr/bin/env python3
# Token/time stats over Claude Code session logs of this project (~/.claude/projects/*element-rust*|*lattice*).
# Usage: python3 -I tools/session-stats.py   (W9 measures the workflow with it; read-only)
def part1():
    import json, glob, os, re, collections
    from datetime import datetime
    roots=[d for d in glob.glob(os.path.expanduser('~/.claude/projects/*')) if re.search(r'element-rust|lattice',d)]
    files=[]
    for r in roots: files+=glob.glob(r+'/**/*.jsonl',recursive=True)
    def ts(s): return datetime.fromisoformat(s.replace('Z','+00:00'))
    chk=collections.Counter(); chkwall=collections.Counter()
    haiku_cost_over=0; haiku_cost=0; haiku_turns_over=0; haiku_turns=0
    readfiles=collections.Counter(); bigres=[]; grepsz=[]
    perchecks=[]; subctx=[]
    for f in files:
      sub='subagents' in f
      pend={}; seen=set(); nchk=0; model=''; ctx=0
      for l in open(f):
        try:e=json.loads(l)
        except:continue
        m=e.get('message') or {}; t=e.get('timestamp'); t=ts(t) if t else None
        if e.get('type')=='assistant':
          model=m.get('model') or model
          u=m.get('usage') or {}
          if u and m.get('id') not in seen and 'haiku' in model:
            seen.add(m.get('id'))
            c_=u.get('input_tokens',0)+u.get('cache_read_input_tokens',0)+u.get('cache_creation_input_tokens',0)
            ctx=max(ctx,c_)
            cost=(u.get('input_tokens',0)+5*u.get('output_tokens',0)+.1*u.get('cache_read_input_tokens',0)+1.25*u.get('cache_creation_input_tokens',0))/1e6
            haiku_cost+=cost; haiku_turns+=1
            if c_>100000: haiku_cost_over+=cost; haiku_turns_over+=1
          for c in m.get('content') or []:
            if isinstance(c,dict) and c.get('type')=='tool_use':
              pend[c['id']]=(t,c['name'],c.get('input',{}))
        elif e.get('type')=='user' and isinstance(m.get('content'),list):
          for c in m['content']:
            if isinstance(c,dict) and c.get('type')=='tool_result' and c.get('tool_use_id') in pend:
              t0,n,inp=pend.pop(c['tool_use_id']); s=c.get('content'); s=s if isinstance(s,str) else json.dumps(s)
              w=(t-t0).total_seconds() if t and t0 else 0
              if n=='Read': readfiles[inp.get('file_path','')]+=1
              if n=='Bash':
                cmd=inp.get('command','')
                if 'tools/check' in cmd and 'ownership' not in cmd:
                  nchk+=1
                  if 'exit 75' in s or 'busy' in s.lower(): k='lock-busy(75)'
                  elif re.search(r'error\[E\d+|error: could not compile|^error',s,re.M): k='compile error'
                  elif s.startswith('FAIL clippy') or 'FAIL clippy' in s[:50]: k='clippy fail'
                  elif 'FAIL test' in s[:50]: k='test fail'
                  elif 'FAIL fmt' in s[:50]: k='fmt'
                  elif 'FAIL' in s[:50]: k='FAIL '+s[5:20]
                  elif re.search(r'FAILED|panicked|test result: FAILED|failed',s): k='test fail'
                  elif re.search(r'\bOK\b',s): k='ok'
                  elif 'timed out' in s.lower() or 'timeout' in s.lower(): k='timeout'
                  elif 'fmt' in s.lower() or 'rustfmt' in s.lower() or 'Diff in' in s: k='fmt'
                  else: k='other'
                  chk[k]+=1; chkwall[k]+=w
                  if k=='other' and chk[k]<6: print('OTHER:',s[:200].replace('\n','|'))
                if re.search(r'\b(grep|rg)\b',cmd): grepsz.append(len(s))
              bigres.append((len(s),n,(inp.get('command') or inp.get('file_path') or '')[:90]))
      if sub: perchecks.append(nchk); subctx.append(ctx)
    print("tools/check outcomes (count, wall h):")
    for k,v in chk.most_common(): print(f"  {k:15}{v:6}{chkwall[k]/3600:8.1f}h")
    print(f"haiku cost {haiku_cost:.0f}$, of which turns with ctx>100k {haiku_cost_over:.0f}$ ({haiku_turns_over}/{haiku_turns} turns)")
    import statistics
    print("subagent checks/session: median",statistics.median(perchecks),"p90",sorted(perchecks)[int(.9*len(perchecks))],"max",max(perchecks))
    print("subagent max ctx: median",statistics.median(subctx)//1000,"k  >100k:",sum(1 for c in subctx if c>100000),"/",len(subctx))
    grepsz.sort(); print("grep results: n",len(grepsz),"median",grepsz[len(grepsz)//2],"p95",grepsz[int(.95*len(grepsz))],"sum>10KB MB",sum(g for g in grepsz if g>10000)/1e6)
    print("most read files:"); 
    for p,n in readfiles.most_common(15): print(f"  {n:5} {p.replace('/home/guerin/Desktop/','')}")
    bigres.sort(reverse=True); print("largest tool results:")
    for b in bigres[:10]: print(" ",b)
def part2():
    import json, glob, os, re, collections
    roots=[d for d in glob.glob(os.path.expanduser('~/.claude/projects/*')) if re.search(r'element-rust|lattice',d)]
    files=[]
    for r in roots: files+=glob.glob(r+'/**/*.jsonl',recursive=True)
    P={'opus':(5,25,.5,6.25),'haiku':(1,5,.1,1.25),'sonnet':(3,15,.3,3.75)}
    split=collections.Counter(); band=collections.Counter()
    for f in files:
      sub='subagents' in f; seen=set(); model=''
      for l in open(f):
        try:e=json.loads(l)
        except:continue
        if e.get('type')!='assistant':continue
        m=e.get('message') or {}; model=m.get('model') or model; u=m.get('usage') or {}
        if not u or m.get('id') in seen: continue
        seen.add(m.get('id'))
        fm=next((k for k in P if k in model),'opus'); p=P[fm]
        i,o,cr,cw=u.get('input_tokens',0),u.get('output_tokens',0),u.get('cache_read_input_tokens',0),u.get('cache_creation_input_tokens',0)
        key=('sub' if sub else 'main')+'/'+fm
        split[key,'input']+=i*p[0]/1e6; split[key,'output']+=o*p[1]/1e6; split[key,'cache_read']+=cr*p[2]/1e6; split[key,'cache_write']+=cw*p[3]/1e6
        ctx=i+cr+cw; b='<50k' if ctx<5e4 else '50-100k' if ctx<1e5 else '100-200k' if ctx<2e5 else '200k+'
        band[key,b]+=(i*p[0]+o*p[1]+cr*p[2]+cw*p[3])/1e6
    for key in sorted({k for k,_ in split}):
      print(key, {c:round(split[key,c]) for c in ['input','output','cache_read','cache_write']}, 'by ctx band:',{b:round(band[key,b]) for b in ['<50k','50-100k','100-200k','200k+']})
part1(); part2()
