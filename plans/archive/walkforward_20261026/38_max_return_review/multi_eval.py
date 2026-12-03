import pandas as pd, numpy as np, pickle
res=pickle.load(open('multi.pkl','rb'))
START=pd.Timestamp('2022-01-01',tz='UTC')
def net1(pos,r,cost): pp=pos.shift(1).fillna(0); return pp*r.reindex(pos.index).fillna(0)-pp.diff().abs().fillna(0)*cost
def nested(P,R,topn=5,look=12):
    t=START; parts=[]
    while t<P.index[-1]:
        t2=t+pd.DateOffset(months=3); past=R[(R.index>=t-pd.DateOffset(months=look))&(R.index<t)]
        if len(past)>=24*150:
            top=np.log1p(past).sum().sort_values(ascending=False).index[:topn]; parts.append(P.loc[(P.index>=t)&(P.index<t2),top].mean(axis=1))
        t=t2
    return pd.concat(parts) if parts else pd.Series(dtype=float)
def stat(ret):
    ret=ret[START:]; y=ret.groupby(ret.index.year).apply(lambda x:((1+x).prod()-1)*100).round(0).astype(int); eq=(1+ret).cumprod()
    return list(y.values),'CAGR',round((eq.iloc[-1]**(1/4.87)-1)*100),'MDD',round((eq/eq.cummax()-1).min()*100)
for cost in [0.001,0.002]:
    print(f'========== cost per side {cost} (alts same cost)')
    POS={}; RET={}
    for coin,(P,c) in res.items():
        r=c.pct_change(); R=pd.DataFrame({k:net1(P[k],r,cost) for k in P}); pos=nested(P,R); POS[coin]=pos; RET[coin]=r
        hold=r[START:].fillna(0)
        print(f'{coin:5s} ML nested top5',stat(net1(pos,r,cost)),' | avg of all',stat(net1(P.mean(axis=1),r,cost))[0],'| hold',stat(hold)[0],' exposure%',round(pos.mean()*100))
    ix=POS['ETH'].index; W=pd.DataFrame({k:v.reindex(ix).fillna(0) for k,v in POS.items()}); RR=pd.DataFrame({k:v.reindex(ix).fillna(0) for k,v in RET.items()})
    def port(W_):
        pp=W_.shift(1).fillna(0); return (pp*RR[W_.columns]).sum(axis=1)-pp.diff().abs().fillna(0).sum(axis=1)*cost
    for name,coins in [('ETH+BTC',['ETH','BTC']),('ETH+BTC+XRP',['ETH','BTC','XRP']),('all 6',list(W.columns)),('ETH+BTC+XRP+ADA',['ETH','BTC','XRP','ADA'])]:
        w=W[coins]; n=len(coins)
        print(f'--- {name}')
        print('   fixed 1/N sleeves           ',stat(port(w/n)),' exposure%',round((w/n).sum(axis=1).mean()*100))
        s=w.sum(axis=1); full=w.div(np.maximum(s,1),axis=0); print('   fill capital (sum capped 1) ',stat(port(full)),' exposure%',round(full.sum(axis=1).mean()*100))
        half=w.div(np.maximum(s,2),axis=0)*2; half=w.div(np.maximum(s/1.0,1),axis=0).clip(upper=0.5); print('   fill, max 50% per coin      ',stat(port(half)),' exposure%',round(half.sum(axis=1).mean()*100))
        # strongest only: all capital to coin with highest signal if >=0.6
        best=w.idxmax(axis=1); on=w.max(axis=1)>=0.6; one=pd.DataFrame(0.0,index=w.index,columns=coins)
        for cn in coins: one.loc[on&(best==cn),cn]=1.0
        print('   single strongest (>=0.6)    ',stat(port(one)),' exposure%',round(one.sum(axis=1).mean()*100))
