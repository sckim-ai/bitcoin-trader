import pandas as pd, numpy as np, itertools
e=pd.read_pickle('eth_h.pkl'); b=pd.read_pickle('btc_h.pkl')['close'].reindex(e.index).ffill()
FEE=0.0005; SLIP=0.0005
def vb(H=24,k=0.5,ma=5,btc_n=20,hold=1,off=0,noise=None):
    g=e.copy(); g['b']=b
    key=((np.arange(len(g))-off)//H)
    s=g.groupby(key).agg(o=('open','first'),h=('high','max'),l=('low','min'),c=('close','last'),b=('b','last'),t=('close',lambda x:x.index[-1]))
    rng=(s.h-s.l).shift(1); tgt=s.o+k*rng
    okma=(s.c.shift(1)>s.c.shift(1).rolling(ma).mean()) if ma else True
    okb=(s.b.shift(1)>s.b.shift(1).rolling(btc_n).mean()) if btc_n else True
    ent=(s.h>=tgt)&okma&okb&rng.notna()
    px=np.maximum(tgt,s.o)*(1+SLIP)   # stop-buy fill
    ex=s.c.shift(-(hold-1)) if hold>1 else s.c
    r=(ex*(1-SLIP)*(1-FEE))/(px*(1+FEE))-1
    r=r[ent].dropna()
    if hold>1: # non-overlap
        keep=[];last=-10
        for i in r.index:
            if i-last>=hold: keep.append(i); last=i
        r=r.loc[keep]
    r.index=s.t.loc[r.index].values
    return r
def summ(r):
    eq=(1+r).cumprod(); y=r.groupby(r.index.year).apply(lambda x:((1+x).prod()-1)*100)
    return [int(y.get(k,0)) for k in range(2020,2027)], round((r>0).mean()*100), len(r), round((eq/eq.cummax()-1).min()*100)
if __name__=='__main__':
 rows=[]
 for H,k,ma,bn,hold in itertools.product([24,12,8],[0.3,0.5,0.7,1.0],[0,5,10],[0,20],[1,2]):
  y,wr,n,dd=summ(vb(H,k,ma,bn,hold)); rows.append(dict(H=H,k=k,ma=ma,btc=bn,hold=hold,**{str(2020+i):v for i,v in enumerate(y)},wr=wr,n=n,mdd=dd))
 df=pd.DataFrame(rows); pd.set_option('display.width',250,'display.max_rows',500)
 df['min22_26']=df[['2022','2023','2024','2025','2026']].min(axis=1); df['avg22_26']=df[['2022','2023','2024','2025','2026']].mean(axis=1)
 print(df.sort_values('avg22_26',ascending=False).head(25).to_string(index=False))
 print('grid median:',df[['2020','2021','2022','2023','2024','2025','2026','wr','n']].median().to_dict())
