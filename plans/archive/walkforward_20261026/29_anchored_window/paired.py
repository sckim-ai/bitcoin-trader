import sys, re, math
def folds(path, key):
    lines = open(path, encoding='utf-8').read().splitlines()
    i = next(k for k, l in enumerate(lines) if l.startswith('## fold별'))
    hdr = None; out = {}
    for l in lines[i+1:]:
        if l.startswith('## '): break
        if not l.startswith('|'): continue
        cells = [c.strip() for c in l.strip('|').split('|')]
        if hdr is None: hdr = cells; continue
        if cells[0].startswith('---'): continue
        j = hdr.index(key)
        m = re.match(r'([+-]?[0-9.]+)', cells[j])
        if m: out[cells[0]] = float(m.group(1))
    return out
a = folds(sys.argv[1], sys.argv[3]); b = folds(sys.argv[2], sys.argv[4])
ks = [k for k in a if k in b]
d = [a[k] - b[k] for k in ks]
m = sum(d)/len(d); sd = (sum((x-m)**2 for x in d)/(len(d)-1))**.5
print(f"{sys.argv[1]} vs {sys.argv[2]}: n={len(d)} mean diff {m:+.2f}%p/fold t={m/(sd/len(d)**.5):+.2f} wins {sum(x>0 for x in d)}/{len(d)}")
