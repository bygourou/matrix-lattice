import os, re, json
from collections import defaultdict

CRATES = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "crates")
TOP = {"app","display_prefs","drive","extensions","host","i18n","keymap","message_ref","model","permalink","presence","screens","theme","widgets"}
EXT_ROOTS = {
    "ui_kit": [],
    "ui_extras": ["screens"],
    "ui_screens_misc": ["screens"],
    "ui_screens_settings": ["screens"],
    "ui_screens_room": ["screens"],
    "ui_screens_nav": ["screens"],
}
EXT_FILES = {"mod","w10","w6","w7","w8"}
WSUB = {"autocomplete","composer","emoji_picker","media","rich_text","virtual_list"}

def ui_crates():
    out = []
    for name in sorted(os.listdir(CRATES)):
        src = os.path.join(CRATES, name, "src")
        if name.startswith("ui") and os.path.isdir(src):
            out.append((name, src))
    return out

LOCAL_TOPS = {}
for _name, _src in ui_crates():
    tops = set()
    for e in os.listdir(_src):
        if e == "lib.rs": continue
        if e.endswith(".rs"): tops.add(e[:-3])
        elif os.path.isdir(os.path.join(_src, e)): tops.add(e)
    LOCAL_TOPS[_name] = tops

def logical_prefix(crate, top):
    if crate in ("ui", "ui-kit"):
        return [top]
    return ["screens", top]

def mod_path(crate, relsrc):
    p = relsrc[:-3].split("/")
    if p[-1] == "mod": p = p[:-1]
    if p and p[-1] == "lib": p = []
    if not p: return []
    if crate in ("ui", "ui-kit"):
        return p
    return ["screens"] + p

def unit_for(path):
    if not path: return "lib"
    a = path[0]
    if a not in TOP: return None
    if a == "screens":
        return "screens/"+path[1] if len(path) >= 2 else "screens/mod"
    if a == "extensions":
        if len(path) >= 2 and path[1] in EXT_FILES and path[1] != "mod":
            return "extensions/"+path[1]
        return "extensions"
    if a == "widgets":
        if len(path) >= 2 and path[1] in WSUB:
            return "widgets/"+path[1]
        return "widgets"
    return a

def unit_prefix(path):
    if not path: return []
    a = path[0]
    if a == 'screens': return path[:2] if len(path)>=2 else path
    if a == 'extensions': return path[:2] if len(path)>=2 and path[1] in EXT_FILES and path[1] != 'mod' else ['extensions']
    if a == 'widgets': return path[:2] if len(path)>=2 and path[1] in WSUB else ['widgets']
    return [a]

def item_of(full):
    rem = full[len(unit_prefix(full)):]
    if not rem: return '*'
    out = []
    for seg in rem:
        out.append(seg)
        if seg[0].isupper(): break
    return '::'.join(out)

def all_files():
    out = []
    for crate, src in ui_crates():
        for dp, dn, fn in os.walk(src):
            for f in fn:
                if f.endswith(".rs"):
                    full = os.path.join(dp, f)
                    relsrc = os.path.relpath(full, src)
                    rel = os.path.relpath(full, CRATES)
                    out.append((rel, crate, relsrc))
    return sorted(out)

def strip_comment(line):
    in_str = False; esc = False; i = 0
    while i < len(line):
        c = line[i]
        if in_str:
            if esc: esc = False
            elif c == '\\': esc = True
            elif c == '"': in_str = False
        else:
            if c == '"': in_str = True
            elif c == '/' and i+1 < len(line) and line[i+1] == '/':
                return line[:i]
        i += 1
    return line

def strip_str(code):
    return re.sub(r'"(?:\\.|[^"\\])*"', '""', code)

def split_top(s, sep=','):
    parts=[]; depth=0; cur=''
    for c in s:
        if c == '{': depth += 1
        elif c == '}': depth -= 1
        if c == sep and depth == 0:
            parts.append(cur); cur=''
        else:
            cur += c
    if cur.strip(): parts.append(cur)
    return parts

