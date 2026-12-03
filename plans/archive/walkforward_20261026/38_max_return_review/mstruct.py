# 다음 연구 후보 3: 모델 구조 변경(같은 21개 특징, 정답·학습 방식만 바꿈)
import os; os.environ.setdefault('OMP_NUM_THREADS','8')
import pandas as pd, numpy as np, itertools, pickle, warnings; warnings.filterwarnings('ignore')
from concurrent.futures import ProcessPoolExecutor
from sklearn.ensemble import HistGradientBoostingRegressor as GBR, HistGradientBoostingClassifier as GBC
from sklearn.linear_model import Ridge
from multi import feats, position
X,c=feats('ETH'); r=c.pct_change(); cols=list(X.columns); KW=dict(max_depth=3,learning_rate=0.03,max_iter=200,min_samples_leaf=500,l2_regularization=1.0,random_state=0)
# 이름: (정답 변환, 모델, 학습 간격, 재학습 개월, 학습 창 개월(None=누적))
VAR={'base':('raw','gbr',4,3,None),'cls_up':('up','gbc',4,3,None),'cls_cost':('up_cost','gbc',4,3,None),'volnorm':('vol','gbr',4,3,None),'clip':('clip','gbr',4,3,None),'rank':('rank','gbr',4,3,None),
     'ridge':('raw','ridge',4,3,None),'allrows':('raw','gbr',1,3,None),'monthly':('raw','gbr',4,1,None),'roll36':('raw','gbr',4,3,36),'roll24':('raw','gbr',4,3,24),
     'deep':('raw','gbr_deep',4,3,None),'shallow':('raw','gbr_shallow',4,3,None),'abs_loss':('raw','gbr_abs',4,3,None)}
def run(args):
    v,h=args; cache=f'pstr/ETH_{v}_{h}.pkl' if v!='base' else f'pm/ETH_pfk_{h}.pkl'
    if os.path.exists(cache): return v,h,pd.read_pickle(cache)
    tgt,mk,step,re,win=VAR[v]; d=pd.concat([X[cols],(c.shift(-h)/c-1).rename('y')],axis=1).dropna(); vol=(X['p_vol_24']*np.sqrt(h)).reindex(d.index); out=[]; t=pd.Timestamp('2021-01-01',tz='UTC')
    while t<d.index[-1]:
        t2=t+pd.DateOffset(months=re); tr=d[d.index<t-pd.Timedelta(hours=h)]; te=d[(d.index>=t)&(d.index<t2)]
        if win: tr=tr[tr.index>=t-pd.DateOffset(months=win)]
        if len(te) and len(tr)>24*300:
            y=tr['y']
            if tgt=='up': y=(y>0).astype(int)
            elif tgt=='up_cost': y=(y>0.004).astype(int)
            elif tgt=='vol': y=(y/vol.reindex(tr.index)).clip(-5,5)
            elif tgt=='clip': y=y.clip(y.quantile(0.05),y.quantile(0.95))
            elif tgt=='rank': y=y.rank(pct=True)
            Xtr,Xte=tr[cols],te[cols]
            if mk=='ridge':
                lo,hi=Xtr.quantile(0.01),Xtr.quantile(0.99); mu,sd=Xtr.clip(lo,hi,axis=1).mean(),Xtr.clip(lo,hi,axis=1).std()+1e-12; f=lambda q:((q.clip(lo,hi,axis=1)-mu)/sd).drop(columns=['t_hour','t_dow'])
                m=Ridge(alpha=100.0).fit(f(Xtr)[::step],y[::step]); out.append(pd.Series(m.predict(f(Xte)),index=te.index))
            elif mk=='gbc':
                m=GBC(**KW).fit(Xtr[::step],y[::step]); out.append(pd.Series(m.predict_proba(Xte)[:,1],index=te.index))
            else:
                kw=dict(KW)
                if mk=='gbr_deep': kw.update(max_depth=5,max_iter=400)
                if mk=='gbr_shallow': kw.update(max_depth=2,max_iter=100)
                if mk=='gbr_abs': kw.update(loss='absolute_error')
                m=GBR(**kw).fit(Xtr[::step],y[::step]); out.append(pd.Series(m.predict(Xte),index=te.index))
        t=t2
    p=pd.concat(out); p.to_pickle(cache); return v,h,p
def net(pos,cost=0.001): pp=pos.shift(1).fillna(0); return pp*r.reindex(pos.index).fillna(0)-pp.diff().abs().fillna(0)*cost
def yrs(ret):
    ret=ret['2022':]; y=ret.groupby(ret.index.year).apply(lambda x:((1+x).prod()-1)*100); eq=(1+ret).cumprod()
    return f"{[int(round(v)) for v in y.values]} CAGR {(eq.iloc[-1]**(1/4.87)-1)*100:.0f} MDD {(eq/eq.cummax()-1).min()*100:.0f}"
if __name__=='__main__':
    os.makedirs('pstr',exist_ok=True)
    with ProcessPoolExecutor(12) as ex: res=list(ex.map(run,list(itertools.product(VAR,[24,72]))))
    cfg={}
    for v in VAR:
        cf={}
        for _,h,p in [x for x in res if x[0]==v]:
            y=(c.shift(-h)/c-1).reindex(p.index); d=pd.DataFrame({'p':p,'y':y})['2022':]
            print(f'{v:9s} h={h} IC',[round(q['p'].corr(q['y'],method='spearman'),3) for k,q in d.groupby(d.index.year)],flush=True)
            for sm,(a,b) in itertools.product([1,12],[(0.7,0.4),(0.8,0.5),(0.9,0.5)]):
                ps=p.rolling(sm).mean() if sm>1 else p; cf[(v,h,sm,a,b)]=position(ps.dropna(),a,b)
        Q=pd.DataFrame(cf).fillna(0); print(f'   12개 설정 평균: {yrs(net(Q.mean(axis=1)))} | 비용 2배 {yrs(net(Q.mean(axis=1),0.002))}',flush=True); cfg.update(cf)
    pickle.dump(pd.DataFrame(cfg).fillna(0),open('struct_pool.pkl','wb'))
