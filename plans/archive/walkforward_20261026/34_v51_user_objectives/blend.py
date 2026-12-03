"""V5.1 + V9 혼합: 두 워크포워드 보고서의 구간별 수익(반복 평균)을 비중대로 섞고 구간마다 재조정한다.

usage: python blend.py <제목> <V5.1 보고서> <V5.1 열> <V9 보고서> <V9 열>
"""
import re
import sys

W = "wf/src-tauri/target/walkforward/"


def folds(path, key):
    lines = open(W + path, encoding="utf-8").read().splitlines()
    i = next(k for k, l in enumerate(lines) if l.startswith("## fold별"))
    hdr, out = None, {}
    for l in lines[i + 1:]:
        if l.startswith("## "):
            break
        if not l.startswith("|"):
            continue
        cells = [c.strip() for c in l.strip("|").split("|")]
        if hdr is None:
            hdr = cells
            continue
        if cells[0].startswith("---"):
            continue
        v = re.match(r"([+-]?[0-9.]+)", cells[hdr.index(key)])
        bh = re.match(r"([+-]?[0-9.]+)", cells[hdr.index("B&H")])
        out[cells[0]] = (float(v.group(1)) / 100, float(bh.group(1)) / 100)
    return out


title, pa, ka, pb, kb = sys.argv[1:6]
a, b = folds(pa, ka), folds(pb, kb)
ks = sorted(k for k in a if k in b)
print(f"### {title} ({len(ks)}구간, {ks[0]} ~)\n")
print("| V5.1 비중 | 누적 | 최악 구간 | 최고 구간 | 구간 표준편차 | 구간 Sharpe | 하락 구간(단순 보유<0) 평균 | 상승 구간 평균 |")
print("|---|---|---|---|---|---|---|---|")
for w in (0.0, 0.3, 0.5, 0.7, 1.0):
    r = [w * a[k][0] + (1 - w) * b[k][0] for k in ks]
    eq = 1.0
    for x in r:
        eq *= 1 + x
    m = sum(r) / len(r)
    sd = (sum((x - m) ** 2 for x in r) / (len(r) - 1)) ** 0.5
    dn = [x for x, k in zip(r, ks) if a[k][1] < 0]
    up = [x for x, k in zip(r, ks) if a[k][1] >= 0]
    label = {0.0: "0% (V9만)", 1.0: "100% (V5.1만)"}.get(w, f"{w * 100:.0f}%")
    print(f"| {label} | {(eq - 1) * 100:+.0f}% | {min(r) * 100:+.1f}% | {max(r) * 100:+.1f}% | {sd * 100:.1f}% | {m / sd:.2f} | {sum(dn) / max(1, len(dn)) * 100:+.1f}% | {sum(up) / max(1, len(up)) * 100:+.1f}% |")
bh = 1.0
for k in ks:
    bh *= 1 + a[k][1]
print(f"| 단순 보유 | {(bh - 1) * 100:+.0f}% | | | | | | |")
ca = [a[k][0] for k in ks]
cb = [b[k][0] for k in ks]
ma, mb = sum(ca) / len(ca), sum(cb) / len(cb)
cov = sum((x - ma) * (y - mb) for x, y in zip(ca, cb)) / (len(ca) - 1)
sa = (sum((x - ma) ** 2 for x in ca) / (len(ca) - 1)) ** 0.5
sb = (sum((y - mb) ** 2 for y in cb) / (len(cb) - 1)) ** 0.5
print(f"\n두 전략 구간 수익 상관계수: {cov / (sa * sb):+.2f}\n")
