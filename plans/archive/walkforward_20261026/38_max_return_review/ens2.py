import pandas as pd, numpy as np, itertools, warnings; warnings.filterwarnings('ignore')
import dual as D
from multi import position
ALL=['base','cls_up','cls_cost','volnorm','clip','rank','ridge','allrows','monthly','roll36','roll24','deep','shallow','abs_loss']
def ens(g):
    cf={}
    for h in [24,72]:
        ps=[pd.read_pickle(f'pm/ETH_pfk_{h}.pkl' if v=='base' else f'pstr/ETH_{v}_{h}.pkl') for v in g]
        z=pd.concat([(p-p.rolling(24*180,min_periods=24*30).mean())/p.rolling(24*180,min_periods=24*30).std() for p in ps],axis=1).mean(axis=1).dropna()
        for sm,(a,b) in itertools.product([1,12],[(0.7,0.4),(0.8,0.5),(0.9,0.5)]): cf[(h,sm,a,b)]=position((z.rolling(sm).mean() if sm>1 else z).dropna(),a,b)
    return pd.DataFrame(cf).fillna(0)
for nm,g in [('전체 14개',ALL),('누적 학습 12개(이동 창 제외)',[v for v in ALL if not v.startswith('roll')]),('기준 제외 13개',ALL[1:])]:
    Q=ens(g); R=pd.DataFrame({k:D.net(Q[k]) for k in Q}); m=Q.mean(axis=1)
    print(f'{nm:24s} 12개 설정 평균 {D.stat(D.net(m))} | 비용 2배 {D.stat(D.net(m,0.002))} | 1시간 지연 {D.stat(D.net(m.shift(1).fillna(0)))}')
