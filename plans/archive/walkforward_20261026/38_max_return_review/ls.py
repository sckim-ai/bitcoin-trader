import pandas as pd, numpy as np
e=pd.read_pickle('eth_h.pkl')['close']; b=pd.read_pickle('btc_h.pkl')['close'].reindex(e.index).ffill()
COST=0.001
def sig(cl,n,kin,kout,gate=None,side=1):
    ma=cl.rolling(n).mean(); sd=cl.rolling(n).std()
    if side==1: up=cl>ma+kin*sd; dn=cl<ma+kout*sd
    else: up=cl<ma-kin*sd; dn=cl>ma-kout*sd
    if gate is not None: up=up&gate; dn=dn|~gate
    u,d=up.values,dn.values; pos=np.zeros(len(cl)); h=0
    for i in range(len(cl)):
        if h==0 and u[i]: h=1
        elif h==1 and d[i]: h=0
        pos[i]=h
    return pd.Series(pos,index=cl.index)
def perf(cl,pos,lev=1.0,fund=0.0):
    r=cl.pct_change().fillna(0); p=pos.shift(1).fillna(0)
    ret=lev*p*r - lev*pos.diff().abs().fillna(0)*COST - p.abs()*lev*fund/8760
    ret=ret.clip(lower=-0.99)
    return ret
def stats(ret,pos,cl):
    eq=(1+ret).cumprod(); y=eq.resample('YE').last(); yr=((y/y.shift(1).fillna(1)-1)*100).round(0)
    # trade win rate
    ch=pos.diff().fillna(pos); ent=cl[ch!=0]; s=pos[ch!=0]; wins=[];
    idx=list(ent.index)
    for a,bb_ in zip(idx[:-1],idx[1:]):
        if s[a]!=0: wins.append(s[a]*(cl[bb_]/cl[a]-1)-2*COST>0)
    dd=(eq/eq.cummax()-1).min()*100
    return list(yr['2020':].values.astype(int)), round(dd), round(100*np.mean(wins)), len(wins), round((eq.iloc[-1]**(1/((eq.index[-1]-eq.index[0]).days/365.25))-1)*100)
if __name__=='__main__':
    print('years 2020..2026 | MDD | WR% | trades | CAGR%')
    for n,kin,bn in [(20,1.0,50),(30,1.0,50),(10,1.5,30)]:
        N=n*24; bu=b>b.rolling(bn*24).mean(); bd=~bu
        L=sig(e,N,kin,0,bu,1); S=sig(e,N,kin,0,bd,-1)
        LB=sig(b,N,kin,0,None,1)
        print(f'--- BB n={n}d k={kin} btc={bn}d')
        print(' ETH long only      ',stats(perf(e,L),L,e))
        print(' ETH long+short 1x  ',stats(perf(e,L-S,1,0.10),L-S,e))
        print(' ETH long+short 2x  ',stats(perf(e,L-S,2,0.10),L-S,e))
        print(' ETH long+short 3x  ',stats(perf(e,L-S,3,0.10),L-S,e))
        print(' BTC long only      ',stats(perf(b,LB),LB,b))
        half=0.5*perf(e,L)+0.5*perf(b,LB)
        eq=(1+half).cumprod(); y=eq.resample('YE').last(); print(' ETH+BTC 50/50 long  ',list(((y/y.shift(1).fillna(1)-1)*100).round(0)['2020':].values.astype(int)))
    