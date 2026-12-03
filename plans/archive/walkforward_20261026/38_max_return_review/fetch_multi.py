import requests, time, pandas as pd, os, sys
from fetch_bn import kl
S=requests.Session()
def upbit_h(m):
    rows=[]; to=None
    while True:
        prm={'market':m,'count':200}
        if to: prm['to']=to
        for _ in range(8):
            r=S.get('https://api.upbit.com/v1/candles/minutes/60',params=prm,timeout=20)
            if r.status_code==200: break
            time.sleep(1)
        else: raise SystemExit('fail')
        j=r.json()
        if not j: break
        rows+=j; to=j[-1]['candle_date_time_utc']+'Z'; time.sleep(0.11)
        if len(j)<200 or j[-1]['candle_date_time_utc']<'2019-12-28': break
    d=pd.DataFrame(rows)[['candle_date_time_utc','opening_price','high_price','low_price','trade_price','candle_acc_trade_volume']]
    d.columns=['timestamp','open','high','low','close','volume']; d['timestamp']=pd.to_datetime(d['timestamp'],utc=True)
    return d.drop_duplicates('timestamp').set_index('timestamp').sort_index()
for coin in ['XRP','SOL','DOGE','ADA']:
    if not os.path.exists(f'up_{coin}.pkl'):
        d=upbit_h(f'KRW-{coin}'); d.to_pickle(f'up_{coin}.pkl'); print(coin,'upbit',len(d),d.index[0],flush=True)
    for pre,base,path in [('bn','https://api.binance.com','/api/v3/klines'),('bnf','https://fapi.binance.com','/fapi/v1/klines')]:
        f=f'{pre}_{coin}USDT.pkl'
        if not os.path.exists(f): d=kl(base,path,coin+'USDT'); d.to_pickle(f); print(coin,pre,len(d),d.index[0],flush=True)
