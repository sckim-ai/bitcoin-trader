import pandas as pd, numpy as np, pickle
c=pd.read_pickle('eth_h.pkl')['close']; r=c.pct_change().fillna(0)
P1,_=pickle.load(open('nest.pkl','rb')); P2=pickle.load(open('pool2.pkl','rb'))
P1.columns=pd.MultiIndex.from_tuples([('o_'+k[0],)+k[1:] for k in P1.columns]); 
def net(pos,cost=0.001,delay=0):
    pp=pos.shift(1+delay).fillna(0); return pp*r.reindex(pos.index)-pp.diff().abs().fillna(0)*cost
def nested(P,R,topn=5,look=12,step=3,score='ret'):
    t=pd.Timestamp('2022-01-01',tz='UTC'); parts=[]
    while t<P.index[-1]:
        t2=t+pd.DateOffset(months=step); past=R[(R.index>=t-pd.DateOffset(months=look))&(R.index<t)]
        s=np.log1p(past).sum() if score=='ret' else past.mean()/past.std()
        top=s.sort_values(ascending=False).index[:topn]; parts.append(P.loc[(P.index>=t)&(P.index<t2),top].mean(axis=1)); t=t2
    return pd.concat(parts)
def rep(name,pos,cost=0.001,delay=0):
    ret=net(pos,cost,delay)['2022':]; y=ret.groupby(ret.index.year).apply(lambda x:((1+x).prod()-1)*100).round(0).astype(int); eq=(1+ret).cumprod()
    print(f'{name:46s}',list(y.values),'CAGR',round((eq.iloc[-1]**(1/4.87)-1)*100),'MDD',round((eq/eq.cummax()-1).min()*100),flush=True)
def wr(bp):
    ch=bp.diff().fillna(0)['2022':]; px=c.reindex(ch.index); en=px[ch>0]; ex=px[ch<0]; ex=ex[ex.index>en.index[0]]; n=min(len(en),len(ex)); g=ex.values[:n]/en.values[:n]-1.002
    return f'trades {n} WR {round((g>0).mean()*100)}% avgW {round(g[g>0].mean()*100,1)} avgL {round(g[g<=0].mean()*100,1)}'
for nm,P in [('old pool (96)',P1),('new pool',P2),('old+new',pd.concat([P1,P2],axis=1).fillna(0))]:
    R=pd.DataFrame({k:net(P[k]) for k in P}); print(f'===== {nm}: {P.shape[1]} configs')
    rep('avg of all',P.mean(axis=1))
    for topn in [3,5,10]:
        pos=nested(P,R,topn); rep(f'nested top{topn} look12 [primary=top5]',pos)
    pos=nested(P,R,5); rep('  top5 cost2x',pos,0.002); rep('  top5 delay1h',pos,delay=1); rep('  top5 score=sharpe',nested(P,R,5,score='sh')); rep('  top5 look18',nested(P,R,5,look=18 if False else 12,step=1))
    if nm!='old pool (96)':
        ys=R['2022':].groupby(R['2022':].index.year).apply(lambda x:((1+x).prod()-1)*100).T; ys['avg']=ys.mean(axis=1)
        print(ys.groupby(level=0).mean().round(0).astype(int).to_string()); print(ys.groupby(level=1)['avg'].mean().round(0).to_string())
    # win-rate oriented binary rules on primary signal
    for th_in,th_out in [(0.5,0.5),(0.6,0.4),(0.8,0.2),(0.8,0.5),(1.0,0.4)]:
        b=np.zeros(len(pos)); s=0
        for i,v in enumerate(pos.values):
            if s==0 and v>=th_in: s=1
            elif s==1 and v<th_out: s=0
            b[i]=s
        bp=pd.Series(b,index=pos.index); rep(f'  binary in>={th_in} out<{th_out}',bp); print('      ',wr(bp))
pickle.dump(nested(pd.concat([P1,P2],axis=1).fillna(0),pd.DataFrame({k:net(v) for k,v in pd.concat([P1,P2],axis=1).fillna(0).items()}),5),open('pos_primary.pkl','wb'))
