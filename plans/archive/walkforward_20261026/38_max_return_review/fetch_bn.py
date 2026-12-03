import requests, time, pandas as pd
S=requests.Session()
def kl(base,path,sym,start='2019-12-01'):
    t=int(pd.Timestamp(start,tz='UTC').timestamp()*1000); rows=[]
    while True:
        r=S.get(base+path,params=dict(symbol=sym,interval='1h',startTime=t,limit=1000),timeout=20)
        if r.status_code!=200: print(r.status_code,r.text[:200]); break
        j=r.json()
        if not j: break
        rows+=j; t=j[-1][0]+1; time.sleep(0.15)
        if len(j)<1000: break
    d=pd.DataFrame(rows,columns='t o h l c v ct qv n tbv tbq x'.split())
    d['t']=pd.to_datetime(d['t'],unit='ms',utc=True); d=d.set_index('t').drop(columns=['ct','x']).astype(float)
    return d
def fund(sym):
    t=int(pd.Timestamp('2019-12-01',tz='UTC').timestamp()*1000); rows=[]
    while True:
        r=S.get('https://fapi.binance.com/fapi/v1/fundingRate',params=dict(symbol=sym,startTime=t,limit=1000),timeout=20)
        if r.status_code!=200: print(r.status_code,r.text[:200]); break
        j=r.json()
        if not j: break
        rows+=j; t=j[-1]['fundingTime']+1; time.sleep(0.3)
        if len(j)<1000: break
    d=pd.DataFrame(rows); d['t']=pd.to_datetime(d['fundingTime'],unit='ms',utc=True); return d.set_index('t')['fundingRate'].astype(float)
if __name__=='__main__':
  for s in ['ETHUSDT','BTCUSDT']:
      d=kl('https://api.binance.com','/api/v3/klines',s); d.to_pickle(f'bn_{s}.pkl'); print(s,'spot',len(d),d.index[0],d.index[-1],flush=True)
      d=kl('https://fapi.binance.com','/fapi/v1/klines',s); d.to_pickle(f'bnf_{s}.pkl'); print(s,'perp',len(d),flush=True)
      f=fund(s); f.to_pickle(f'fund_{s}.pkl'); print(s,'fund',len(f),flush=True)
