import pandas as pd, numpy as np, itertools, os, pickle, warnings; warnings.filterwarnings('ignore')
from multi import feats, wf, position   # multi.py main is guarded below
M=pd.read_pickle('macro.pkl'); M.pop('hy')
LAG={'dollar':8,'usdkrw':8,'fed_assets':8,'nfci':8,'tga':8}   # 발표 지연(일). 나머지 2일
RATE={'us10y','us2y','curve','ffr','breakeven','real10y','nfci','vix'}
def macro_feats(ix):
    X=pd.DataFrame(index=ix)
    for k,s in M.items():
        weekly=k in('fed_assets','nfci','tga'); n1,n2,nz=(1,4,52) if weekly else (5,20,250)
        f=pd.DataFrame({f'm_{k}_z':(s-s.rolling(nz).mean())/s.rolling(nz).std(),
                        f'm_{k}_d{n1}':s.diff(n1) if k in RATE else s.pct_change(n1),
                        f'm_{k}_d{n2}':s.diff(n2) if k in RATE else s.pct_change(n2)})
        f.index=(f.index+pd.Timedelta(days=LAG.get(k,2))).tz_localize('UTC')
        X=X.join(f.reindex(ix,method='ffill'))
    return X
X,c=feats('ETH'); MX=macro_feats(X.index); XA=pd.concat([X,MX],axis=1).replace([np.inf,-np.inf],np.nan)
g=lambda pre:[k for k in XA if k.startswith(pre)]
SUB={'pfk':list(X.columns),'pf':g('p_')+g('f_'),'pk':g('p_')+g('k_'),'p':g('p_'),
     'pfkm':list(XA.columns),'pm':g('p_')+g('m_'),'m':g('m_'),'pkm':g('p_')+g('k_')+g('m_')}
os.makedirs('pmac',exist_ok=True); cfg={}; r=c.pct_change()
def ic(p,h):
    y=(c.shift(-h)/c-1).reindex(p.index); return [round(v['p'].corr(v['y'],method='spearman'),3) for k,v in pd.DataFrame({'p':p,'y':y})['2022':].groupby(p['2022':].index.year)]
for (s,cols),h in itertools.product(SUB.items(),[24,72]):
    cache=f'pm/ETH_{s}_{h}.pkl' if s in('pfk','pf','pk','p') else f'pmac/ETH_{s}_{h}.pkl'
    p=wf(XA,c,h,cols,pd.Timestamp('2021-01-01',tz='UTC'),cache)
    print(f'{s:5s} h={h} OOS IC by year {ic(p,h)}',flush=True)
    for sm,(a,b) in itertools.product([1,12],[(0.7,0.4),(0.8,0.5),(0.9,0.5)]):
        ps=p.rolling(sm).mean() if sm>1 else p; cfg[(s,h,sm,a,b)]=position(ps.dropna(),a,b)
P=pd.DataFrame(cfg).fillna(0); pickle.dump(P,open('macro_pool.pkl','wb'))
def net(pos,cost=0.001,delay=0): pp=pos.shift(1+delay).fillna(0); return pp*r.reindex(pos.index).fillna(0)-pp.diff().abs().fillna(0)*cost
def nested(P,R,topn=5,look=12):
    t=pd.Timestamp('2022-01-01',tz='UTC'); parts=[]
    while t<P.index[-1]:
        t2=t+pd.DateOffset(months=3); past=R[(R.index>=t-pd.DateOffset(months=look))&(R.index<t)]
        top=np.log1p(past).sum().sort_values(ascending=False).index[:topn]; parts.append(P.loc[(P.index>=t)&(P.index<t2),top].mean(axis=1)); t=t2
    return pd.concat(parts)
def rep(name,pos,cost=0.001,delay=0):
    ret=net(pos,cost,delay)['2022':]; y=ret.groupby(ret.index.year).apply(lambda x:((1+x).prod()-1)*100).round(0).astype(int); eq=(1+ret).cumprod()
    print(f'{name:40s}',[int(v) for v in y.values],'CAGR',round((eq.iloc[-1]**(1/4.87)-1)*100),'MDD',round((eq/eq.cummax()-1).min()*100),flush=True)
base=[k for k in P if k[0] in('pfk','pf','pk','p')]; mac=[k for k in P if k[0] not in('pfk','pf','pk','p')]
for nm,cols in [('base pool (no macro, 48)',base),('macro pool (48)',mac),('combined (96)',list(P.columns))]:
    Q=P[cols]; R=pd.DataFrame({k:net(Q[k]) for k in Q}); print('=====',nm)
    rep('avg of all',Q.mean(axis=1)); pos=nested(Q,R); rep('nested top5 [primary]',pos); rep('  cost2x',pos,0.002); rep('  delay1h',pos,delay=1); rep('nested top3',nested(Q,R,3)); rep('nested top10',nested(Q,R,10))
R=pd.DataFrame({k:net(P[k]) for k in P}); ys=R['2022':].groupby(R['2022':].index.year).apply(lambda x:((1+x).prod()-1)*100).T
print(ys.groupby(level=0).mean().round(0).astype(int).to_string())
