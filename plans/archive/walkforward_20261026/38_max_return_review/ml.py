import pandas as pd, numpy as np, warnings; warnings.filterwarnings('ignore')
from sklearn.ensemble import HistGradientBoostingRegressor
from sklearn.linear_model import Ridge
from sklearn.preprocessing import StandardScaler
X=pd.read_pickle('X.pkl'); Y=pd.read_pickle('Y.pkl'); c=pd.read_pickle('eth_h.pkl')['close']
X=X.replace([np.inf,-np.inf],np.nan)
C=0.001
def wf(h=72,model='gbm',start='2022-01-01',step_m=3,seed=0):
    y=Y[f'f{h}']; d=pd.concat([X,y.rename('y')],axis=1).dropna()
    preds=[]; t=pd.Timestamp(start,tz='UTC'); end=d.index[-1]
    while t<end:
        t2=t+pd.DateOffset(months=step_m)
        tr=d[d.index<t-pd.Timedelta(hours=h)]; te=d[(d.index>=t)&(d.index<t2)]
        if len(te)==0: break
        if model=='gbm':
            m=HistGradientBoostingRegressor(max_depth=3,learning_rate=0.03,max_iter=200,min_samples_leaf=500,l2_regularization=1.0,random_state=seed)
            m.fit(tr[X.columns][::4],tr['y'][::4]); p=m.predict(te[X.columns])
        else:
            sc=StandardScaler().fit(tr[X.columns]); m=Ridge(alpha=1000).fit(sc.transform(tr[X.columns]).clip(-5,5),tr['y']); p=m.predict(sc.transform(te[X.columns]).clip(-5,5))
        # threshold from train prediction distribution
        ptr=m.predict(tr[X.columns][-24*365:]) if model=='gbm' else m.predict(sc.transform(tr[X.columns][-24*365:]).clip(-5,5))
        preds.append(pd.DataFrame({'p':p,'q_hi':np.quantile(ptr,0.7),'q_lo':np.quantile(ptr,0.4)},index=te.index)); t=t2
    return pd.concat(preds)
def trade(P,hi='q_hi',lo='q_lo'):
    pos=np.zeros(len(P)); h=0
    for i,(p,a,b) in enumerate(zip(P['p'].values,P[hi].values,P[lo].values)):
        if h==0 and p>a: h=1
        elif h==1 and p<b: h=0
        pos[i]=h
    pos=pd.Series(pos,index=P.index); r=c.pct_change().reindex(P.index).fillna(0)
    ret=pos.shift(1).fillna(0)*r-pos.diff().abs().fillna(0)*C
    yr=ret.groupby(ret.index.year).apply(lambda x:((1+x).prod()-1)*100).round(0).astype(int).to_dict()
    ch=pos.diff().fillna(pos); en=c.reindex(P.index)[ch==1].values; ex=c.reindex(P.index)[ch==-1].values; n=min(len(en),len(ex))
    wr=round(((ex[:n]/en[:n]-1-2*C)>0).mean()*100) if n else 0
    return yr,wr,n,round(pos.mean()*100)
if __name__=='__main__':
    import pickle
    res={}
    for h in [24,72,168]:
        for seed in range(5):
            P=wf(h,'gbm',seed=seed); res[(h,seed)]=P
            for a,b in [(0.7,0.4),(0.8,0.5),(0.9,0.5),(0.6,0.3)]:
                # recompute thresholds from the OOS-free rolling quantile of past predictions (past 180d)
                Q=P.copy(); Q['q_hi']=P['p'].rolling(24*180,min_periods=24*30).quantile(a).shift(1).fillna(P['q_hi']); Q['q_lo']=P['p'].rolling(24*180,min_periods=24*30).quantile(b).shift(1).fillna(P['q_lo'])
                yr,wr,n,tim=trade(Q); print(f'h={h} seed={seed} hi={a} lo={b}:',list(yr.values()),'WR',wr,'n',n,'in-mkt%',tim,flush=True)
    pickle.dump(res,open('preds.pkl','wb'))
