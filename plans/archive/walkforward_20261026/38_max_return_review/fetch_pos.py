# Binance 선물 포지션 지표(미결제약정, 롱·숏 비율; 2021-12 ~ ) + Deribit ETH 내재변동성 지수(DVOL)
import requests, pandas as pd, io, zipfile, time
from concurrent.futures import ThreadPoolExecutor
H={'User-Agent':'research-script/1.0'}
def day(d):
    u=f'https://data.binance.vision/data/futures/um/daily/metrics/ETHUSDT/ETHUSDT-metrics-{d}.zip'
    for _ in range(3):
        try:
            rr=requests.get(u,headers=H,timeout=60)
            if rr.status_code==404: return None
            rr.raise_for_status(); z=zipfile.ZipFile(io.BytesIO(rr.content)); x=pd.read_csv(z.open(z.namelist()[0])); x=x.set_index(pd.to_datetime(x.iloc[:,0])).drop(columns=[x.columns[0],'symbol'])
            return x.apply(pd.to_numeric,errors='coerce').resample('1h').last()
        except Exception as e: err=e; time.sleep(1)
    print('fail',d,err); return None
if __name__=='__main__':
    days=[d.strftime('%Y-%m-%d') for d in pd.date_range('2021-12-01','2026-11-14')]
    with ThreadPoolExecutor(12) as ex: parts=[p for p in ex.map(day,days) if p is not None]
    m=pd.concat(parts).sort_index(); m=m[~m.index.duplicated()]; m.to_pickle('bn_metrics_ETH.pkl'); print('metrics',m.shape,m.index[0],m.index[-1],'missing days',len(days)-len(parts),flush=True)
    end=int(pd.Timestamp('2026-11-15').timestamp()*1000); start=int(pd.Timestamp('2021-01-01').timestamp()*1000); rows=[]
    while True:
        j=requests.get('https://www.deribit.com/api/v2/public/get_volatility_index_data',params={'currency':'ETH','start_timestamp':start,'end_timestamp':end,'resolution':'3600'},headers=H,timeout=60).json()['result']
        rows+=j['data'];
        if not j.get('continuation') or not j['data']: break
        end=j['continuation']; time.sleep(0.15)
    v=pd.DataFrame(rows,columns=['t','o','h','l','c']); v['t']=pd.to_datetime(v['t'],unit='ms'); v=v.drop_duplicates('t').set_index('t').sort_index(); v.to_pickle('dvol_ETH.pkl'); print('dvol',v.shape,v.index[0],v.index[-1])