def expand_use(expr):
    """return list of (raw_path, alias_or_None)"""
    expr = expr.strip()
    if not expr: return []
    res = []
    for part in split_top(expr):
        part = part.strip()
        if not part: continue
        if '{' in part:
            base, rest = part.split('{', 1)
            base = base.strip()
            if base.endswith('::'): base = base[:-2]
            rest = rest.rsplit('}', 1)[0]
            for sub, al in expand_use(rest):
                if sub == 'self':
                    res.append((base, al if al else 'SELF'))
                elif sub.startswith('self::'):
                    res.append((base + '::' + sub[6:] if base else sub[6:], al))
                elif sub == '*':
                    res.append((base + '::*' if base else '*', None))
                else:
                    res.append(((base + '::' + sub) if base else sub, al))
        else:
            m = re.match(r'^(.*?)\s+as\s+(\w+)$', part)
            if m:
                res.append((m.group(1).strip(), m.group(2)))
            else:
                res.append((part.strip(), None))
    return res

def resolve(raw, mpath, crate):
    raw = raw.strip()
    if not raw: return []
    wildcard = raw.endswith('::*')
    if wildcard: raw = raw[:-3]
    segs = [s.strip() for s in raw.split('::') if s.strip()]
    if not segs: return []
    if segs[0] == 'crate':
        rest = segs[1:]
        if rest and rest[0] in LOCAL_TOPS.get(crate, set()):
            base = logical_prefix(crate, rest[0]); rest = rest[1:]
        elif rest and rest[0] == 'screens':
            base = ['screens']; rest = rest[1:]
        elif rest:
            base = [rest[0]]; rest = rest[1:]
        else:
            base = []; rest = []
    elif segs[0] == 'self':
        base = list(mpath); rest = segs[1:]
    elif segs[0] == 'super':
        i = 0
        while i < len(segs) and segs[i] == 'super': i += 1
        if i > len(mpath): return []
        base = list(mpath[:len(mpath)-i]); rest = segs[i:]
    elif segs[0] in EXT_ROOTS:
        base = list(EXT_ROOTS[segs[0]]); rest = segs[1:]
    else:
        return []
    full = base + rest
    if full == ['t']:
        full = ["i18n","t"]
    return [full]

def test_line_set(rel, lines):
    n = len(lines)
    if rel.endswith("tests.rs") or "/tests/" in rel:
        return set(range(1, n+1))
    res = set(); i = 0
    while i < n:
        if re.match(r'\s*#\[cfg\(test\)\]', lines[i]):
            d = 0; started = False; k = i
            while k < n:
                code = strip_str(strip_comment(lines[k]))
                d += code.count('{') - code.count('}')
                if '{' in code: started = True
                if started and d <= 0: break
                k += 1
            end = min(k, n-1)
            for x in range(i, end+1): res.add(x+1)
            i = end + 1; continue
        i += 1
    return res

def parse_file(rel, crate, mpath, unit):
    with open(os.path.join(CRATES, rel), encoding='utf-8') as f:
        lines = f.readlines()
    tset = test_line_set(rel, lines)
    n = len(lines)
    # line-level list of (target_unit, item, lineno, is_test)
    hits = []
    # alias stack entries: (name, full_path_list, depth)
    aliases = []
    stack = []
    depth = 0
    i = 0
    while i < n:
        line = strip_comment(lines[i])
        eff = mpath + [s[0] for s in stack]
        mmod = re.match(r'\s*(?:pub(?:\s*\([^)]*\))?\s+)?mod\s+([A-Za-z_][A-Za-z0-9_]*)\s*\{', line)
        if mmod:
            stack.append((mmod.group(1), depth))

        m = re.match(r'\s*(?:pub(?:\s*\([^)]*\))?\s+)?use\s+(.*)', line)
        if m:
            start = i
            buf = m.group(1); j = i
            while j < n and ';' not in buf:
                j += 1
                if j >= n: break
                buf += ' ' + strip_comment(lines[j])
            semi = buf.find(';')
            stmt = buf[:semi] if semi >= 0 else buf
            is_t = (start+1) in tset
            for raw, al in expand_use(stmt):
                for full in resolve(raw, eff, crate):
                    tu = unit_for(full)
                    if tu and tu != unit:
                        hits.append((tu, item_of(full), start+1, is_t))
                    # register alias
                    if full and full != ['*']:
                        name = al
                        if name == 'SELF':
                            name = full[-1] if full else None
                        elif name is None:
                            name = full[-1] if full else None
                        if al == 'SELF' or (al is None):
                            # binding by last segment
                            pass
                        if name and name not in ('self','super','crate','*'):
                            aliases.append((name, full, depth))
            i = j + 1
            continue
        else:
            is_t = (i+1) in tset
            # inline crate:: / super::
            for mm in re.finditer(r'\bcrate(?:::[A-Za-z_][A-Za-z0-9_]*)+', line):
                path = mm.group(0).split('::')[1:]
                if path == ['t']: path = ['i18n','t']
                tu = unit_for(path)
                if tu and tu != unit:
                    hits.append((tu, item_of(path), i+1, is_t))
            for mm in re.finditer(r'\bsuper(?:::[A-Za-z_][A-Za-z0-9_]*)+', line):
                parts = mm.group(0).split('::')
                k = 0
                while k < len(parts) and parts[k] == 'super': k += 1
                if k <= len(eff):
                    full = eff[:len(eff)-k] + parts[k:]
                    tu = unit_for(full)
                    if tu and tu != unit:
                        hits.append((tu, item_of(full), i+1, is_t))
            # alias usage: NAME::...
            # skip use lines already handled
            for name, full, d in aliases:
                mm = re.search(r'(?<![A-Za-z0-9_:])' + re.escape(name) + r'((?:::[A-Za-z_][A-Za-z0-9_]*)+)', line)
                if mm:
                    rest = mm.group(1)[2:].split('::')
                    if name == 't':
                        continue
                    fp = full + rest
                    tu = unit_for(fp)
                    if tu and tu != unit:
                        hits.append((tu, item_of(fp), i+1, is_t))
            # macro t!
            for name, full, d in aliases:
                if name == 't' and re.search(r'(?<![A-Za-z0-9_])t!\s*\(', line):
                    if unit != 'i18n':
                        hits.append(('i18n', 't!', i+1, is_t))
                    break
        code = strip_str(line)
        depth += code.count('{') - code.count('}')
        while stack and depth <= stack[-1][1]:
            stack.pop()
        while aliases and aliases[-1][2] > depth + (0 if stack else -1):
            # remove aliases declared deeper than current depth
            if aliases[-1][2] > depth:
                aliases.pop()
            else:
                break
        i += 1
    return hits, lines, tset

