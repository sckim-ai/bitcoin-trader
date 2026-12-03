import pandas as pd, numpy as np, pickle
from ls import sig
res=pickle.load(open('preds.pkl','rb'))
e=pd.read_pickle('eth_h.pkl')['close']; b=pd.read_pickle('btc_h.pkl')['close'].reindex(e.index).ffill()
C=0.001
def mlpos(h,a,bq,seed=0):
    P=res[(h,seed)]['p']; hi=P.rolling(24*180,min_periods=24*30).quantile(a).shift(1); lo=P.rolling(24*180,min_periods=24*30).quantile(bq).shift(1)
    pos=np.zeros(len(P)); s=0
    for i,(p,x,y) in enumerate(zip(P.values,hi.values,lo.values)):
        if s==0 and p>x: s=1
        elif s==1 and p<y: s=0
        pos[i]=s
    return pd.Series(pos,index=P.index)
def ev(pos,name):
    r=e.pct_change().reindex(pos.index).fillna(0); ret=pos.shift(1).fillna(0)*r-pos.diff().abs().fillna(0)*C
    yr=ret.groupby(ret.index.year).apply(lambda x:((1+x).prod()-1)*100).round(0).astype(int)
    ch=pos.diff().fillna(0); en=e.reindex(pos.index)[ch>0].values; ex=e.reindex(pos.index)[ch<0].values; n=min(len(en),len(ex))
    full=(pos.isin([0,1])).all()
    wr=round(((ex[:n]/en[:n]-1-2*C)>0).mean()*100) if full and n else -1
    eq=(1+ret).cumprod()
    print(f'{name:38s}',list(yr.values),'avg',round(yr.mean()),'WR',wr,'n',n,'MDD',round((eq/eq.cummax()-1).min()*100)); return ret
bu=b>b.rolling(50*24).mean()
core=sig(e,20*24,1.0,0,bu,1)
for (h,a,q) in [(72,0.7,0.4),(24,0.9,0.5),(168,0.7,0.4)]:
    m=mlpos(h,a,q); c=core.reindex(m.index)
    print(f'--- ML h={h} hi={a} lo={q}')
    ev(c,'V9-BB fixed (20d,1.0,50d)'); ev(m,'ML only'); ev(((m+c)>0).astype(float),'union (either)'); ev((m*c),'intersection (both)'); ev(0.5*m+0.5*c,'half each')
# ensemble of three horizons: average position
m3=(mlpos(24,0.9,0.5)+mlpos(72,0.7,0.4)+mlpos(168,0.7,0.4))/3
print('--- 3-horizon'); ev(m3,'avg of 3 ML positions'); ev((m3>=0.34).astype(float),'any of 3'); ev((m3>=0.6).astype(float),'2 of 3')
