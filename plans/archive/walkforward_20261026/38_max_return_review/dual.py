# 이중 트랙: 느린 매크로 국면(트랙 1)이 빠른 전략(트랙 2)의 노출·기준·설정 선택을 바꾼다.
# 모든 규칙을 "같은 국면을 시간축으로 밀어 놓은 가짜 국면" 40개와 비교한다.
import pandas as pd, numpy as np, pickle, itertools, warnings; warnings.filterwarnings('ignore')
from ls import sig
rng=np.random.default_rng(0)
res=pickle.load(open('multi.pkl','rb')); P,c=res['ETH']; ix=c.index[c.index>=pd.Timestamp('2019-06-01',tz='UTC')]; r=c.pct_change().fillna(0)
bt=pd.read_pickle('btc_h.pkl')['close'].reindex(c.index).ffill()
M=pd.read_pickle('macro.pkl'); START=pd.Timestamp('2022-01-01',tz='UTC')
def al(s,days):   # 날짜 D 값은 D + days 뒤부터 사용
    s=s.dropna().copy(); s.index=(s.index+pd.Timedelta(days=days)).tz_localize('UTC'); return s.reindex(ix,method='ffill')
wk=M['fed_assets'].index; liq=M['fed_assets']-M['tga'].reindex(wk,method='ffill')-M['rrp'].reindex(wk,method='ffill')*1000
REG={  # True = 위험 선호(우호적)라고 사전에 정한 방향
 'spx_trend':  al(M['spx']>M['spx'].rolling(200).mean(),2),
 'vix_low':    al(M['vix']<M['vix'].rolling(250).median(),2),
 'dollar_down':al(M['dollar']<M['dollar'].rolling(60).mean(),8),
 'liq_up':     al(liq.pct_change(13)>0,8),
 'nfci_easing':al(M['nfci'].diff(4)<0,8),
 'real_down':  al(M['real10y']<M['real10y'].rolling(60).mean(),2),
 'curve_pos':  al(M['curve']>0,2),
}
REG={k:v.fillna(False).astype(bool) for k,v in REG.items()}
REG['composite3of5']=(sum(REG[k].astype(int) for k in ['spx_trend','vix_low','dollar_down','liq_up','nfci_easing'])>=3)
REG['btc_200d']=(bt>bt.rolling(200*24).mean()).reindex(ix).fillna(False)
def net(pos,cost=0.001): pp=pos.shift(1).fillna(0); return pp*r.reindex(pos.index)-pp.diff().abs().fillna(0)*cost
def cagr(ret): ret=ret[START:]; return ((1+ret).prod()**(1/4.87)-1)*100
def stat(ret):
    ret=ret[START:]; y=ret.groupby(ret.index.year).apply(lambda x:((1+x).prod()-1)*100).round(0).astype(int); eq=(1+ret).cumprod()
    return f"{list(y.values)} CAGR {cagr(ret):.0f} MDD {(eq/eq.cummax()-1).min()*100:.0f}"
def nested(P,R,reg=None,topn=5,look=12):
    t=START; parts=[]
    while t<P.index[-1]:
        t2=t+pd.DateOffset(months=3); past=R[(R.index>=t-pd.DateOffset(months=look))&(R.index<t)]; q=P[(P.index>=t)&(P.index<t2)]
        allt=np.log1p(past).sum().sort_values(ascending=False).index[:topn]
        if reg is None: parts.append(q[allt].mean(axis=1))
        else:
            g=reg.reindex(past.index).fillna(False); tops={}
            for s in (True,False):
                m=(g==s); tops[s]=np.log1p(past[m]).sum().sort_values(ascending=False).index[:topn] if m.sum()>=24*45 else allt
            gq=reg.reindex(q.index).fillna(False); parts.append(pd.Series(np.where(gq,q[tops[True]].mean(axis=1),q[tops[False]].mean(axis=1)),index=q.index))
        t=t2
    return pd.concat(parts)
def binary(pos,tin,tout):   # tin, tout: 스칼라 또는 시간별 Series
    tin=pd.Series(tin,index=pos.index) if np.isscalar(tin) else tin.reindex(pos.index); tout=pd.Series(tout,index=pos.index) if np.isscalar(tout) else tout.reindex(pos.index)
    b=np.zeros(len(pos)); s=0
    for i,(v,a,o) in enumerate(zip(pos.values,tin.values,tout.values)):
        if s==0 and v>=a: s=1
        elif s==1 and v<o: s=0
        b[i]=s
    return pd.Series(b,index=pos.index)
