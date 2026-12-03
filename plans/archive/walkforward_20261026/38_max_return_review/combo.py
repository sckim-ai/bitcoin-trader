import pandas as pd, numpy as np
from vb import vb, e, b
from ls import sig
cl=e['close']
def core(n,kin,bn):
    bu=b>b.rolling(bn*24).mean(); return sig(cl,n*24,kin,0,bu,1)
def combo(coreprm,vbprm):
    pos=core(*coreprm); r=cl.pct_change().fillna(0)
    cr=pos.shift(1).fillna(0)*r-pos.diff().abs().fillna(0)*0.001
    v=vb(*vbprm); H,hold=vbprm[0],vbprm[4]
    # keep VB trades only when core flat during whole trade window
    keep=[]
    for t,x in v.items():
        t=pd.Timestamp(t).tz_localize('UTC') if pd.Timestamp(t).tzinfo is None else pd.Timestamp(t); w=pos[t-pd.Timedelta(hours=H*hold):t]
        if w.max()==0: keep.append((t,x))
    vr=pd.Series(dict(keep))
    tot=cr.copy(); tot.loc[vr.index]=(1+tot.loc[vr.index])*(1+vr)-1
    y=tot.groupby(tot.index.year).apply(lambda x:((1+x).prod()-1)*100).round(0)
    yc=cr.groupby(cr.index.year).apply(lambda x:((1+x).prod()-1)*100).round(0)
    eq=(1+tot).cumprod()
    # win rate over all trades
    ch=pos.diff().fillna(0); ent=cl[ch==1]; ex=cl[ch==-1]; n=min(len(ent),len(ex))
    cw=(ex.values[:n]/ent.values[:n]-1-0.002>0)
    wr=(cw.sum()+(vr>0).sum())/(n+len(vr))*100
    return list(yc.values.astype(int)),list(y.values.astype(int)),round(wr),n,len(vr),round((eq/eq.cummax()-1).min()*100),round(pos.mean()*100)
print('core-only years | combo years | WR | core trades | vb trades | MDD | core time in mkt%')
for cp in [(20,1.0,50),(10,1.5,30)]:
    for vp in [(24,0.5,10,20,2),(24,0.7,0,20,2),(24,1.0,0,20,1),(24,0.5,0,0,1)]:
        print(cp,vp,combo(cp,vp))
