import re, glob, os, sys
W = "wf/src-tauri/target/walkforward"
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
        v = re.match(r'([+-]?[0-9.]+)', cells[hdr.index(key)]); bh = re.match(r'([+-]?[0-9.]+)', cells[hdr.index('B&H')])
        out[cells[0]] = (float(v.group(1)) / 100, float(bh.group(1)) / 100)
    return out
runs = ["v9more_A_IS24_2022_m.md", "v3_A_IS24_2022_m.md", "v9vol_A_IS24_2022_m.md", "v9macd_A_IS24_2022_m.md", "v9bb_A_IS24_2022_m.md", "v10_A_IS24_2022_m.md"]
fs = [folds(os.path.join(W, r), "V9") for r in runs]
months = sorted(fs[0])
def hold(s, v):
    t = open(os.path.join(W, f"holdscan_{s}_{v}.md"), encoding='utf-8').read()
    return float(re.search(r'^\| V9 \| ([+-][0-9.]+)%', t, re.M).group(1))
print("| 운용 시작 | 남은 기간 | 단순 보유 | 매월 재설정 (실행 6건 범위 · 평균) | 유지: IS24+OOS6 | 유지: IS30 |")
print("|---|---|---|---|---|---|")
wins = {"IS24_OOS6": 0, "IS30": 0}; n = 0
for s in ["2022-07", "2022-10", "2023-01", "2023-04", "2023-07", "2023-10", "2024-01", "2024-04", "2024-07"]:
    ms = [m for m in months if m >= s + "-01"]
    cums = []
    for f in fs:
        eq = 1.0
        for m in ms: eq *= 1 + f[m][0]
        cums.append(eq - 1)
    bh = 1.0
    for m in ms: bh *= 1 + fs[0][m][1]
    avg = sum(cums) / len(cums)
    h1, h2 = hold(s, "IS24_OOS6"), hold(s, "IS30")
    n += 1; wins["IS24_OOS6"] += h1 / 100 > avg; wins["IS30"] += h2 / 100 > avg
    print(f"| {s} | {len(ms)}개월 | {(bh-1)*100:+.0f}% | {min(cums)*100:+.0f} ~ {max(cums)*100:+.0f}% · **{avg*100:+.0f}%** | {h1:+.0f}% | {h2:+.0f}% |")
print(f"\n유지가 매월 재설정 평균보다 높은 시작점: IS24+OOS6 {wins['IS24_OOS6']}/{n}, IS30 {wins['IS30']}/{n}")
