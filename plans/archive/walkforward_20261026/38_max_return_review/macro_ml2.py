import pandas as pd, numpy as np, itertools, os, pickle, warnings; warnings.filterwarnings('ignore')
from multi import feats, wf, position
M=pd.read_pickle('macro.pkl'); RATE={'us10y','us2y','curve','vix','breakeven','real10y'}
X,c=feats('ETH'); ix=X.index; r=c.pct_change()
def al(f,hours):  # 날짜 D 값은 D + hours 시각부터 사용
    f=f.copy(); f.index=(f.index+pd.Timedelta(hours=hours)).tz_localize('UTC'); return f.reindex(ix,method='ffill')
A=pd.DataFrame(index=ix)   # 신선한 변화: 미국 장 마감(21시 UTC) 1시간 뒤부터
for k in ['spx','ndx','vix','us10y','us2y','oil','breakeven','real10y']:
    s=M[k]; ch=(lambda n: s.diff(n)) if k in RATE else (lambda n: s.pct_change(n))
    A=A.join(al(pd.DataFrame({f'a_{k}_d1':ch(1),f'a_{k}_d5':ch(5)}),22))
A['a_eth_vs_ndx_5d']=X['p_ret_168'] if 'p_ret_168' in X else np.nan; A['a_eth_vs_ndx_5d']=A['a_eth_vs_ndx_5d']-A['a_ndx_d5']
B=pd.DataFrame(index=ix)   # 유동성(주간, 8일 지연)
liq=(M['fed_assets']-M['tga'].reindex(M['fed_assets'].index,method='ffill')-M['rrp'].reindex(M['fed_assets'].index,method='ffill')*1000)
B=B.join(al(pd.DataFrame({'b_netliq_d4':liq.pct_change(4),'b_netliq_d13':liq.pct_change(13),'b_fed_d13':M['fed_assets'].pct_change(13),'b_nfci':M['nfci'].reindex(M['fed_assets'].index,method='ffill'),'b_nfci_d4':M['nfci'].diff(4).reindex(M['fed_assets'].index,method='ffill')}),24*8))
C=pd.DataFrame(index=ix)   # 수준(1년 대비 z)
for k in ['vix','us10y','curve','real10y','spx','dollar','usdkrw','ffr']:
    s=M[k]; C=C.join(al(((s-s.rolling(250).mean())/s.rolling(250).std()).rename(f'c_{k}_z').to_frame(),24*(8 if k in('dollar','usdkrw') else 2)))
XA=pd.concat([X,A,B,C],axis=1).replace([np.inf,-np.inf],np.nan); base=list(X.columns); g=lambda pre:[k for k in XA if k.startswith(pre)]
SUB={'pfk':base,'pfk+A':base+g('a_'),'pfk+B':base+g('b_'),'pfk+C':base+g('c_'),'pfk+AB':base+g('a_')+g('b_'),'A_only':g('a_')}
os.makedirs('pmac2',exist_ok=True); cfg={}
def net(pos,cost=0.001): pp=pos.shift(1).fillna(0); return pp*r.reindex(pos.index).fillna(0)-pp.diff().abs().fillna(0)*cost
def yrs(ret): ret=ret['2022':]; y=ret.groupby(ret.index.year).apply(lambda x:((1+x).prod()-1)*100); eq=(1+ret).cumprod(); return [int(round(v)) for v in y.values],'CAGR',round((eq.iloc[-1]**(1/4.87)-1)*100),'MDD',round((eq/eq.cummax()-1).min()*100)
for s,cols in SUB.items():
    cf={}
    for h in [24,72]:
        p=wf(XA,c,h,cols,pd.Timestamp('2021-01-01',tz='UTC'),f'pm/ETH_pfk_{h}.pkl' if s=='pfk' else f'pmac2/ETH_{s}_{h}.pkl')
        y=(c.shift(-h)/c-1).reindex(p.index); d=pd.DataFrame({'p':p,'y':y})['2022':]
        print(f'{s:7s} h={h} IC',[round(v['p'].corr(v['y'],method='spearman'),3) for k,v in d.groupby(d.index.year)],flush=True)
        for sm,(a,b) in itertools.product([1,12],[(0.7,0.4),(0.8,0.5),(0.9,0.5)]):
            ps=p.rolling(sm).mean() if sm>1 else p; cf[(s,h,sm,a,b)]=position(ps.dropna(),a,b)
    Q=pd.DataFrame(cf).fillna(0); print(f'   avg of its 12 configs:',yrs(net(Q.mean(axis=1))),flush=True); cfg.update(cf)
pickle.dump(pd.DataFrame(cfg).fillna(0),open('macro_pool2.pkl','wb'))
