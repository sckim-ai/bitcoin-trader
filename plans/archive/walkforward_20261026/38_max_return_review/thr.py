# 앱 DB의 실제 신호로 v15_in × v15_out 25개 조합 전부 평가(전량 매매, 편도 0.1%)
import sqlite3, os, pandas as pd, numpy as np
p=os.path.expandvars(r'%LOCALAPPDATA%\bitcoin-trader\bitcoin_trader.db'); cn=sqlite3.connect('file:'+p+'?mode=ro',uri=True)
s=pd.read_sql("select timestamp,signal from ml_signals where market='ETH' order by timestamp",cn,parse_dates=['timestamp']).set_index('timestamp')['signal']
c=pd.read_pickle('eth_h.pkl')['close']; c.index=c.index.tz_localize('UTC') if c.index.tz is None else c.index; s.index=s.index.tz_localize('UTC') if s.index.tz is None else s.index
s=s.reindex(c.index[c.index>=s.index[0]]).ffill(limit=3).fillna(0); r=c.pct_change().reindex(s.index).fillna(0)
def run(a,o,cost=0.001,delay=0):
    b=np.zeros(len(s)); h=0
    for i,v in enumerate(s.values):
        h=1 if (v>=o if h else v>=a) else 0; b[i]=h
    b=pd.Series(b,index=s.index); pp=b.shift(1+delay).fillna(0); ret=pp*r-pp.diff().abs().fillna(0)*cost
    y=ret.groupby(ret.index.year).apply(lambda x:((1+x).prod()-1)*100).round(0).astype(int); eq=(1+ret).cumprod(); n=len(ret)/8760
    ch=b.diff().fillna(b); px=c.reindex(s.index); en=px[ch>0]; ex=px[ch<0]; k=min(len(en),len(ex)); g=ex.values[:k]/en.values[:k]-1-2*cost
    return list(y.values),round((eq.iloc[-1]**(1/n)-1)*100),round((eq/eq.cummax()-1).min()*100),k,round((g>0).mean()*100)
print('in  out | 연도별 2022~2026 | 연평균 | 낙폭 | 거래 | 승률 || 비용2배 연평균·승률 | 1시간 지연 연평균')
for a in [0.2,0.4,0.6,0.8,1.0]:
    for o in [0.2,0.4,0.6,0.8,1.0]:
        y,cg,dd,k,w=run(a,o); c2=run(a,o,0.002); d1=run(a,o,delay=1)
        print(f'{a:.1f} {o:.1f} | {str(y):28s} | {cg:4d} | {dd:4d} | {k:4d} | {w:3d}% || {c2[1]:4d} {c2[4]:3d}% | {d1[1]:4d}')
