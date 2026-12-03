import sqlite3, os, numpy as np, pandas as pd
p=os.path.expandvars(r'%LOCALAPPDATA%\bitcoin-trader\bitcoin_trader.db')
c=sqlite3.connect('file:'+p+'?mode=ro',uri=True)
def load(m,tf='hour'):
    d=pd.read_sql(f"select timestamp,open,high,low,close,volume from market_data where market='{m}' and timeframe='{tf}' order by timestamp",c,parse_dates=['timestamp']).set_index('timestamp')
    return d
if __name__=='__main__':
    e=load('ETH'); b=load('BTC')
    e.to_pickle('eth_h.pkl'); b.to_pickle('btc_h.pkl')
    ed=e['close'].resample('1D').last().dropna(); bd=b['close'].resample('1D').last().dropna()
    COST=0.001
    def yearly(eq):
        y=eq.resample('YE').last(); return (y/y.shift(1).fillna(eq.iloc[0])-1)*100
    out={'ETH hold':yearly(ed),'BTC hold':yearly(bd)}
    # V9-BB style fixed rule (hourly): buy close> SMA+k*sd, sell close<SMA, BTC>its SMA filter
    def bb(n_days,kin,kout,btc_days):
        n=n_days*24; cl=e['close']; ma=cl.rolling(n).mean(); sd=cl.rolling(n).std()
        bc=b['close'].reindex(cl.index).ffill(); bok=bc>bc.rolling(btc_days*24).mean()
        pos=np.zeros(len(cl)); h=0
        up=(cl>ma+kin*sd)&bok; dn=(cl<ma+kout*sd)|(~bok)
        upv,dnv=up.values,dn.values
        for i in range(len(cl)):
            if h==0 and upv[i]: h=1
            elif h==1 and dnv[i]: h=0
            pos[i]=h
        pos=pd.Series(pos,index=cl.index); r=cl.pct_change().fillna(0)
        ret=pos.shift(1).fillna(0)*r - pos.diff().abs().fillna(0)*COST
        eq=(1+ret).cumprod(); tr=int((pos.diff()==1).sum())
        return eq,tr,pos
    for prm in [(20,1.0,0.0,50),(30,1.0,0.0,50),(10,1.5,0.0,30)]:
        eq,tr,pos=bb(*prm); out[f'BB{prm} tr={tr}']=yearly(eq.resample('1D').last())
    print(pd.DataFrame(out).round(0).to_string())
