import pandas as pd, numpy as np
X=pd.read_pickle('X.pkl'); u=pd.read_pickle('eth_h.pkl'); ub=pd.read_pickle('btc_h.pkl').reindex(u.index).ffill()
c=u['close']; bc=ub['close']
T=pd.DataFrame(index=u.index)
for n in [10,20,50,100,200]:
    N=n*24; ma=c.rolling(N).mean(); sd=c.rolling(N).std()
    T[f'z_{n}d']=(c-ma)/sd; T[f'ma_slope_{n}d']=ma/ma.shift(N//4)-1
T['ret_60d']=c/c.shift(1440)-1; T['ret_90d']=c/c.shift(2160)-1
T['dd_30d']=c/c.rolling(720).max()-1; T['dd_90d']=c/c.rolling(2160).max()-1; T['up_30d']=c/c.rolling(720).min()-1
tr=pd.concat([u['high']-u['low'],(u['high']-c.shift()).abs(),(u['low']-c.shift()).abs()],axis=1).max(axis=1)
T['atr_24']=tr.rolling(24).mean()/c; T['atr_ratio']=tr.rolling(24).mean()/tr.rolling(720).mean()
d=c.diff(); T['rsi_14']=100-100/(1+d.clip(lower=0).rolling(14).mean()/(-d.clip(upper=0)).rolling(14).mean()); T['rsi_14d']=100-100/(1+d.clip(lower=0).rolling(336).mean()/(-d.clip(upper=0)).rolling(336).mean())
T['range_pos_7d']=(c-u['low'].rolling(168).min())/(u['high'].rolling(168).max()-u['low'].rolling(168).min())
T['skew_7d']=c.pct_change().rolling(168).skew()
B=pd.DataFrame(index=u.index)
for n in [72,168,720,1440]: B[f'btc_ret_{n}']=bc/bc.shift(n)-1
for n in [20,50,200]: B[f'btc_z_{n}d']=(bc-bc.rolling(n*24).mean())/bc.rolling(n*24).std()
B['btc_dd_30d']=bc/bc.rolling(720).max()-1; B['ethbtc_720']=(c/bc)/(c/bc).shift(720)-1; B['ethbtc_z_50d']=((c/bc)-(c/bc).rolling(1200).mean())/(c/bc).rolling(1200).std()
B['corr_7d']=c.pct_change().rolling(168).corr(bc.pct_change()); B['btc_vol_24']=bc.pct_change().rolling(24).std()
T.columns=['T_'+k for k in T]; B.columns=['B_'+k for k in B]
X2=pd.concat([X,T,B],axis=1); X2.to_pickle('X2.pkl'); print(X2.shape)
