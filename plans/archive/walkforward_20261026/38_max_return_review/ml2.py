import pandas as pd, numpy as np, warnings, sys, pickle, os; warnings.filterwarnings('ignore')
from sklearn.ensemble import HistGradientBoostingRegressor
X=pd.read_pickle('X.pkl').replace([np.inf,-np.inf],np.nan); Y=pd.read_pickle('Y.pkl'); c=pd.read_pickle('eth_h.pkl')['close']
G={'price':[k for k in X if k.startswith(('ret_','btc_ret','ethbtc','vol_24','vol_ratio'))],
   'deriv':['fund','fund_3d','fund_z','fund_btc','basis','basis_z','perp_spot_vol'],
   'flow':[k for k in X if k.startswith('imb_')]+['vol_z','avg_trade'],
   'korea':['kimchi_z','kimchi_d24','upbit_share'],'time':['hour','dow']}
ALL=list(X.columns)
def wf(h=24,cols=ALL,start='2022-01-01',step_m=3,seed=0,depth=3,iters=200,leaf=500,shuffle=False,cache=None):
    if cache and os.path.exists(cache): return pd.read_pickle(cache)
    d=pd.concat([X[cols],Y[f'f{h}'].rename('y')],axis=1).dropna()
    if shuffle:
        rng=np.random.default_rng(seed); blk=np.arange(len(d))//(24*7); perm=rng.permutation(blk.max()+1)
        order=np.argsort(perm[blk],kind='stable'); d['y']=d['y'].values[order]
    out=[]; t=pd.Timestamp(start,tz='UTC'); end=d.index[-1]
    while t<end:
        t2=t+pd.DateOffset(months=step_m); tr=d[d.index<t-pd.Timedelta(hours=h)]; te=d[(d.index>=t)&(d.index<t2)]
        if len(te)==0: break
        m=HistGradientBoostingRegressor(max_depth=depth,learning_rate=0.03,max_iter=iters,min_samples_leaf=leaf,l2_regularization=1.0,random_state=seed)
        m.fit(tr[cols][::4],tr['y'][::4]); out.append(pd.Series(m.predict(te[cols]),index=te.index)); t=t2
    p=pd.concat(out)
    if cache: p.to_pickle(cache)
    return p
def position(p,a=0.8,b=0.5,win=24*180):
    hi=p.rolling(win,min_periods=24*30).quantile(a).shift(1); lo=p.rolling(win,min_periods=24*30).quantile(b).shift(1)
    pos=np.zeros(len(p)); s=0
    for i,(v,x,y) in enumerate(zip(p.values,hi.values,lo.values)):
        if s==0 and v>x: s=1
        elif s==1 and v<y: s=0
        pos[i]=s
    return pd.Series(pos,index=p.index)
def ev(pos,cost=0.001,delay=0):
    r=c.pct_change().reindex(pos.index).fillna(0); pp=pos.shift(1+delay).fillna(0)
    ret=pp*r-pp.diff().abs().fillna(0)*cost
    yr=ret.groupby(ret.index.year).apply(lambda x:((1+x).prod()-1)*100).round(0).astype(int)
    eq=(1+ret).cumprod(); ch=pos.diff().fillna(0); px=c.reindex(pos.index); en=px[ch>0].values; ex=px[ch<0].values; n=min(len(en),len(ex))
    wr=round(((ex[:n]/en[:n]-1-2*cost)>0).mean()*100) if n and pos.isin([0,1]).all() else -1
    return dict(y=list(yr.values),avg=round(yr.mean()),wr=wr,n=n,mdd=round((eq/eq.cummax()-1).min()*100))
def ic(p,h):
    y=Y[f'f{h}'].reindex(p.index); return {k:round(g.corr(y.loc[g.index],method='spearman'),3) for k,g in p.groupby(p.index.year)}
if __name__=='__main__':
    os.makedirs('pc',exist_ok=True)
    TH=[(0.8,0.5)]
    def rep(name,p,h):
        print(f'{name:34s} IC {list(ic(p,h).values())}')
        for a,b in [(0.7,0.4),(0.8,0.5),(0.9,0.5)]:
            pos=position(p,a,b); print(f'     hi={a} lo={b}  base {ev(pos)}  | cost2x avg {ev(pos,0.002)["avg"]} {ev(pos,0.002)["y"]} | delay1h avg {ev(pos,delay=1)["avg"]}',flush=True)
    for h in [24,72]:
        print(f'===== horizon {h}h, OOS 2022~')
        rep('all features',wf(h,cache=f'pc/all_{h}.pkl'),h)
        for g in G:
            if g=='time': continue
            rep(f'only {g}',wf(h,G[g],cache=f'pc/only_{g}_{h}.pkl'),h)
            rep(f'without {g}',wf(h,[k for k in ALL if k not in G[g]],cache=f'pc/wo_{g}_{h}.pkl'),h)
        for s in range(3): rep(f'PLACEBO shuffled target {s}',wf(h,shuffle=True,seed=s,cache=f'pc/plc_{h}_{s}.pkl'),h)
    print('===== OOS from 2021 (train on 2020 only at first)'); 
    for h in [24,72]: rep(f'all h={h} start2021',wf(h,start='2021-01-01',cache=f'pc/all_{h}_2021.pkl'),h)