def shifted(reg):   # 가짜 국면: 같은 계열을 120일 이상 밀기(비율·지속성 유지)
    k=int(rng.integers(120,len(reg)//24-120))*24; return pd.Series(np.roll(reg.values,k),index=reg.index)

# ---------- 트랙 2-A: ML 신호 ----------
R=pd.DataFrame({k:net(P[k]) for k in P}); base=nested(P,R); base24=nested(P,R,look=24)
# ---------- 트랙 2-B: V9-BB 격자 ----------
G={}
for n,kin,bn in itertools.product([10,20,30],[0.5,1.0,1.5,2.0],[30,50]): G[(n,kin,bn)]=sig(c,n*24,kin,0,bt>bt.rolling(bn*24).mean(),1)
G=pd.DataFrame(G); RG=pd.DataFrame({k:net(G[k]) for k in G}); bbfix=G[(20,1.0,50)][START:]; bbsel=nested(G,RG,topn=3,look=24)
RULES={
 'ML  끄면 0':        lambda g: net(base*g.reindex(base.index)),
 'ML  끄면 절반':      lambda g: net(base*np.where(g.reindex(base.index),1.0,0.5)),
 'ML  기준 전환(전량)': lambda g: net(binary(base,pd.Series(np.where(g.reindex(base.index),0.4,1.0),index=base.index),pd.Series(np.where(g.reindex(base.index),0.2,0.6),index=base.index))),
 'ML  국면별 설정 선택': lambda g: net(nested(P,R,reg=g,look=24)),
 'BB  끄면 0':        lambda g: net(bbfix*g.reindex(bbfix.index)),
 'BB  국면별 설정 선택': lambda g: net(nested(G,RG,reg=g,topn=3,look=24)),
}
if __name__=="__main__": print('=== 기준(국면 없음)')
if __name__=="__main__": print('ML 나눠 보유(12개월 선택)   ',stat(net(base))); print('ML 나눠 보유(24개월 선택)   ',stat(net(base24)))
if __name__=="__main__": print('ML 전량 0.6/0.4             ',stat(net(binary(base,0.6,0.4)))); print('ML 전량 0.4/0.2             ',stat(net(binary(base,0.4,0.2)))); print('ML 전량 1.0/0.6             ',stat(net(binary(base,1.0,0.6))))
if __name__=="__main__": print('BB 고정(20,1.0,50)          ',stat(net(bbfix))); print('BB 격자 상위3(24개월 선택)   ',stat(net(bbsel)))
REFC={'ML  끄면 0':cagr(net(base)),'ML  끄면 절반':cagr(net(base)),'ML  기준 전환(전량)':cagr(net(binary(base,0.6,0.4))),'ML  국면별 설정 선택':cagr(net(base24)),'BB  끄면 0':cagr(net(bbfix)),'BB  국면별 설정 선택':cagr(net(bbsel))}
if __name__=="__main__": print('\n=== 진단: 국면별 연환산 평균 수익(2022~, 시간 평균 × 8760, %)')
hold=r[START:]; mlr=net(base)[START:]; bbr=net(bbfix)[START:]
for k,g in REG.items():
    m=g.reindex(hold.index); f=lambda x:(x[m].mean()*876000, x[~m].mean()*876000)
    print(f"{k:14s} 켜짐 {m.mean()*100:3.0f}% | 보유 on/off {f(hold)[0]:5.0f}/{f(hold)[1]:5.0f} | ML {f(mlr)[0]:5.0f}/{f(mlr)[1]:5.0f} | BB {f(bbr)[0]:5.0f}/{f(bbr)[1]:5.0f}")
if __name__=="__main__": print('\n=== 이중 트랙: 실제 국면 대 가짜 국면 40개 (연평균 %)')
rows=[]
if __name__=="__main__":
 for (rn,fn),(k,g) in itertools.product(RULES.items(),REG.items()):
    real=fn(g); pl=np.array([cagr(fn(shifted(g))) for _ in range(40)]); pct=(pl<cagr(real)).mean()*100
    rows.append((rn,k,cagr(real),REFC[rn],np.median(pl),pct)); print(f"{rn:16s} {k:14s} {stat(real):48s} | 기준 {REFC[rn]:3.0f} | 가짜 중앙 {np.median(pl):3.0f} (10~90%: {np.percentile(pl,10):3.0f}~{np.percentile(pl,90):3.0f}) | 실제가 가짜의 {pct:3.0f}%보다 높음",flush=True)
pd.DataFrame(rows,columns=['rule','regime','cagr','ref','placebo_med','pct']).to_pickle('dual_res.pkl')
