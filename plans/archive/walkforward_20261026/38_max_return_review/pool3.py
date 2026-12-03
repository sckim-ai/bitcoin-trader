# 새 데이터·구조 변형을 설정 묶음에 넣었을 때, 정직한 방식(분기마다 직전 12개월 상위 5개)이 나아지는지
import pandas as pd, numpy as np, pickle, itertools, warnings; warnings.filterwarnings('ignore')
import dual as D
from multi import position
pre=lambda P,t:P.set_axis(pd.MultiIndex.from_tuples([(t+'_'+k[0],)+k[1:] for k in P.columns]),axis=1)
A=pickle.load(open('alt_pool.pkl','rb')); A=pre(A.loc[:,[k for k in A.columns if k[0]!='pfk']],'a'); S=pickle.load(open('struct_pool.pkl','rb')); S=pre(S.loc[:,[k for k in S.columns if k[0]!='base']],'s'); B=pre(D.P,'b')
def rep(nm,P):
    P=P.fillna(0); R=pd.DataFrame({k:D.net(P[k]) for k in P}); print(f'{nm:38s} 설정 {P.shape[1]:3d} | 상위5 {D.stat(D.net(D.nested(P,R)))} | 전체 평균 {D.stat(D.net(P.mean(axis=1)))}',flush=True)
rep('기존 48개',B)
rep('구조 변형 전체',S); rep('기존 + 구조 변형',pd.concat([B,S],axis=1))
rep('새 데이터 전체',A); rep('기존 + 새 데이터',pd.concat([B,A],axis=1)); rep('기존 + 구조 + 새 데이터',pd.concat([B,S,A],axis=1))
for g in [['base','clip','rank','allrows','monthly','deep','shallow','volnorm','abs_loss'],['base','allrows','monthly','deep','shallow']]:
    cf={}
    for h in [24,72]:
        ps=[pd.read_pickle(f'pm/ETH_pfk_{h}.pkl' if v=='base' else f'pstr/ETH_{v}_{h}.pkl') for v in g]
        z=pd.concat([(p-p.rolling(24*180,min_periods=24*30).mean())/p.rolling(24*180,min_periods=24*30).std() for p in ps],axis=1).mean(axis=1).dropna()
        for sm,(a,b) in itertools.product([1,12],[(0.7,0.4),(0.8,0.5),(0.9,0.5)]): cf[(h,sm,a,b)]=position((z.rolling(sm).mean() if sm>1 else z).dropna(),a,b)
    Q=pd.DataFrame(cf).fillna(0); print(f'예측 평균 앙상블({len(g)}개 모델) 12개 설정 평균: {D.stat(D.net(Q.mean(axis=1)))}')
