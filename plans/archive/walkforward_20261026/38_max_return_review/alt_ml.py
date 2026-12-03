# 다음 연구 후보 1차 점검: 심리(S), 온체인(O), 선물 포지션(D), 옵션 내재변동성(V)을 기본 모델에 추가
import os; os.environ.setdefault('OMP_NUM_THREADS','8')
import pandas as pd, numpy as np, itertools, pickle, warnings; warnings.filterwarnings('ignore')
from concurrent.futures import ProcessPoolExecutor
from sklearn.ensemble import HistGradientBoostingRegressor
from multi import feats, position
X,c=feats('ETH'); ix=X.index; r=c.pct_change(); base=list(X.columns)
A=pd.read_pickle('alt.pkl'); z=lambda x,n:(x-x.rolling(n).mean())/x.rolling(n).std()
def al(f,hours):   # 날짜 D(00:00 UTC) 값은 D + hours 시각부터 사용
    f=f.copy(); f.index=(f.index+pd.Timedelta(hours=hours)).tz_localize('UTC'); return f.reindex(ix,method='ffill')
fg=A['fear_greed']; S=al(pd.DataFrame({'s_fng':fg/100,'s_fng_d7':fg.diff(7)/100,'s_fng_z90':z(fg,90)}),2)
for k in ['ethereum','bitcoin']:
    w=np.log(A[f'wiki_{k}'].clip(lower=1)); S=S.join(al(pd.DataFrame({f's_wiki_{k}_z':z(w.rolling(7).mean(),180),f's_wiki_{k}_d':w.rolling(3).mean()-w.rolling(30).mean()}),48))
cm=A['coinmetrics_eth']; sup=cm['SplyCur'].ffill(); nf=(cm['FlowInExNtv']-cm['FlowOutExNtv'])/sup*1e4
O=al(pd.DataFrame({'o_netflow_1d':nf,'o_netflow_7d':nf.rolling(7).sum(),'o_netflow_30d':nf.rolling(30).sum(),'o_exsply_d7':cm['SplyExNtv'].pct_change(7),'o_exsply_d30':cm['SplyExNtv'].pct_change(30),
    'o_addr_z':z(np.log(cm['AdrActCnt']),90),'o_tx_z':z(np.log(cm['TxCnt']),90),'o_fee_z':z(np.log(cm['FeeTotNtv']),90),'o_mvrv':cm['CapMVRVCur'],'o_mvrv_d30':cm['CapMVRVCur'].pct_change(30)}),48)
st=A['stable_all']; O=O.join(al(pd.DataFrame({'o_stable_d7':st.pct_change(7),'o_stable_d30':st.pct_change(30),'o_stable_eth_d7':A['stable_eth'].pct_change(7)}),24))
m=pd.read_pickle('bn_metrics_ETH.pkl'); m.index=m.index.tz_localize('UTC'); m=m.reindex(ix).ffill(limit=6); lg=np.log(m.where(m>0))
D=pd.DataFrame({'d_oi_d24':lg['sum_open_interest'].diff(24),'d_oi_d72':lg['sum_open_interest'].diff(72),'d_oi_z':z(lg['sum_open_interest'],720),
    'd_top_ls_z':z(lg['sum_toptrader_long_short_ratio'],720),'d_top_ls_d24':lg['sum_toptrader_long_short_ratio'].diff(24),
    'd_acc_ls_z':z(lg['count_long_short_ratio'],720),'d_acc_ls_d24':lg['count_long_short_ratio'].diff(24),'d_taker_24':lg['sum_taker_long_short_vol_ratio'].rolling(24).mean()},index=ix)
