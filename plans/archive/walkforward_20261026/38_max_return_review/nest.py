import pandas as pd, numpy as np, itertools, os, pickle
from ml2 import wf, position, G, ALL, c, X
SUB={'all':ALL,'wo_deriv':[k for k in ALL if k not in G['deriv']],'only_price':G['price'],'wo_flow':[k for k in ALL if k not in G['flow']],
     'wo_korea':[k for k in ALL if k not in G['korea']],'wo_price':[k for k in ALL if k not in G['price']],'price_flow':G['price']+G['flow'],'price_korea':G['price']+G['korea']}
COST=float(os.environ.get('COST','0.001'))
r=c.pct_change().fillna(0)
def net(pos,cost=COST):
    pp=pos.shift(1).fillna(0); return pp*r.reindex(pos.index)-pp.diff().abs().fillna(0)*cost
cfgs={}
for (s,cols),h in itertools.product(SUB.items(),[24,72]):
    p=wf(h,cols,start='2021-01-01',cache=f'pc/n_{s}_{h}.pkl')
    for sm,(a,b) in itertools.product([1,12],[(0.7,0.4),(0.8,0.5),(0.9,0.5)]):
        ps=p.rolling(sm).mean() if sm>1 else p
        cfgs[(s,h,sm,a,b)]=position(ps.dropna(),a,b)
    print('done',s,h,flush=True)
P=pd.DataFrame(cfgs).fillna(0); R=pd.DataFrame({k:net(P[k]) for k in P})
pickle.dump((P,R),open('nest.pkl','wb'))
def yrs(ret):
    y=ret['2022':].groupby(ret['2022':].index.year).apply(lambda x:((1+x).prod()-1)*100).round(0).astype(int); eq=(1+ret['2022':]).cumprod()
    return list(y.values),'avg',round(y.mean()),'mdd',round((eq/eq.cummax()-1).min()*100)
print(f'=== cost per side {COST}')
# A) no selection: equal-weight average position over all configs
avgpos=P.mean(axis=1); print('A) average of all %d configs      '%P.shape[1],yrs(net(avgpos)))
for s in SUB: 
    cols=[k for k in P if k[0]==s]; print(f'   avg within {s:12s}',yrs(net(P[cols].mean(axis=1))))
# B) nested selection: every quarter pick top-N configs by trailing 12m net return (log), hold their average
def nested(topn=5,look=12,step=3):
    t=pd.Timestamp('2022-01-01',tz='UTC'); parts=[]; picks=[]
    while t<P.index[-1]:
        t2=t+pd.DateOffset(months=step); past=R[(R.index>=t-pd.DateOffset(months=look))&(R.index<t)]
        score=np.log1p(past).sum(); top=score.sort_values(ascending=False).index[:topn]
        parts.append(P.loc[(P.index>=t)&(P.index<t2),top].mean(axis=1)); picks.append((str(t.date()),[k[0]+f'/{k[1]}' for k in top[:3]])); t=t2
    return pd.concat(parts),picks
for topn,look in [(1,12),(3,12),(5,12),(10,12),(5,6),(5,24)]:
    if look==24: continue
    pos,picks=nested(topn,look); print(f'B) nested top{topn} look{look}m          ',yrs(net(pos)))
pos,picks=nested(5,12)
for p in picks: print('   ',p)
# single config table
ysum=R['2022':].groupby(R['2022':].index.year).apply(lambda x:((1+x).prod()-1)*100).T.round(0); ysum['avg']=ysum.mean(axis=1); 
print(ysum.groupby(level=0)['avg'].agg(['min','median','max']).round(0).to_string())
