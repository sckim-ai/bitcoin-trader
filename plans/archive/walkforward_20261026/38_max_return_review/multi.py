import pandas as pd, numpy as np, itertools, os, pickle, warnings, sys; warnings.filterwarnings('ignore')
from sklearn.ensemble import HistGradientBoostingRegressor
from ml2 import position
bt=pd.read_pickle('btc_h.pkl')
def up(coin): return pd.read_pickle('eth_h.pkl') if coin=='ETH' else bt if coin=='BTC' else pd.read_pickle(f'up_{coin}.pkl')
def feats(coin):
    u=up(coin); ix=u.index; c=u['close']; S=pd.read_pickle(f'bn_{coin}USDT.pkl').reindex(ix).ffill(); Pf=pd.read_pickle(f'bnf_{coin}USDT.pkl').reindex(ix).ffill()
    bc=bt['close'].reindex(ix).ffill(); z=lambda x,n:(x-x.rolling(n).mean())/x.rolling(n).std(); X=pd.DataFrame(index=ix)
    for n in [1,4,24,72,168,720]: X[f'p_ret_{n}']=c/c.shift(n)-1
    X['p_btc_ret_1']=bc/bc.shift(1)-1; X['p_btc_ret_24']=bc/bc.shift(24)-1
    if coin!='BTC': X['p_rel_72']=(c/bc)/(c/bc).shift(72)-1
    X['p_vol_24']=c.pct_change().rolling(24).std(); X['p_vol_ratio']=X['p_vol_24']/c.pct_change().rolling(720).std()
    for nm,d in [('spot',S),('perp',Pf)]:
        for n in [4,24,72]: X[f'f_imb_{nm}_{n}']=(2*d['tbq']-d['qv']).rolling(n).sum()/d['qv'].rolling(n).sum()
    X['f_vol_z']=z(np.log(S['qv'].rolling(24).sum()),720); X['f_avg_trade']=z(np.log(S['qv']/S['n']).rolling(24).mean(),720)
    imp=np.log(c/S['c']); X['k_kimchi_z']=z(imp,720); X['k_kimchi_d24']=imp.diff(24)
    X['k_upbit_share']=z(np.log((u['volume']*c).rolling(24).sum()/(S['qv'].rolling(24).sum()*np.exp(imp))),720)
    X['t_hour']=ix.hour; X['t_dow']=ix.dayofweek
    return X.replace([np.inf,-np.inf],np.nan),c
def wf(X,c,h,cols,start,cache):
    if os.path.exists(cache): return pd.read_pickle(cache)
    d=pd.concat([X[cols],(c.shift(-h)/c-1).rename('y')],axis=1).dropna(); out=[]; t=start
    while t<d.index[-1]:
        t2=t+pd.DateOffset(months=3); tr=d[d.index<t-pd.Timedelta(hours=h)]; te=d[(d.index>=t)&(d.index<t2)]
        if len(te) and len(tr)>24*300:
            m=HistGradientBoostingRegressor(max_depth=3,learning_rate=0.03,max_iter=200,min_samples_leaf=500,l2_regularization=1.0,random_state=0)
            m.fit(tr[cols][::4],tr['y'][::4]); out.append(pd.Series(m.predict(te[cols]),index=te.index))
        t=t2
    p=pd.concat(out); p.to_pickle(cache); return p
if __name__=='__main__':
    os.makedirs('pm',exist_ok=True); res={}
    for coin in ['ETH','BTC','XRP','ADA','DOGE','SOL']:
        X,c=feats(coin); g=lambda pre:[k for k in X if k.startswith(pre)]
        SUB={'pfk':list(X.columns),'pf':g('p_')+g('f_'),'pk':g('p_')+g('k_'),'p':g('p_')}
        cfg={}
        for (s,cols),h in itertools.product(SUB.items(),[24,72]):
            p=wf(X,c,h,cols,pd.Timestamp('2021-01-01',tz='UTC'),f'pm/{coin}_{s}_{h}.pkl')
            for sm,(a,b) in itertools.product([1,12],[(0.7,0.4),(0.8,0.5),(0.9,0.5)]):
                ps=p.rolling(sm).mean() if sm>1 else p; cfg[(s,h,sm,a,b)]=position(ps.dropna(),a,b)
        res[coin]=(pd.DataFrame(cfg).fillna(0),c); print('done',coin,flush=True)
    pickle.dump(res,open('multi.pkl','wb'))
