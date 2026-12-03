import pandas as pd, numpy as np, pickle
from ml2 import c
from ls import sig
P,R0=pickle.load(open('nest.pkl','rb')); r=c.pct_change().fillna(0)
def net(pos,cost=0.001,delay=0):
    pp=pos.shift(1+delay).fillna(0); return pp*r.reindex(pos.index)-pp.diff().abs().fillna(0)*cost
def nested(R,topn=5,look=12,step=3):
    t=pd.Timestamp('2022-01-01',tz='UTC'); parts=[]
    while t<P.index[-1]:
        t2=t+pd.DateOffset(months=step); past=R[(R.index>=t-pd.DateOffset(months=look))&(R.index<t)]
        top=np.log1p(past).sum().sort_values(ascending=False).index[:topn]
        parts.append(P.loc[(P.index>=t)&(P.index<t2),top].mean(axis=1)); t=t2
    return pd.concat(parts)
def rep(name,ret):
    ret=ret['2022':]; y=ret.groupby(ret.index.year).apply(lambda x:((1+x).prod()-1)*100).round(0).astype(int); eq=(1+ret).cumprod()
    m=ret.resample('ME').apply(lambda x:(1+x).prod()-1); q=ret.resample('QE').apply(lambda x:(1+x).prod()-1)
    print(f'{name:44s}',list(y.values),'avg',round(y.mean()),'CAGR',round((eq.iloc[-1]**(1/4.87)-1)*100),'MDD',round((eq/eq.cummax()-1).min()*100),'win months %',round((m>0).mean()*100),'worst Q',round(q.min()*100))
R=pd.DataFrame({k:net(P[k]) for k in P})
pos5=nested(R,5); pos3=nested(R,3); allavg=P.mean(axis=1)
b=pd.read_pickle('btc_h.pkl')['close'].reindex(c.index).ffill(); core=sig(c,20*24,1.0,0,b>b.rolling(50*24).mean(),1).reindex(P.index)
rep('ETH hold',r.reindex(P.index)); rep('V9-BB fixed',net(core))
for nm,pos in [('ML avg of 96',allavg),('ML nested top5',pos5),('ML nested top3',pos3)]:
    rep(nm,net(pos)); rep(nm+' delay 1h',net(pos,delay=1)); rep(nm+' cost2x',net(pos,0.002))
    rep(nm+' 50% + V9-BB 50%',net(0.5*pos+0.5*core)); rep(nm+' max(ML, V9-BB)',net(np.maximum(pos,core)))
    print('   turnover/yr (round trips):',round(pos['2022':].diff().abs().sum()/2/4.87),' avg exposure %',round(pos['2022':].mean()*100))
# binary version of nested top5 (position on if avg>=0.5) for win rate
bp=(pos5>=0.5).astype(float); ch=bp.diff().fillna(0); px=c.reindex(bp.index); en=px[ch>0]['2022':].values; ex=px[ch<0]['2022':].values; n=min(len(en),len(ex)-0)
ex=px[ch<0]; ex=ex[ex.index>px[ch>0]['2022':].index[0]].values; n=min(len(en),len(ex))
print('binary top5 (>=0.5):'); rep('  binary',net(bp)); print('  trades',n,'WR %',round(((ex[:n]/en[:n]-1-0.002)>0).mean()*100),'avg win %',round(np.mean([x for x in ex[:n]/en[:n]-1.002 if x>0])*100,1),'avg loss %',round(np.mean([x for x in ex[:n]/en[:n]-1.002 if x<=0])*100,1))
