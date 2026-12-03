import pandas as pd, numpy as np
def build():
    u=pd.read_pickle('eth_h.pkl'); ub=pd.read_pickle('btc_h.pkl')
    s=pd.read_pickle('bn_ETHUSDT.pkl'); p=pd.read_pickle('bnf_ETHUSDT.pkl'); sb=pd.read_pickle('bn_BTCUSDT.pkl'); pb=pd.read_pickle('bnf_BTCUSDT.pkl')
    f=pd.read_pickle('fund_ETHUSDT.pkl'); fb=pd.read_pickle('fund_BTCUSDT.pkl')
    ix=u.index
    X=pd.DataFrame(index=ix); c=u['close']
    r=lambda x,n: x/x.shift(n)-1
    z=lambda x,n: (x-x.rolling(n).mean())/x.rolling(n).std()
    S=s.reindex(ix).ffill(); Pf=p.reindex(ix).ffill(); SB=sb.reindex(ix).ffill(); PB=pb.reindex(ix).ffill()
    # kimchi premium: implied KRW/USD vs its 30d median
    imp=c/S['c']; X['kimchi_z']=z(np.log(imp),24*30); X['kimchi_d24']=np.log(imp).diff(24)
    # funding (last known), smoothed
    fr=f.reindex(ix,method='ffill'); X['fund']=fr; X['fund_3d']=f.rolling(9).mean().reindex(ix,method='ffill'); X['fund_z']=z(fr,24*30)
    X['fund_btc']=fb.reindex(ix,method='ffill')
    # basis perp vs spot
    bas=Pf['c']/S['c']-1; X['basis']=bas.rolling(8).mean(); X['basis_z']=z(bas,24*14)
    # taker buy imbalance spot / perp
    for nm,d in [('spot',S),('perp',Pf)]:
        imb=(2*d['tbq']-d['qv'])/d['qv']
        for n in [4,24,72]: X[f'imb_{nm}_{n}']=( (2*d['tbq']-d['qv']).rolling(n).sum()/d['qv'].rolling(n).sum())
    # perp volume vs spot volume, volume surge
    X['perp_spot_vol']=np.log(Pf['qv'].rolling(24).sum()/S['qv'].rolling(24).sum()); X['vol_z']=z(np.log(S['qv'].rolling(24).sum()),24*30)
    X['upbit_share']=z(np.log((u['volume']*c).rolling(24).sum()/ (S['qv'].rolling(24).sum()*imp)),24*30)
    # trades size
    X['avg_trade']=z(np.log(S['qv']/S['n']).rolling(24).mean(),24*30)
    # price features
    for n in [1,4,24,72,168,720]: X[f'ret_{n}']=r(c,n)
    X['btc_ret_1']=r(ub['close'].reindex(ix).ffill(),1); X['btc_ret_24']=r(ub['close'].reindex(ix).ffill(),24)
    X['ethbtc_72']=r(c/ub['close'].reindex(ix).ffill(),72)
    X['vol_24']=c.pct_change().rolling(24).std(); X['vol_ratio']=c.pct_change().rolling(24).std()/c.pct_change().rolling(720).std()
    X['hour']=ix.hour; X['dow']=ix.dayofweek
    Y=pd.DataFrame({f'f{h}':c.shift(-h)/c-1 for h in [1,4,24,72,168]},index=ix)
    return X,Y,c
if __name__=='__main__':
    X,Y,c=build(); X.to_pickle('X.pkl'); Y.to_pickle('Y.pkl')
    pd.set_option('display.width',250)
    for h in ['f24','f72']:
        rows={}
        for col in X.columns:
            if col in('hour','dow'): continue
            d=pd.concat([X[col],Y[h]],axis=1).dropna()
            d=d[::int(h[1:])]  # non-overlap
            rows[col]={y:round(g.corr(method='spearman').iloc[0,1],3) for y,g in d.groupby(d.index.year) if y>=2020}
        df=pd.DataFrame(rows).T; df['mean']=df.mean(axis=1).round(3); df['same_sign']=((np.sign(df.drop(columns='mean'))==np.sign(df['mean']).values[:,None]).sum(axis=1))
        print('=== IC (Spearman) vs',h); print(df.sort_values('mean').to_string())
    # hour-of-day seasonality
    r1=c.pct_change(); g=r1.groupby([r1.index.year,r1.index.hour]).mean().unstack(0)*1e4
    print('hourly mean return (bp) by UTC hour, years as columns'); print(g.round(1).to_string())
