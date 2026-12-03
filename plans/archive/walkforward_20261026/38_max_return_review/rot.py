import pandas as pd, numpy as np, glob, os, itertools, sys
px={}; val={}
for f in glob.glob('d/*.pkl'):
    d=pd.read_pickle(f); m=os.path.basename(f)[4:-4]
    if len(d)<120: continue
    px[m]=d['close']; val[m]=d['value']
P=pd.DataFrame(px).sort_index(); V=pd.DataFrame(val).reindex(P.index)
P=P['2019-09':]; V=V.loc[P.index]
STABLE=['USDT','USDC','DAI','TUSD','USD1','USDE','USDS']
P=P.drop(columns=[c for c in STABLE if c in P]); V=V[P.columns]
R=P.pct_change()
btc=P['BTC']
def run(L=14,K=3,reb=7,btc_n=50,top_liq=30,own_n=20,cost=0.002,start='2020-01-01',skip=1,abs_min=0.0):
    liq=V.rolling(30).mean()
    rank_liq=liq.rank(axis=1,ascending=False)
    mom=P/P.shift(L)-1
    own=P>P.rolling(own_n).mean()
    bok=btc>btc.rolling(btc_n).mean()
    idx=P.index[P.index>=start]
    w=pd.Series(0.0,index=P.columns); eq=1.0; eqs=[]; trades=[]; entry={}
    for i,t in enumerate(idx):
        # earn today's return with yesterday-set weights
        r=R.loc[t].fillna(0); 
        day=(w*r).sum(); eq*=1+day
        # drift weights
        w=w*(1+r)/(1+day)
        if i%reb==0:
            # decide using data up to t (close), trade at close t
            if bok.loc[t]:
                elig=(rank_liq.loc[t]<=top_liq)&own.loc[t]&(mom.loc[t]>abs_min)
                cand=mom.loc[t][elig].dropna().sort_values(ascending=False).index[:K]
            else: cand=[]
            nw=pd.Series(0.0,index=P.columns)
            for c in cand: nw[c]=1.0/K
            turn=(nw-w).abs().sum(); eq*=1-turn*cost/2*1  # cost per side on traded notional
            for c in P.columns:
                if w[c]>0 and nw[c]==0 and c in entry:
                    trades.append(P.loc[t,c]/entry.pop(c)-1-2*cost/2)
                if w[c]==0 and nw[c]>0: entry[c]=P.loc[t,c]
            w=nw
        eqs.append(eq)
    E=pd.Series(eqs,index=idx); tr=np.array(trades)
    return E,tr
def yearly(E):
    y=E.resample('YE').last(); return ((y/y.shift(1).fillna(1.0)-1)*100).round(0)
if __name__=='__main__':
    print(P.shape, 'coins with data at 2020-01:',P.loc['2020-01-02'].notna().sum(),' at 2023-01:',P.loc['2023-01-02'].notna().sum())
    rows=[]
    for L,K,reb,btc_n in itertools.product([7,14,30],[1,3,5],[1,7],[30,60]):
        E,tr=run(L=L,K=K,reb=reb,btc_n=btc_n)
        y=yearly(E); dd=(E/E.cummax()-1).min()*100
        rows.append(dict(L=L,K=K,reb=reb,btc=btc_n,**{str(k.year):v for k,v in y.items()},mdd=round(dd),wr=round((tr>0).mean()*100),n=len(tr)))
    df=pd.DataFrame(rows); pd.set_option('display.width',250); print(df.to_string(index=False))
    print('median by year:\n',df[[c for c in df if c.startswith('20')]].median().to_string())
