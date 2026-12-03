from rot import *
import rot
# 1) sanity: equal weight top-30 liquid, no filters, monthly rebalance
def ew(top=30,reb=30,cost=0.002,filt=False,btc_n=50):
    liq=V.rolling(30).mean().rank(axis=1,ascending=False)
    bok=btc>btc.rolling(btc_n).mean()
    idx=P.index[P.index>='2020-01-01']; w=pd.Series(0.0,index=P.columns); eq=1; out=[]
    for i,t in enumerate(idx):
        r=R.loc[t].fillna(0); day=(w*r).sum(); eq*=1+day; w=w*(1+r)/(1+day)
        if i%reb==0 or filt:
            sel=liq.loc[t][liq.loc[t]<=top].index if (not filt or bok.loc[t]) else []
            nw=pd.Series(0.0,index=P.columns); 
            if len(sel): nw[sel]=1/len(sel)
            if filt and i%reb!=0 and len(sel) and w.sum()>0: nw=w
            eq*=1-(nw-w).abs().sum()*cost/2; w=nw
        out.append(eq)
    return pd.Series(out,index=idx)
print('EW top30 hold      ',yearly(ew()).values)
print('EW top30 + BTC filt',yearly(ew(filt=True)).values)
print('EW top10 + BTC filt',yearly(ew(top=10,filt=True)).values)
print('BTC hold           ',yearly(btc['2020':]/btc['2020':].iloc[0]).values)
print('ETH hold           ',yearly(P['ETH']['2020':]/P['ETH']['2020':].iloc[0]).values)
# forward return by momentum decile (cross-section), top-30 liquid, next 7d
liq=V.rolling(30).mean().rank(axis=1,ascending=False)
for L in [3,7,14,30,90]:
    mom=(P/P.shift(L)-1).where(liq<=30); f=(P.shift(-7)/P-1).where(liq<=30)
    q=mom.rank(axis=1,pct=True)
    res=[f[(q>a)&(q<=a+0.2)].stack().mean()*100 for a in [0,.2,.4,.6,.8]]
    print(f'L={L:3d} next-7d mean % by momentum quintile (low→high):',np.round(res,2))
