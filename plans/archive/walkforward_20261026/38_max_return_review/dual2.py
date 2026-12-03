# 이중 트랙 후속: 코인 시장 자체의 국면(BTC·ETH 장기 추세)으로 ML 노출을 조절 — 이평 길이별 견고성 + 승률
import pandas as pd, numpy as np, pickle, warnings; warnings.filterwarnings('ignore')
import dual as D
base=D.base; c=D.c; bt=D.bt; rng=np.random.default_rng(1)
def wr(bp):
    ch=bp.diff().fillna(0)[D.START:]; px=c.reindex(ch.index); en=px[ch>0]; ex=px[ch<0]; ex=ex[ex.index>en.index[0]]; n=min(len(en),len(ex)); g=ex.values[:n]/en.values[:n]-1.002
    return f'거래 {n} 승률 {round((g>0).mean()*100)}% 평균익 {g[g>0].mean()*100:.1f} 평균손 {g[g<=0].mean()*100:.1f}'
print('기준 ML 나눠 보유', D.stat(D.net(base)))
for nm,px in [('BTC',bt),('ETH',c)]:
    for n in [50,100,150,200,300]:
        g=(px>px.rolling(n*24).mean()).reindex(D.ix).fillna(False)
        for rn,fn in [('끄면 0',lambda q:D.net(base*q.reindex(base.index))),('끄면 절반',lambda q:D.net(base*np.where(q.reindex(base.index),1.0,0.5)))]:
            real=fn(g); pl=np.array([D.cagr(fn(D.shifted(g))) for _ in range(30)])
            print(f'{nm} {n:3d}일선 {rn:6s} {D.stat(real):44s} | 가짜 중앙 {np.median(pl):3.0f} | 가짜의 {(pl<D.cagr(real)).mean()*100:3.0f}%보다 높음',flush=True)
g=(bt>bt.rolling(200*24).mean()).reindex(base.index).fillna(False)
print('--- 전량 매매 승률')
for a,o in [(0.6,0.4),(1.0,0.6),(1.0,0.4),(0.8,0.6)]:
    b=D.binary(base,a,o); print(f'ML {a}/{o}            ',D.stat(D.net(b)),wr(b)); bg=b*g; print(f'ML {a}/{o} × BTC200일',D.stat(D.net(bg)),wr(bg))