def main():
    linecounts = defaultdict(lambda: [0,0])
    edge_lines = defaultdict(set)
    edge_items = defaultdict(lambda: defaultdict(set))
    file_test = {}
    per_unit_hits = []
    for rel, crate, relsrc in all_files():
        mpath = mod_path(crate, relsrc)
        unit = unit_for(mpath)
        if unit is None: continue
        hits, lines, tset = parse_file(rel, crate, mpath, unit)
        file_test[rel] = tset
        linecounts[unit][0] += len(lines) - len(tset)
        linecounts[unit][1] += len(tset)
        for tu, item, ln, is_t in hits:
            k = (rel, ln)
            edge_lines[(unit,tu)].add(k)
            edge_items[(unit,tu)][item].add(k)
    out = {"edges": {}, "lines": {u: linecounts[u] for u in sorted(linecounts)}}
    for (a,b), s in sorted(edge_lines.items()):
        prod = sum(1 for rel,ln in s if ln not in file_test[rel])
        test = len(s) - prod
        top = sorted(((len(v), k) for k,v in edge_items[(a,b)].items()), reverse=True)
        out["edges"][a+" -> "+b] = {"count": len(s), "prod": prod, "test": test,
                                    "examples": sorted(s)[:3],
                                    "items": [[k,n] for n,k in top[:25]]}
    with open(os.environ.get('UIGRAPH_OUT','/tmp')+'/uigraph.json','w') as f: json.dump(out, f, indent=1)
    # dump per-line hits grouped by (unit, target_unit, rel, ln, item, is_test)
    with open(os.environ.get('UIGRAPH_OUT','/tmp')+'/uihits.tsv','w') as f:
        for rel, crate, relsrc in all_files():
            mpath = mod_path(crate, relsrc)
            unit = unit_for(mpath)
            if unit is None: continue
            hits, lines, tset = parse_file(rel, crate, mpath, unit)
            # dedup per (target,f line,item)
            seen=set()
            for tu, item, ln, is_t in hits:
                key=(tu,ln,item)
                if key in seen: continue
                seen.add(key)
                f.write(f"{unit}\t{tu}\t{rel}\t{ln}\t{'T' if is_t else 'P'}\t{item}\n")
    print("units:", len(linecounts), "pairs:", len(edge_lines))
    for k in sorted(out["edges"]):
        v = out["edges"][k]
        print(f"{v['count']:4d} (p{v['prod']:3d} t{v['test']:2d})  {k}   {v['examples'][0][0]}:{v['examples'][0][1]}")
main()
