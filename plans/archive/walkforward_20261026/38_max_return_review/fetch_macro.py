import requests, pandas as pd, io, time
IDS={'DGS10':'us10y','DGS2':'us2y','T10Y2Y':'curve','DTWEXBGS':'dollar','VIXCLS':'vix','SP500':'spx','NASDAQCOM':'ndx','DCOILWTICO':'oil',
     'DEXKOUS':'usdkrw','BAMLH0A0HYM2':'hy','WALCL':'fed_assets','DFF':'ffr','T10YIE':'breakeven','DFII10':'real10y','NFCI':'nfci','WTREGEN':'tga','RRPONTSYD':'rrp'}
out={}
for k,v in IDS.items():
    for _ in range(3):
        try:
            r=requests.get('https://fred.stlouisfed.org/graph/fredgraph.csv',params={'id':k,'cosd':'2018-01-01'},timeout=60)
            if r.status_code==200 and len(r.text)>100: break
        except Exception as e: print('retry',k,e)
        time.sleep(2)
    d=pd.read_csv(io.StringIO(r.text)); d.columns=['date',v]; d['date']=pd.to_datetime(d['date']); s=pd.to_numeric(d.set_index('date')[v],errors='coerce').dropna()
    out[v]=s; print(v,len(s),s.index[0].date(),s.index[-1].date(),flush=True)
pd.to_pickle(out,'macro.pkl')
