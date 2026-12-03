import pandas as pd, numpy as np, itertools
e=pd.read_pickle('eth_h.pkl'); b=pd.read_pickle('btc_h.pkl')['close'].reindex(e.index).ffill()
cl=e['close'].values; lo=e['low'].values; hi=e['high'].values; idx=e.index
C=0.001
def mr(n=48,k=2.5,tp=0.04,sl=0.08,maxh=72,regime='bear',bn=50,exit_ma=True):
    s=e['close']; ma=s.rolling(n).mean().values; sd=s.rolling(n).std().values
    bu=(b>b.rolling(bn*24).mean()).values
    ok = ~bu if regime=='bear' else (bu if regime=='bull' else np.ones(len(s),bool))
    tr=[]; i=n
    N=len(cl)
    while i<N-1:
        if ok[i] and cl[i]<ma[i]-k*sd[i]:
            ep=cl[i]; j=i+1; x=None
            while j<N:
                if lo[j]<=ep*(1-sl): x=ep*(1-sl); break
                if hi[j]>=ep*(1+tp): x=ep*(1+tp); break
                if exit_ma and cl[j]>=ma[j]: x=cl[j]; break
                if j-i>=maxh: x=cl[j]; break
                j+=1
            if x is None: break
            tr.append((idx[j],x/ep-1-2*C)); i=j+1
        else: i+=1
    r=pd.Series(dict(tr)); return r
def summ(r):
    y=r.groupby(r.index.year).apply(lambda x:((1+x).prod()-1)*100)
    return {str(k):int(y.get(k,0)) for k in range(2020,2027)}|dict(wr=round((r>0).mean()*100),cnt=len(r))
if __name__=='__main__':
    for regime in ['bear','bull','all']:
        rows=[]
        for n,k,tp,sl,maxh in itertools.product([24,72,168],[2.0,2.5,3.0],[0.03,0.06,0.10],[0.05,0.10],[48,168]):
            r=mr(n,k,tp,sl,maxh,regime)
            if len(r)<20: continue
            rows.append(dict(N=n,k=k,tp=tp,sl=sl,maxh=maxh,**summ(r)))
        df=pd.DataFrame(rows); yc=['2022','2023','2024','2025','2026']; df['avg']=df[yc].mean(axis=1); df['min']=df[yc].min(axis=1)
        pd.set_option('display.width',250)
        print('=== regime',regime,' grid median:',df[['2020','2021']+yc+['wr','cnt']].median().to_dict())
        print(df.sort_values('avg',ascending=False).head(6).to_string(index=False))
