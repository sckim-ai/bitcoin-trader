# 다음 연구 후보 데이터: 실제로 무료로 받을 수 있는지, 기간·주기가 어떤지 확인
import requests, pandas as pd, io, zipfile, json, traceback
H={'User-Agent':'research-script/1.0'}; out={}
def tryit(name,fn):
    try:
        s=fn(); out[name]=s
        if isinstance(s,pd.DataFrame): print(f'OK   {name:22s} rows {len(s)} {s.index[0]} ~ {s.index[-1]} cols {list(s.columns)[:12]}',flush=True)
        else: print(f'OK   {name:22s} rows {len(s)} {s.index[0]} ~ {s.index[-1]}',flush=True)
    except Exception as e: print(f'FAIL {name:22s} {type(e).__name__}: {str(e)[:200]}',flush=True)
def fng():
    j=requests.get('https://api.alternative.me/fng/',params={'limit':0,'format':'json'},headers=H,timeout=60).json()['data']
    return pd.Series({pd.Timestamp(int(x['timestamp']),unit='s'):float(x['value']) for x in j}).sort_index()
def wiki(article):
    def f():
        u=f'https://wikimedia.org/api/rest_v1/metrics/pageviews/per-article/en.wikipedia/all-access/user/{article}/daily/20180101/20261115'
        j=requests.get(u,headers=H,timeout=60).json()['items']; return pd.Series({pd.Timestamp(x['timestamp'][:8]):x['views'] for x in j})
    return f
def cm():
    mets='AdrActCnt,TxCnt,FeeTotNtv,CapMVRVCur,CapMrktCurUSD,SplyCur,FlowInExNtv,FlowOutExNtv,SplyExNtv,TxTfrValAdjUSD,NVTAdj,IssTotNtv'
    ok={}
    for m in mets.split(','):
        rr=requests.get('https://community-api.coinmetrics.io/v4/timeseries/asset-metrics',params={'assets':'eth','metrics':m,'frequency':'1d','start_time':'2019-01-01','page_size':10000},headers=H,timeout=60)
        if rr.status_code!=200: print('     coinmetrics',m,'->',rr.status_code,rr.text[:120].replace('\n',' ')); continue
        d=rr.json().get('data',[]);
        if d: ok[m]=pd.Series({pd.Timestamp(x['time'][:10]):float(x[m]) for x in d if x.get(m) is not None})
    return pd.DataFrame(ok)
def stable():
    j=requests.get('https://stablecoins.llama.fi/stablecoincharts/all',headers=H,timeout=60).json()
    return pd.Series({pd.Timestamp(int(x['date']),unit='s'):float(x['totalCirculatingUSD']['peggedUSD']) for x in j})
def stable_eth():
    j=requests.get('https://stablecoins.llama.fi/stablecoincharts/Ethereum',headers=H,timeout=60).json()
    return pd.Series({pd.Timestamp(int(x['date']),unit='s'):float(x['totalCirculatingUSD']['peggedUSD']) for x in j})
def tvl():
    j=requests.get('https://api.llama.fi/v2/historicalChainTvl/Ethereum',headers=H,timeout=60).json()
    return pd.Series({pd.Timestamp(int(x['date']),unit='s'):float(x['tvl']) for x in j})
def bvm(day):
    def f():
        u=f'https://data.binance.vision/data/futures/um/daily/metrics/ETHUSDT/ETHUSDT-metrics-{day}.zip'
        rr=requests.get(u,headers=H,timeout=60); rr.raise_for_status(); z=zipfile.ZipFile(io.BytesIO(rr.content)); d=pd.read_csv(z.open(z.namelist()[0]))
        d=d.set_index(d.columns[0]); return d
    return f
def deribit():
    j=requests.get('https://www.deribit.com/api/v2/public/get_volatility_index_data',params={'currency':'ETH','start_timestamp':int(pd.Timestamp('2021-01-01').timestamp()*1000),'end_timestamp':int(pd.Timestamp('2026-11-15').timestamp()*1000),'resolution':'3600'},headers=H,timeout=60).json()['result']['data']
    return pd.DataFrame(j,columns=['t','o','h','l','c']).assign(t=lambda d:pd.to_datetime(d['t'],unit='ms')).set_index('t')
def cg_dom():
    j=requests.get('https://api.coingecko.com/api/v3/global',headers=H,timeout=60).json()['data']['market_cap_percentage']; return pd.Series(j)
tryit('fear_greed',fng); tryit('wiki_ethereum',wiki('Ethereum')); tryit('wiki_bitcoin',wiki('Bitcoin')); tryit('wiki_crypto',wiki('Cryptocurrency'))
tryit('coinmetrics_eth',cm); tryit('stable_all',stable); tryit('stable_eth',stable_eth); tryit('tvl_eth',tvl)
for d in ['2020-09-01','2021-06-01','2021-12-01','2022-01-01','2023-01-01','2026-11-10']: tryit(f'bn_metrics_{d}',bvm(d))
tryit('deribit_dvol_eth',deribit)
pd.to_pickle(out,'alt.pkl')