dv=pd.read_pickle('dvol_ETH.pkl')['c']; dv.index=dv.index.tz_localize('UTC'); dv=dv.reindex(ix).ffill(limit=6)
V=pd.DataFrame({'v_dvol_z':z(dv,720),'v_dvol_d24':dv.pct_change(24),'v_dvol_d168':dv.pct_change(168),'v_vrp':dv/100-r.rolling(720).std()*np.sqrt(8760)},index=ix)
XA=pd.concat([X,S,O,D,V],axis=1).replace([np.inf,-np.inf],np.nan); g=lambda pre:[k for k in XA if k.startswith(pre)]
SUB={'pfk':base,'pfk+S':base+g('s_'),'pfk+O':base+g('o_'),'pfk+SO':base+g('s_')+g('o_'),'SO_only':g('s_')+g('o_')+['t_hour','t_dow'],'pfk+D':base+g('d_'),'pfk+V':base+g('v_'),'pfk+DV':base+g('d_')+g('v_'),
     'pfk+fng':base+['s_fng','s_fng_d7','s_fng_z90'],'pfk+flow':base+['o_netflow_1d','o_netflow_7d','o_netflow_30d','o_exsply_d7','o_exsply_d30'],'pfk+stable':base+['o_stable_d7','o_stable_d30','o_stable_eth_d7']}
def wf2(args):   # 기본 특징과 정답만 결측 제거, 새 특징의 결측은 모델이 그대로 처리
    s,h=args; cache=f'palt/ETH_{s}_{h}.pkl' if s!='pfk' else f'pm/ETH_pfk_{h}.pkl'
    if os.path.exists(cache): return s,h,pd.read_pickle(cache)
    cols=SUB[s]; need=[k for k in cols if k in base] or cols
    d=pd.concat([XA[cols],(c.shift(-h)/c-1).rename('y')],axis=1).dropna(subset=need+['y']); out=[]; t=pd.Timestamp('2021-01-01',tz='UTC')
    while t<d.index[-1]:
        t2=t+pd.DateOffset(months=3); tr=d[d.index<t-pd.Timedelta(hours=h)]; te=d[(d.index>=t)&(d.index<t2)]
        if len(te) and len(tr)>24*300:
            mdl=HistGradientBoostingRegressor(max_depth=3,learning_rate=0.03,max_iter=200,min_samples_leaf=500,l2_regularization=1.0,random_state=0)
            use=[k for k in cols if tr[k][::4].nunique()>=2]   # 학습 구간에 값이 없는 새 특징은 그 분기에서 제외
            mdl.fit(tr[use][::4],tr['y'][::4]); out.append(pd.Series(mdl.predict(te[use]),index=te.index))
        t=t2
    p=pd.concat(out); p.to_pickle(cache); return s,h,p
def net(pos,cost=0.001): pp=pos.shift(1).fillna(0); return pp*r.reindex(pos.index).fillna(0)-pp.diff().abs().fillna(0)*cost
def yrs(ret,a='2022'):
    ret=ret[a:]; y=ret.groupby(ret.index.year).apply(lambda x:((1+x).prod()-1)*100); eq=(1+ret).cumprod(); n=len(ret)/8760
    return f"{[int(round(v)) for v in y.values]} CAGR {(eq.iloc[-1]**(1/n)-1)*100:.0f} MDD {(eq/eq.cummax()-1).min()*100:.0f}"
if __name__=='__main__':
    os.makedirs('palt',exist_ok=True)
    print('결측 비율(2022~):',{k:round(float(XA.loc['2022':,g(k)].isna().mean().mean()),3) for k in ['s_','o_','d_','v_']},flush=True)
    with ProcessPoolExecutor(11) as ex: res=list(ex.map(wf2,list(itertools.product(SUB,[24,72]))))
    cfg={}
    for s in SUB:
        cf={}
        for _,h,p in [x for x in res if x[0]==s]:
            y=(c.shift(-h)/c-1).reindex(p.index); d=pd.DataFrame({'p':p,'y':y})['2022':]
            print(f'{s:10s} h={h} IC',[round(v['p'].corr(v['y'],method='spearman'),3) for k,v in d.groupby(d.index.year)],flush=True)
            for sm,(a,b) in itertools.product([1,12],[(0.7,0.4),(0.8,0.5),(0.9,0.5)]):
                ps=p.rolling(sm).mean() if sm>1 else p; cf[(s,h,sm,a,b)]=position(ps.dropna(),a,b)
        Q=pd.DataFrame(cf).fillna(0); print(f'   12개 설정 평균: {yrs(net(Q.mean(axis=1)))} | 2023~ {yrs(net(Q.mean(axis=1)),"2023")}',flush=True); cfg.update(cf)
    pickle.dump(pd.DataFrame(cfg).fillna(0),open('alt_pool.pkl','wb'))
